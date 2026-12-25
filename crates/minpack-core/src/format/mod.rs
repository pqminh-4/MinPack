pub mod iso_fmt;
pub mod modify;
pub mod mpk_fmt;
pub mod rar_fmt;
pub mod sevenz_fmt;
pub mod single_fmt;
pub mod split;
pub mod tar_fmt;
pub mod zip_fmt;

pub use modify::{ArchiveMutation, ModifyOptions, ModifyReport, modify_archive};
pub use split::{
    BackingSource, SourceStream, detect_split_volumes, split_archive_file,
    split_archive_file_with_cancel,
};

use crate::encoding::{EncodingChoice, EncodingReport, decode_archive_paths};
use crate::error::{CoreError, CoreResult};
use crate::progress::{
    CancelToken, CompressOptions, CompressReport, CreateFormat, ExtractOptions, ExtractReport,
    ProgressSink, VerifyReport,
};
use crate::security::{is_os_junk_entry, to_windows_long_path};
use crate::vfs::VfsTree;
use lru::LruCache;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::io::{Read, Seek, SeekFrom};
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use walkdir::WalkDir;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ArchiveFormat {
    Zip,
    SevenZ,
    Rar,
    Tar,
    TarZst,
    TarGz,
    TarXz,
    TarBz2,
    Gzip,
    Zstd,
    Xz,
    Bzip2,
    Iso,
    MpkVault,
}

impl ArchiveFormat {
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Zip => "ZIP",
            Self::SevenZ => "7-Zip (.7z)",
            Self::Rar => "RAR",
            Self::Tar => "TAR",
            Self::TarZst => "TAR + Zstandard (.tar.zst)",
            Self::TarGz => "TAR + Gzip (.tar.gz)",
            Self::TarXz => "TAR + XZ (.tar.xz)",
            Self::TarBz2 => "TAR + BZip2 (.tar.bz2)",
            Self::Gzip => "Gzip (.gz)",
            Self::Zstd => "Zstandard (.zst)",
            Self::Xz => "XZ (.xz)",
            Self::Bzip2 => "BZip2 (.bz2)",
            Self::Iso => "ISO / UDF Disc Image",
            Self::MpkVault => "MinPack Vault (.mpk)",
        }
    }

    pub fn supports_rewrite_utf8(self) -> bool {
        matches!(self, Self::Zip)
    }

    pub fn supports_modify(self) -> bool {
        matches!(self, Self::Zip | Self::MpkVault | Self::SevenZ)
    }
}

#[derive(Debug, Clone)]
pub struct RawEntry {
    pub id: u32,
    pub raw_path_bytes: Vec<u8>,
    pub is_utf8_flagged: bool,
    pub is_dir: bool,
    pub is_symlink: bool,
    pub uncompressed_size: u64,
    pub compressed_size: u64,
    pub modified_ts: Option<i64>,
    pub crc32: Option<u32>,
    pub encrypted: bool,
    pub compression_method: String,
}

pub trait ArchiveDriver: Send + Sync {
    fn format(&self) -> ArchiveFormat;
    fn archive_path(&self) -> &Path;
    fn entries(&self) -> &[RawEntry];
    fn is_solid(&self) -> bool {
        false
    }
    fn encryption_summary(&self) -> Option<String> {
        None
    }
    /// Total number of authenticated 1 MiB AEAD chunks (non-zero for MinPack Vault `.mpk`).
    fn total_aead_chunks(&self) -> u64 {
        0
    }

    fn read_entry_bytes(
        &self,
        entry_id: u32,
        password: Option<&[u8]>,
        max_bytes: usize,
    ) -> CoreResult<Vec<u8>>;

    #[allow(clippy::too_many_arguments)]
    fn extract_entries(
        &self,
        entry_ids: &[u32],
        decoded_paths: &[String],
        dest_dir: &Path,
        opts: &ExtractOptions,
        task_id: &str,
        progress: &dyn ProgressSink,
        cancel: &CancelToken,
    ) -> CoreResult<ExtractReport>;

    fn verify_integrity(
        &self,
        password: Option<&[u8]>,
        task_id: &str,
        progress: &dyn ProgressSink,
        cancel: &CancelToken,
    ) -> CoreResult<VerifyReport>;
}

/// Detects archive format primarily by magic bytes (probing compressed streams to distinguish
/// tarballs from single-file `.gz`/`.zst`/`.xz`/`.bz2`), falling back to file extension.
pub fn detect_format(path: &Path) -> CoreResult<ArchiveFormat> {
    let source = BackingSource::from_path(path)?;
    detect_format_from_source(&source)
}

pub fn detect_format_from_source(source: &BackingSource) -> CoreResult<ArchiveFormat> {
    let mut stream = source.open_stream()?;
    let mut header = [0u8; 512];
    let mut n = 0usize;
    while n < header.len() {
        let got = stream.read(&mut header[n..])?;
        if got == 0 {
            break;
        }
        n += got;
    }
    let head = &header[..n];

    // MinPack Vault: "MPK2" (v2) or legacy "MPK1" (handled cleanly with UnsupportedVaultVersion)
    if head.starts_with(b"MPK2") || head.starts_with(b"MPK1") {
        return Ok(ArchiveFormat::MpkVault);
    }
    // 7-Zip: 37 7A BC AF 27 1C
    if head.starts_with(&[0x37, 0x7A, 0xBC, 0xAF, 0x27, 0x1C]) {
        return Ok(ArchiveFormat::SevenZ);
    }
    // RAR4 / RAR5: 52 61 72 21 1A 07 00 or 01 00
    if head.starts_with(&[0x52, 0x61, 0x72, 0x21, 0x1A, 0x07]) {
        return Ok(ArchiveFormat::Rar);
    }
    // ZIP: PK\x03\x04, PK\x05\x06 (empty), PK\x07\x08
    if head.starts_with(&[0x50, 0x4B, 0x03, 0x04])
        || head.starts_with(&[0x50, 0x4B, 0x05, 0x06])
        || head.starts_with(&[0x50, 0x4B, 0x07, 0x08])
    {
        return Ok(ArchiveFormat::Zip);
    }

    // Compressed stream magic bytes: probe inner 512-byte header to separate TAR from single-file!
    if head.starts_with(&[0x28, 0xB5, 0x2F, 0xFD]) {
        let is_tar = single_fmt::probe_is_tar_payload(source.open_stream()?, ArchiveFormat::Zstd);
        return Ok(if is_tar {
            ArchiveFormat::TarZst
        } else {
            ArchiveFormat::Zstd
        });
    }
    if head.starts_with(&[0x1F, 0x8B]) {
        let is_tar = single_fmt::probe_is_tar_payload(source.open_stream()?, ArchiveFormat::Gzip);
        return Ok(if is_tar {
            ArchiveFormat::TarGz
        } else {
            ArchiveFormat::Gzip
        });
    }
    if head.starts_with(&[0xFD, 0x37, 0x7A, 0x58, 0x5A, 0x00]) {
        let is_tar = single_fmt::probe_is_tar_payload(source.open_stream()?, ArchiveFormat::Xz);
        return Ok(if is_tar {
            ArchiveFormat::TarXz
        } else {
            ArchiveFormat::Xz
        });
    }
    if head.starts_with(b"BZh") {
        let is_tar = single_fmt::probe_is_tar_payload(source.open_stream()?, ArchiveFormat::Bzip2);
        return Ok(if is_tar {
            ArchiveFormat::TarBz2
        } else {
            ArchiveFormat::Bzip2
        });
    }
    // Plain TAR ustar magic at offset 257
    if head.len() >= 263 && &head[257..262] == b"ustar" {
        return Ok(ArchiveFormat::Tar);
    }

    // Check ISO 9660 / UDF signatures at sector 16 (offset 0x8001) or sector 17 (0x8801)
    for iso_off in [0x8001u64, 0x8801u64] {
        if stream.seek(SeekFrom::Start(iso_off)).is_ok() {
            let mut iso_sig = [0u8; 5];
            if stream.read_exact(&mut iso_sig).is_ok()
                && (&iso_sig == b"CD001"
                    || &iso_sig == b"BEA01"
                    || &iso_sig == b"NSR02"
                    || &iso_sig == b"NSR03")
            {
                return Ok(ArchiveFormat::Iso);
            }
        }
    }

    // Extension fallback (strip trailing `.001` split suffix if present)
    let display = source.display_path();
    let raw_lower = display
        .file_name()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let lower = if let Some((base, ext)) = raw_lower.rsplit_once('.') {
        if ext.len() == 3 && ext.bytes().all(|b| b.is_ascii_digit()) {
            base
        } else {
            raw_lower.as_str()
        }
    } else {
        raw_lower.as_str()
    };

    if lower.ends_with(".mpk") {
        Ok(ArchiveFormat::MpkVault)
    } else if lower.ends_with(".zip")
        || lower.ends_with(".jar")
        || lower.ends_with(".apk")
        || lower.ends_with(".docx")
        || lower.ends_with(".xlsx")
        || lower.ends_with(".pptx")
        || lower.ends_with(".cbz")
    {
        Ok(ArchiveFormat::Zip)
    } else if lower.ends_with(".7z") {
        Ok(ArchiveFormat::SevenZ)
    } else if lower.ends_with(".rar") || lower.ends_with(".cbr") {
        Ok(ArchiveFormat::Rar)
    } else if lower.ends_with(".tar.zst") || lower.ends_with(".tzst") {
        Ok(ArchiveFormat::TarZst)
    } else if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
        Ok(ArchiveFormat::TarGz)
    } else if lower.ends_with(".tar.xz") || lower.ends_with(".txz") {
        Ok(ArchiveFormat::TarXz)
    } else if lower.ends_with(".tar.bz2") || lower.ends_with(".tbz2") {
        Ok(ArchiveFormat::TarBz2)
    } else if lower.ends_with(".zst") {
        Ok(ArchiveFormat::Zstd)
    } else if lower.ends_with(".gz") {
        Ok(ArchiveFormat::Gzip)
    } else if lower.ends_with(".xz") {
        Ok(ArchiveFormat::Xz)
    } else if lower.ends_with(".bz2") {
        Ok(ArchiveFormat::Bzip2)
    } else if lower.ends_with(".tar") {
        Ok(ArchiveFormat::Tar)
    } else if lower.ends_with(".iso") || lower.ends_with(".udf") {
        Ok(ArchiveFormat::Iso)
    } else {
        Err(CoreError::UnsupportedFormat(display.display().to_string()))
    }
}

/// Bounded in-memory LRU cache (64 MiB default) so zero-extract previews never write temp files.
/// Keys include an authentication fingerprint so encrypted entries are never served without valid auth.
type PreviewCacheKey = (u32, Option<[u8; 16]>);

struct BoundedPreviewCache {
    lru: LruCache<PreviewCacheKey, Arc<Vec<u8>>>,
    total_bytes: usize,
    max_bytes: usize,
}

impl BoundedPreviewCache {
    fn new(max_bytes: usize) -> Self {
        Self {
            lru: LruCache::new(NonZeroUsize::new(256).unwrap()),
            total_bytes: 0,
            max_bytes,
        }
    }

    fn key(entry_id: u32, password: Option<&[u8]>) -> (u32, Option<[u8; 16]>) {
        let fp = password.filter(|p| !p.is_empty()).map(|pw| {
            let h = blake3::hash(pw);
            let mut out = [0u8; 16];
            out.copy_from_slice(&h.as_bytes()[..16]);
            out
        });
        (entry_id, fp)
    }

    fn get(&mut self, entry_id: u32, password: Option<&[u8]>) -> Option<Arc<Vec<u8>>> {
        let k = Self::key(entry_id, password);
        self.lru.get(&k).cloned()
    }

    fn insert(&mut self, entry_id: u32, password: Option<&[u8]>, data: Arc<Vec<u8>>) {
        let sz = data.len();
        if sz > self.max_bytes {
            return;
        }
        let k = Self::key(entry_id, password);
        while self.total_bytes + sz > self.max_bytes {
            if let Some((_, evicted)) = self.lru.pop_lru() {
                self.total_bytes = self.total_bytes.saturating_sub(evicted.len());
            } else {
                break;
            }
        }
        // Use `push` instead of `put` so capacity-evicted entries (beyond 256) also decrement `total_bytes`!
        if let Some((_, evicted)) = self.lru.push(k, data) {
            self.total_bytes = self.total_bytes.saturating_sub(evicted.len());
        }
        self.total_bytes += sz;
    }
}

/// High-level opened archive session with decoded paths, VFS tree, encoding report, and RAM preview cache.
pub struct OpenedArchive {
    pub driver: Box<dyn ArchiveDriver>,
    pub decoded_paths: Vec<String>,
    pub encoding_choice: EncodingChoice,
    pub encoding_report: EncodingReport,
    pub vfs: VfsTree,
    pub archive_size: u64,
    preview_cache: Mutex<BoundedPreviewCache>,
}

impl OpenedArchive {
    pub fn open(
        path: &Path,
        password: Option<&[u8]>,
        keyfile_path: Option<&Path>,
        encoding: EncodingChoice,
    ) -> CoreResult<Self> {
        let source = BackingSource::from_path(path)?;
        Self::open_source(source, password, keyfile_path, encoding)
    }

    /// Opens an archive strictly from RAM bytes (0 temp files written to disk) — ideal for
    /// browsing nested archives directly from MinPack's RAM preview cache.
    pub fn open_from_bytes(
        virtual_name: &str,
        bytes: Arc<Vec<u8>>,
        password: Option<&[u8]>,
        keyfile_path: Option<&Path>,
        encoding: EncodingChoice,
    ) -> CoreResult<Self> {
        let source = BackingSource::from_memory(virtual_name, bytes);
        Self::open_source(source, password, keyfile_path, encoding)
    }

    pub fn open_with_options(
        path: &Path,
        password: Option<&[u8]>,
        keyfile_path: Option<&Path>,
        encoding: EncodingChoice,
        allow_high_ratio: bool,
    ) -> CoreResult<Self> {
        let source = BackingSource::from_path(path)?;
        Self::open_source_with_cancel(
            source,
            password,
            keyfile_path,
            encoding,
            allow_high_ratio,
            &CancelToken::new(),
        )
    }

    pub fn open_with_cancel(
        path: &Path,
        password: Option<&[u8]>,
        keyfile_path: Option<&Path>,
        encoding: EncodingChoice,
        allow_high_ratio: bool,
        cancel: &CancelToken,
    ) -> CoreResult<Self> {
        let source = BackingSource::from_path(path)?;
        Self::open_source_with_cancel(
            source,
            password,
            keyfile_path,
            encoding,
            allow_high_ratio,
            cancel,
        )
    }

    pub fn open_source(
        source: BackingSource,
        password: Option<&[u8]>,
        keyfile_path: Option<&Path>,
        encoding: EncodingChoice,
    ) -> CoreResult<Self> {
        Self::open_source_with_cancel(
            source,
            password,
            keyfile_path,
            encoding,
            false,
            &CancelToken::new(),
        )
    }

    pub fn open_source_with_cancel(
        source: BackingSource,
        password: Option<&[u8]>,
        keyfile_path: Option<&Path>,
        encoding: EncodingChoice,
        allow_high_ratio: bool,
        cancel: &CancelToken,
    ) -> CoreResult<Self> {
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }
        let format = detect_format_from_source(&source)?;
        let archive_size = source.total_len();

        let driver: Box<dyn ArchiveDriver> = match format {
            ArchiveFormat::Zip => Box::new(zip_fmt::ZipDriver::open_source(source)?),
            ArchiveFormat::SevenZ => {
                Box::new(sevenz_fmt::SevenZDriver::open_source(source, password)?)
            }
            ArchiveFormat::Rar => Box::new(rar_fmt::RarDriver::open_source(source, password)?),
            ArchiveFormat::Iso => Box::new(iso_fmt::IsoDriver::open_source(source)?),
            ArchiveFormat::Tar
            | ArchiveFormat::TarZst
            | ArchiveFormat::TarGz
            | ArchiveFormat::TarXz
            | ArchiveFormat::TarBz2 => Box::new(tar_fmt::TarDriver::open_source_with_options(
                source,
                format,
                allow_high_ratio,
                cancel,
            )?),
            ArchiveFormat::Gzip
            | ArchiveFormat::Zstd
            | ArchiveFormat::Xz
            | ArchiveFormat::Bzip2 => {
                Box::new(single_fmt::SingleFileDriver::open_source_with_options(
                    source,
                    format,
                    allow_high_ratio,
                    cancel,
                )?)
            }
            ArchiveFormat::MpkVault => Box::new(mpk_fmt::MpkDriver::open_source(
                source,
                password,
                keyfile_path,
            )?),
        };

        let (decoded_paths, encoding_report) = decode_archive_paths(driver.entries(), encoding);
        let vfs = VfsTree::build(driver.entries(), &decoded_paths);

        Ok(Self {
            driver,
            decoded_paths,
            encoding_choice: encoding,
            encoding_report,
            vfs,
            archive_size,
            preview_cache: Mutex::new(BoundedPreviewCache::new(64 * 1024 * 1024)),
        })
    }

    /// Instant live encoding override without re-reading the archive from disk!
    pub fn set_encoding(&mut self, encoding: EncodingChoice) {
        let (decoded_paths, encoding_report) =
            decode_archive_paths(self.driver.entries(), encoding);
        self.vfs = VfsTree::build(self.driver.entries(), &decoded_paths);
        self.decoded_paths = decoded_paths;
        self.encoding_report = encoding_report;
        self.encoding_choice = encoding;
    }

    /// Reads an entry strictly into RAM (with LRU caching) for zero-disk-write previews.
    /// Enforces both `max_bytes` and password authorization on cache hits.
    pub fn read_entry_cached(
        &self,
        entry_id: u32,
        password: Option<&[u8]>,
        max_bytes: usize,
    ) -> CoreResult<Arc<Vec<u8>>> {
        if let Some(hit) = self.preview_cache.lock().get(entry_id, password) {
            if hit.len() > max_bytes {
                return Err(CoreError::PreviewTooLarge {
                    size: hit.len() as u64,
                    limit: max_bytes,
                });
            }
            return Ok(hit);
        }
        let bytes = self
            .driver
            .read_entry_bytes(entry_id, password, max_bytes)?;
        let arc = Arc::new(bytes);
        self.preview_cache
            .lock()
            .insert(entry_id, password, arc.clone());
        Ok(arc)
    }

    pub fn extract(
        &self,
        selected_paths: Option<&[String]>,
        dest_dir: &Path,
        opts: &ExtractOptions,
        task_id: &str,
        progress: &dyn ProgressSink,
        cancel: &CancelToken,
    ) -> CoreResult<ExtractReport> {
        let override_paths = opts
            .encoding_override
            .filter(|&enc| enc != self.encoding_choice)
            .map(|enc| decode_archive_paths(self.driver.entries(), enc).0);
        let active_paths: &[String] = override_paths.as_deref().unwrap_or(&self.decoded_paths);

        let entry_ids: Vec<u32> = match selected_paths {
            Some(paths) if !paths.is_empty() => {
                if let Some(ref ov) = override_paths {
                    let temp_vfs = VfsTree::build(self.driver.entries(), ov);
                    temp_vfs.collect_entry_ids_for_paths(paths)
                } else {
                    self.vfs.collect_entry_ids_for_paths(paths)
                }
            }
            _ => self.driver.entries().iter().map(|e| e.id).collect(),
        };

        self.driver.extract_entries(
            &entry_ids,
            active_paths,
            dest_dir,
            opts,
            task_id,
            progress,
            cancel,
        )
    }

    pub fn verify(
        &self,
        password: Option<&[u8]>,
        task_id: &str,
        progress: &dyn ProgressSink,
        cancel: &CancelToken,
    ) -> CoreResult<VerifyReport> {
        self.driver
            .verify_integrity(password, task_id, progress, cancel)
    }
}

#[derive(Debug, Clone)]
pub struct SourceFileItem {
    pub disk_path: PathBuf,
    pub archive_rel_path: String,
    pub is_dir: bool,
    pub size: u64,
}

/// Walks one or more input paths (files or directories) into clean UTF-8 NFC archive entries.
/// Safely skips symlinks/junctions, supports Windows long paths, normalizes `.` / drive roots,
/// and disambiguates duplicate archive paths across multiple roots.
pub fn collect_input_files(
    inputs: &[PathBuf],
    skip_os_junk: bool,
) -> CoreResult<Vec<SourceFileItem>> {
    collect_input_files_with_cancel(inputs, skip_os_junk, &CancelToken::new())
}

pub fn collect_input_files_with_cancel(
    inputs: &[PathBuf],
    skip_os_junk: bool,
    cancel: &CancelToken,
) -> CoreResult<Vec<SourceFileItem>> {
    use std::collections::HashSet;
    use std::path::Component;
    use unicode_normalization::UnicodeNormalization;

    let mut items = Vec::new();
    let mut seen_rel: HashSet<String> = HashSet::new();

    for root in inputs {
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }
        let long_root = to_windows_long_path(root);
        let meta = std::fs::symlink_metadata(&long_root)?;
        if meta.file_type().is_symlink() {
            continue;
        }

        if meta.is_file() {
            let base_name = root
                .file_name()
                .map(|s| s.to_string_lossy().nfc().collect::<String>())
                .unwrap_or_else(|| "file".to_string());
            if skip_os_junk && is_os_junk_entry(&base_name) {
                continue;
            }
            let unique_name = disambiguate_rel_path(&base_name, false, &mut seen_rel);
            items.push(SourceFileItem {
                disk_path: root.clone(),
                archive_rel_path: unique_name,
                is_dir: false,
                size: meta.len(),
            });
        } else if meta.is_dir() {
            let root_name_opt = root
                .file_name()
                .map(|s| s.to_string_lossy().nfc().collect::<String>())
                .filter(|s| !s.is_empty() && s != "." && s != "..");
            let root_prefix =
                root_name_opt.map(|name| disambiguate_rel_path(&name, true, &mut seen_rel));

            for entry in WalkDir::new(&long_root).follow_links(false) {
                if cancel.is_cancelled() {
                    return Err(CoreError::Cancelled);
                }
                let entry = entry.map_err(|e| CoreError::Other(e.to_string()))?;
                if entry.file_type().is_symlink() {
                    continue;
                }
                let path = entry.path();
                let rel_from_root = path.strip_prefix(&long_root).unwrap_or(path);
                let mut parts: Vec<String> = Vec::new();
                if let Some(ref rp) = root_prefix {
                    parts.push(rp.trim_end_matches('/').to_string());
                }
                for comp in rel_from_root.components() {
                    if let Component::Normal(seg) = comp {
                        let s: String = seg.to_string_lossy().nfc().collect();
                        if !s.is_empty() {
                            parts.push(s);
                        }
                    }
                }
                if parts.is_empty() {
                    continue;
                }
                let rel_nfc = parts.join("/");
                if skip_os_junk && is_os_junk_entry(&rel_nfc) {
                    continue;
                }
                let is_dir = entry.file_type().is_dir();
                let archive_rel = if is_dir {
                    format!("{rel_nfc}/")
                } else {
                    rel_nfc
                };
                if !seen_rel.insert(archive_rel.clone()) && !is_dir {
                    continue;
                }
                let size = if is_dir {
                    0
                } else {
                    entry.metadata().map(|m| m.len()).unwrap_or(0)
                };
                items.push(SourceFileItem {
                    disk_path: path.to_path_buf(),
                    archive_rel_path: archive_rel,
                    is_dir,
                    size,
                });
            }
        }
    }
    Ok(items)
}

fn disambiguate_rel_path(
    base: &str,
    is_dir: bool,
    seen: &mut std::collections::HashSet<String>,
) -> String {
    let candidate = if is_dir {
        format!("{base}/")
    } else {
        base.to_string()
    };
    if seen.insert(candidate.clone()) {
        return candidate;
    }
    let (stem, ext) = if is_dir {
        (base, "")
    } else if let Some((s, e)) = base.rsplit_once('.') {
        (s, e)
    } else {
        (base, "")
    };
    for i in 2..10_000u32 {
        let next = if is_dir {
            format!("{stem} ({i})/")
        } else if ext.is_empty() {
            format!("{stem} ({i})")
        } else {
            format!("{stem} ({i}).{ext}")
        };
        if seen.insert(next.clone()) {
            return next;
        }
    }
    candidate
}

/// RAII guard that removes a partially written output file unless `.defuse()` is called on success.
pub(crate) struct PartialFileGuard {
    path: Option<PathBuf>,
}

impl PartialFileGuard {
    pub(crate) fn new(path: PathBuf) -> Self {
        Self { path: Some(path) }
    }

    pub(crate) fn defuse(&mut self) {
        self.path = None;
    }
}

impl Drop for PartialFileGuard {
    fn drop(&mut self) {
        if let Some(p) = self.path.take() {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// Converts a `SystemTime` (including pre-1970 dates) into a signed Unix timestamp.
pub(crate) fn system_time_to_unix_i64(t: std::time::SystemTime) -> Option<i64> {
    match t.duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => i64::try_from(d.as_secs()).ok(),
        Err(err) => i64::try_from(err.duration().as_secs())
            .ok()
            .and_then(|s| s.checked_neg()),
    }
}

/// Drains a reader into a discard sink in 64 KiB chunks while checking `CancelToken`.
pub(crate) fn drain_with_cancel<R: Read + ?Sized>(
    reader: &mut R,
    cancel: &CancelToken,
) -> CoreResult<u64> {
    let mut buf = [0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        total = total.saturating_add(n as u64);
    }
    Ok(total)
}

/// Reader wrapper that aborts mid-stream immediately when `CancelToken` is set.
pub(crate) struct CancelReader<'a, R: Read> {
    inner: R,
    cancel: &'a CancelToken,
    cancelled: bool,
}

impl<'a, R: Read> CancelReader<'a, R> {
    pub(crate) fn new(inner: R, cancel: &'a CancelToken) -> Self {
        Self {
            inner,
            cancel,
            cancelled: false,
        }
    }

    pub(crate) fn was_cancelled(&self) -> bool {
        self.cancelled
    }
}

impl<R: Read> Read for CancelReader<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.cancel.is_cancelled() {
            self.cancelled = true;
            return Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "cancelled",
            ));
        }
        self.inner.read(buf)
    }
}

/// Shared discard `Write` sink that aborts immediately when `CancelToken` is triggered
/// while counting verified bytes.
pub(crate) struct CancelSink<'a> {
    pub cancel: &'a CancelToken,
    pub written: u64,
    pub cancelled: bool,
}

impl<'a> CancelSink<'a> {
    pub(crate) fn new(cancel: &'a CancelToken) -> Self {
        Self {
            cancel,
            written: 0,
            cancelled: false,
        }
    }
}

impl std::io::Write for CancelSink<'_> {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        if self.cancel.is_cancelled() {
            self.cancelled = true;
            return Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "cancelled",
            ));
        }
        self.written = self.written.saturating_add(data.len() as u64);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Maps MinPack's 1..=9 compression slider into Zstandard levels 1..=19.
pub(crate) fn map_level_to_zstd(level: i32) -> i32 {
    match level.clamp(1, 9) {
        1 => 1,
        2 => 2,
        3 => 3,
        4 => 5,
        5 => 7,
        6 => 10,
        7 => 13,
        8 => 16,
        _ => 19,
    }
}

/// Computes space savings percentage `(1 - out / in) * 100`.
pub(crate) fn ratio_percent(input_bytes: u64, output_bytes: u64) -> f32 {
    if input_bytes > 0 {
        (1.0 - (output_bytes as f64 / input_bytes as f64)) as f32 * 100.0
    } else {
        0.0
    }
}

/// Creates a new archive in the requested format using multi-core acceleration.
/// If `opts.split_size_bytes` is set, splits the resulting archive into `.001`, `.002`, ... volumes.
pub fn create_archive(
    inputs: &[PathBuf],
    output_path: &Path,
    opts: &CompressOptions,
    task_id: &str,
    progress: &dyn ProgressSink,
    cancel: &CancelToken,
) -> CoreResult<CompressReport> {
    // Fail fast BEFORE compressing if split size is invalid
    if let Some(vol_size) = opts.split_size_bytes
        && vol_size < split::MIN_SPLIT_VOLUME_BYTES
    {
        return Err(CoreError::Other(format!(
            "Split volume size must be at least {} bytes",
            split::MIN_SPLIT_VOLUME_BYTES
        )));
    }

    let mut report = match opts.format {
        CreateFormat::Zip | CreateFormat::ZipZstd => {
            zip_fmt::create_zip_archive(inputs, output_path, opts, task_id, progress, cancel)?
        }
        CreateFormat::Tar
        | CreateFormat::TarZst
        | CreateFormat::TarGz
        | CreateFormat::TarXz
        | CreateFormat::TarBz2 => {
            tar_fmt::create_tar_archive(inputs, output_path, opts, task_id, progress, cancel)?
        }
        CreateFormat::SevenZ => {
            sevenz_fmt::create_sevenz_archive(inputs, output_path, opts, task_id, progress, cancel)?
        }
        CreateFormat::MpkVault => {
            mpk_fmt::create_mpk_vault(inputs, output_path, opts, task_id, progress, cancel)?
        }
    };

    if let Some(vol_size) = opts.split_size_bytes {
        let vols = split_archive_file_with_cancel(output_path, vol_size, cancel)?;
        if let Some(first) = vols.first() {
            report.output_path = first.to_string_lossy().into_owned();
        }
    }
    Ok(report)
}
