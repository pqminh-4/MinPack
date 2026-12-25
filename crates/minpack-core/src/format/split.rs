use crate::error::{CoreError, CoreResult};
use crate::security::to_windows_long_path;
use std::fs::{self, File};
use std::io::{self, BufWriter, Cursor, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Minimum split volume size (64 KiB) to prevent degenerate thousands-of-tiny-files explosions.
pub const MIN_SPLIT_VOLUME_BYTES: u64 = 64 * 1024;

/// Newtype implementing `AsRef<[u8]>` over `Arc<Vec<u8>>` for zero-copy `io::Cursor`.
#[derive(Debug, Clone)]
pub struct SharedBytes(pub Arc<Vec<u8>>);

impl AsRef<[u8]> for SharedBytes {
    fn as_ref(&self) -> &[u8] {
        self.0.as_slice()
    }
}

/// Unified seekable stream supporting local disk files, zero-copy multi-volume split archives
/// (`.001`, `.002`, ...), and zero-disk-write in-memory nested archives (`Arc<Vec<u8>>`).
pub enum SourceStream {
    File(File),
    Memory(Cursor<SharedBytes>),
    Split(SplitVolumeReader),
}

impl SourceStream {
    pub fn total_len(&self) -> io::Result<u64> {
        match self {
            Self::File(f) => Ok(f.metadata()?.len()),
            Self::Memory(c) => Ok(c.get_ref().0.len() as u64),
            Self::Split(s) => Ok(s.total_len),
        }
    }
}

impl Read for SourceStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::File(f) => f.read(buf),
            Self::Memory(c) => c.read(buf),
            Self::Split(s) => s.read(buf),
        }
    }
}

impl Seek for SourceStream {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        match self {
            Self::File(f) => f.seek(pos),
            Self::Memory(c) => c.seek(pos),
            Self::Split(s) => s.seek(pos),
        }
    }
}

/// Reusable descriptor for opening independent `SourceStream` handles (e.g. per Rayon thread).
#[derive(Debug, Clone)]
pub enum BackingSource {
    File(PathBuf),
    Memory {
        virtual_path: PathBuf,
        bytes: Arc<Vec<u8>>,
    },
    Split {
        first_volume: PathBuf,
        volumes: Vec<(PathBuf, u64)>,
        total_len: u64,
    },
}

impl BackingSource {
    pub fn from_path(path: &Path) -> CoreResult<Self> {
        if let Some(vols) = detect_split_volumes_checked(path)? {
            let mut entries = Vec::with_capacity(vols.len());
            let mut total = 0u64;
            let first_volume = vols[0].clone();
            for v in vols {
                let len = fs::metadata(to_windows_long_path(&v))?.len();
                total = total.saturating_add(len);
                entries.push((v, len));
            }
            return Ok(Self::Split {
                first_volume,
                volumes: entries,
                total_len: total,
            });
        }
        Ok(Self::File(path.to_path_buf()))
    }

    pub fn from_memory(virtual_name: &str, bytes: Arc<Vec<u8>>) -> Self {
        Self::Memory {
            virtual_path: PathBuf::from(virtual_name),
            bytes,
        }
    }

    pub fn display_path(&self) -> &Path {
        match self {
            Self::File(p) => p,
            Self::Memory { virtual_path, .. } => virtual_path,
            Self::Split { first_volume, .. } => first_volume,
        }
    }

    pub fn total_len(&self) -> u64 {
        match self {
            Self::File(p) => fs::metadata(to_windows_long_path(p))
                .map(|m| m.len())
                .unwrap_or(0),
            Self::Memory { bytes, .. } => bytes.len() as u64,
            Self::Split { total_len, .. } => *total_len,
        }
    }

    pub fn open_stream(&self) -> CoreResult<SourceStream> {
        match self {
            Self::File(p) => Ok(SourceStream::File(File::open(to_windows_long_path(p))?)),
            Self::Memory { bytes, .. } => Ok(SourceStream::Memory(Cursor::new(SharedBytes(
                bytes.clone(),
            )))),
            Self::Split {
                volumes, total_len, ..
            } => Ok(SourceStream::Split(SplitVolumeReader::new(
                volumes.clone(),
                *total_len,
            ))),
        }
    }
}

/// Zero-copy virtual reader stitching consecutive `.001`, `.002`, ... volume files seamlessly.
pub struct SplitVolumeReader {
    volumes: Vec<(PathBuf, u64)>,
    offsets: Vec<u64>,
    total_len: u64,
    pos: u64,
    current_idx: Option<usize>,
    current_file: Option<File>,
    current_local_pos: u64,
}

impl SplitVolumeReader {
    pub fn new(volumes: Vec<(PathBuf, u64)>, total_len: u64) -> Self {
        let mut offsets = Vec::with_capacity(volumes.len());
        let mut acc = 0u64;
        for &(_, len) in &volumes {
            offsets.push(acc);
            acc = acc.saturating_add(len);
        }
        Self {
            volumes,
            offsets,
            total_len,
            pos: 0,
            current_idx: None,
            current_file: None,
            current_local_pos: 0,
        }
    }

    fn locate_volume(&self, pos: u64) -> Option<(usize, u64)> {
        if pos >= self.total_len || self.volumes.is_empty() {
            return None;
        }
        let idx = match self.offsets.binary_search(&pos) {
            Ok(i) => i,
            Err(i) => i.saturating_sub(1),
        };
        let local = pos - self.offsets[idx];
        Some((idx, local))
    }
}

impl Read for SplitVolumeReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() || self.pos >= self.total_len {
            return Ok(0);
        }
        let Some((idx, local_offset)) = self.locate_volume(self.pos) else {
            return Ok(0);
        };
        if self.current_idx != Some(idx) {
            let f = File::open(to_windows_long_path(&self.volumes[idx].0))?;
            self.current_file = Some(f);
            self.current_idx = Some(idx);
            self.current_local_pos = 0;
        }
        let file = self.current_file.as_mut().unwrap();
        if self.current_local_pos != local_offset {
            file.seek(SeekFrom::Start(local_offset))?;
            self.current_local_pos = local_offset;
        }
        let remaining_in_vol = self.volumes[idx].1.saturating_sub(local_offset);
        let to_read = (buf.len() as u64).min(remaining_in_vol) as usize;
        let n = file.read(&mut buf[..to_read])?;
        self.current_local_pos = self.current_local_pos.saturating_add(n as u64);
        self.pos = self.pos.saturating_add(n as u64);
        Ok(n)
    }
}

impl Seek for SplitVolumeReader {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let next: i128 = match pos {
            SeekFrom::Start(o) => o as i128,
            SeekFrom::Current(d) => self.pos as i128 + d as i128,
            SeekFrom::End(d) => self.total_len as i128 + d as i128,
        };
        if next < 0 || next > u64::MAX as i128 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid seek offset in split volume",
            ));
        }
        self.pos = next as u64;
        Ok(self.pos)
    }
}

fn detect_split_volumes_checked(path: &Path) -> CoreResult<Option<Vec<PathBuf>>> {
    let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
        return Ok(None);
    };
    let Some((base, ext)) = fname.rsplit_once('.') else {
        return Ok(None);
    };
    if ext.len() != 3 || !ext.bytes().all(|b| b.is_ascii_digit()) {
        return Ok(None);
    }
    let Ok(part_num) = ext.parse::<usize>() else {
        return Ok(None);
    };
    if part_num == 0 {
        return Ok(None);
    }
    let parent = path.parent().unwrap_or_else(|| Path::new(""));
    let first = parent.join(format!("{base}.001"));
    if !to_windows_long_path(&first).exists() {
        if part_num > 1 {
            return Err(CoreError::CorruptedArchive(format!(
                "Missing first split volume '{}'",
                first.display()
            )));
        }
        return Ok(None);
    }

    let mut vols = Vec::new();
    for i in 1..=999usize {
        let cand = parent.join(format!("{base}.{i:03}"));
        if !to_windows_long_path(&cand).exists() {
            if i <= part_num {
                return Err(CoreError::CorruptedArchive(format!(
                    "Missing intermediate split volume '{}'",
                    cand.display()
                )));
            }
            // Check if a later volume exists past a gap (up to 4 parts ahead)
            for probe in (i + 1)..=(i + 4).min(999) {
                let next_cand = parent.join(format!("{base}.{probe:03}"));
                if to_windows_long_path(&next_cand).exists() {
                    return Err(CoreError::CorruptedArchive(format!(
                        "Missing split volume '{}' before '{}'",
                        cand.display(),
                        next_cand.display()
                    )));
                }
            }
            break;
        }
        vols.push(cand);
    }
    if vols.is_empty() {
        Ok(None)
    } else {
        Ok(Some(vols))
    }
}

/// Detects whether `path` is part of a numeric split archive (`.001`, `.002`, ...) and
/// returns all consecutive sibling volume paths starting at `.001`.
pub fn detect_split_volumes(path: &Path) -> Option<Vec<PathBuf>> {
    detect_split_volumes_checked(path).ok().flatten()
}

/// Splits an already-created archive file into consecutive `.001`, `.002`, ... volumes
/// of at most `volume_size_bytes` each, removing the temporary unsplit source on success.
pub fn split_archive_file(source_path: &Path, volume_size_bytes: u64) -> CoreResult<Vec<PathBuf>> {
    split_archive_file_with_cancel(
        source_path,
        volume_size_bytes,
        &crate::progress::CancelToken::new(),
    )
}

pub fn split_archive_file_with_cancel(
    source_path: &Path,
    volume_size_bytes: u64,
    cancel: &crate::progress::CancelToken,
) -> CoreResult<Vec<PathBuf>> {
    if cancel.is_cancelled() {
        return Err(CoreError::Cancelled);
    }
    if volume_size_bytes < MIN_SPLIT_VOLUME_BYTES {
        return Err(CoreError::Other(format!(
            "Split volume size must be at least {MIN_SPLIT_VOLUME_BYTES} bytes"
        )));
    }
    let long_src = to_windows_long_path(source_path);
    let total_size = fs::metadata(&long_src)?.len();
    if total_size <= volume_size_bytes {
        // Fits cleanly in a single volume; still emit `.001` for predictable caller contract
        let part1 = PathBuf::from(format!("{}.001", source_path.display()));
        let long_p1 = to_windows_long_path(&part1);
        if long_p1.exists() {
            let _ = fs::remove_file(&long_p1);
        }
        fs::rename(&long_src, &long_p1)?;
        return Ok(vec![part1]);
    }

    let mut src = File::open(&long_src)?;
    let mut created: Vec<PathBuf> = Vec::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut remaining_total = total_size;
    let mut part_idx = 1usize;

    let write_res: CoreResult<()> = (|| {
        while remaining_total > 0 {
            if part_idx > 999 {
                return Err(CoreError::Other(
                    "Archive requires more than 999 split volumes".to_string(),
                ));
            }
            let part_path = PathBuf::from(format!("{}.{part_idx:03}", source_path.display()));
            let long_part = to_windows_long_path(&part_path);
            let mut out = BufWriter::with_capacity(256 * 1024, File::create(&long_part)?);
            created.push(part_path);

            let mut remaining_part = volume_size_bytes.min(remaining_total);
            while remaining_part > 0 {
                if cancel.is_cancelled() {
                    return Err(CoreError::Cancelled);
                }
                let to_read = (remaining_part as usize).min(buf.len());
                let n = src.read(&mut buf[..to_read])?;
                if n == 0 {
                    break;
                }
                out.write_all(&buf[..n])?;
                remaining_part -= n as u64;
                remaining_total -= n as u64;
            }
            out.flush()?;
            part_idx += 1;
        }
        Ok(())
    })();

    if let Err(e) = write_res {
        for p in &created {
            let _ = fs::remove_file(to_windows_long_path(p));
        }
        return Err(e);
    }

    drop(src);
    let _ = fs::remove_file(&long_src);
    Ok(created)
}
