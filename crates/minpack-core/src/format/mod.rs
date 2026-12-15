pub mod iso_fmt;
pub mod mpk_fmt;
pub mod rar_fmt;
pub mod sevenz_fmt;
pub mod tar_fmt;
pub mod zip_fmt;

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
use std::fs::File;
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
            Self::Iso => "ISO / UDF Disc Image",
            Self::MpkVault => "MinPack Vault (.mpk)",
        }
    }

    pub fn supports_rewrite_utf8(self) -> bool {
        matches!(self, Self::Zip)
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

/// Detects archive format primarily by magic bytes, falling back to file extension.
pub fn detect_format(path: &Path) -> CoreResult<ArchiveFormat> {
    let mut file = File::open(to_windows_long_path(path))?;
    let mut header = [0u8; 512];
    let n = file.read(&mut header)?;
    let head = &header[..n];

    // MinPack Vault: "MPK1"
    if head.starts_with(b"MPK1") {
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
    // Zstandard frame magic: 28 B5 2F FD
    if head.starts_with(&[0x28, 0xB5, 0x2F, 0xFD]) {
        return Ok(ArchiveFormat::TarZst);
    }
    // Gzip magic: 1F 8B
    if head.starts_with(&[0x1F, 0x8B]) {
        return Ok(ArchiveFormat::TarGz);
    }
    // XZ magic: FD 37 7A 58 5A 00
    if head.starts_with(&[0xFD, 0x37, 0x7A, 0x58, 0x5A, 0x00]) {
        return Ok(ArchiveFormat::TarXz);
    }
    // BZip2 magic: BZh
    if head.starts_with(b"BZh") {
        return Ok(ArchiveFormat::TarBz2);
    }
    // Plain TAR ustar magic at offset 257
    if head.len() >= 263 && &head[257..262] == b"ustar" {
        return Ok(ArchiveFormat::Tar);
    }

    // Check ISO 9660 / UDF signatures at sector 16 (offset 32768 + 1 = 32769)
    if file.seek(SeekFrom::Start(0x8001)).is_ok() {
        let mut iso_sig = [0u8; 5];
        if file.read_exact(&mut iso_sig).is_ok()
            && (&iso_sig == b"CD001"
                || &iso_sig == b"BEA01"
                || &iso_sig == b"NSR02"
                || &iso_sig == b"NSR03")
        {
            return Ok(ArchiveFormat::Iso);
        }
    }

    // Extension fallback
    let lower = path
        .file_name()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();

    if lower.ends_with(".mpk") {
        Ok(ArchiveFormat::MpkVault)
    } else if lower.ends_with(".zip")
        || lower.ends_with(".jar")
        || lower.ends_with(".apk")
        || lower.ends_with(".docx")
        || lower.ends_with(".xlsx")
        || lower.ends_with(".cbz")
    {
        Ok(ArchiveFormat::Zip)
    } else if lower.ends_with(".7z") {
        Ok(ArchiveFormat::SevenZ)
    } else if lower.ends_with(".rar") || lower.ends_with(".cbr") {
        Ok(ArchiveFormat::Rar)
    } else if lower.ends_with(".tar.zst") || lower.ends_with(".tzst") || lower.ends_with(".zst") {
        Ok(ArchiveFormat::TarZst)
    } else if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
        Ok(ArchiveFormat::TarGz)
    } else if lower.ends_with(".tar.xz") || lower.ends_with(".txz") {
        Ok(ArchiveFormat::TarXz)
    } else if lower.ends_with(".tar.bz2") || lower.ends_with(".tbz2") {
        Ok(ArchiveFormat::TarBz2)
    } else if lower.ends_with(".tar") {
        Ok(ArchiveFormat::Tar)
    } else if lower.ends_with(".iso") || lower.ends_with(".udf") {
        Ok(ArchiveFormat::Iso)
    } else {
        Err(CoreError::UnsupportedFormat(path.display().to_string()))
    }
}

/// Bounded in-memory LRU cache (64 MiB default) so zero-extract previews never write temp files.
struct BoundedPreviewCache {
    lru: LruCache<u32, Arc<Vec<u8>>>,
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

    fn get(&mut self, entry_id: u32) -> Option<Arc<Vec<u8>>> {
        self.lru.get(&entry_id).cloned()
    }

    fn insert(&mut self, entry_id: u32, data: Arc<Vec<u8>>) {
        let sz = data.len();
        if sz > self.max_bytes {
            return;
        }
        while self.total_bytes + sz > self.max_bytes {
            if let Some((_, evicted)) = self.lru.pop_lru() {
                self.total_bytes = self.total_bytes.saturating_sub(evicted.len());
            } else {
                break;
            }
        }
        if let Some(prev) = self.lru.put(entry_id, data) {
            self.total_bytes = self.total_bytes.saturating_sub(prev.len());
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
        let format = detect_format(path)?;
        let archive_size = std::fs::metadata(to_windows_long_path(path))
            .map(|m| m.len())
            .unwrap_or(0);

        let driver: Box<dyn ArchiveDriver> = match format {
            ArchiveFormat::Zip => Box::new(zip_fmt::ZipDriver::open(path)?),
            ArchiveFormat::SevenZ => Box::new(sevenz_fmt::SevenZDriver::open(path, password)?),
            ArchiveFormat::Rar => Box::new(rar_fmt::RarDriver::open(path, password)?),
            ArchiveFormat::Iso => Box::new(iso_fmt::IsoDriver::open(path)?),
            ArchiveFormat::Tar
            | ArchiveFormat::TarZst
            | ArchiveFormat::TarGz
            | ArchiveFormat::TarXz
            | ArchiveFormat::TarBz2 => Box::new(tar_fmt::TarDriver::open(path, format)?),
            ArchiveFormat::MpkVault => {
                Box::new(mpk_fmt::MpkDriver::open(path, password, keyfile_path)?)
            }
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
    pub fn read_entry_cached(
        &self,
        entry_id: u32,
        password: Option<&[u8]>,
        max_bytes: usize,
    ) -> CoreResult<Arc<Vec<u8>>> {
        if let Some(hit) = self.preview_cache.lock().get(entry_id) {
            return Ok(hit);
        }
        let bytes = self.driver.read_entry_bytes(entry_id, password, max_bytes)?;
        let arc = Arc::new(bytes);
        self.preview_cache.lock().insert(entry_id, arc.clone());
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
        let entry_ids: Vec<u32> = match selected_paths {
            Some(paths) if !paths.is_empty() => self.vfs.collect_entry_ids_for_paths(paths),
            _ => self.driver.entries().iter().map(|e| e.id).collect(),
        };

        self.driver.extract_entries(
            &entry_ids,
            &self.decoded_paths,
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
pub fn collect_input_files(inputs: &[PathBuf], skip_os_junk: bool) -> CoreResult<Vec<SourceFileItem>> {
    use unicode_normalization::UnicodeNormalization;

    let mut items = Vec::new();
    for root in inputs {
        let meta = std::fs::metadata(to_windows_long_path(root))?;
        let base_parent = root.parent().unwrap_or_else(|| Path::new(""));

        if meta.is_file() {
            let name = root
                .file_name()
                .map(|s| s.to_string_lossy().nfc().collect::<String>())
                .unwrap_or_else(|| "file".to_string());
            if skip_os_junk && is_os_junk_entry(&name) {
                continue;
            }
            items.push(SourceFileItem {
                disk_path: root.clone(),
                archive_rel_path: name,
                is_dir: false,
                size: meta.len(),
            });
        } else if meta.is_dir() {
            for entry in WalkDir::new(root).follow_links(false) {
                let entry = entry.map_err(|e| CoreError::Other(e.to_string()))?;
                let path = entry.path();
                let rel = path
                    .strip_prefix(base_parent)
                    .unwrap_or(path)
                    .to_string_lossy()
                    .replace('\\', "/");
                let rel_nfc: String = rel.trim_start_matches('/').nfc().collect();
                if rel_nfc.is_empty() {
                    continue;
                }
                if skip_os_junk && is_os_junk_entry(&rel_nfc) {
                    continue;
                }
                let is_dir = entry.file_type().is_dir();
                let size = if is_dir {
                    0
                } else {
                    entry.metadata().map(|m| m.len()).unwrap_or(0)
                };
                items.push(SourceFileItem {
                    disk_path: path.to_path_buf(),
                    archive_rel_path: if is_dir {
                        format!("{rel_nfc}/")
                    } else {
                        rel_nfc
                    },
                    is_dir,
                    size,
                });
            }
        }
    }
    Ok(items)
}

/// Creates a new archive in the requested format using multi-core acceleration.
pub fn create_archive(
    inputs: &[PathBuf],
    output_path: &Path,
    opts: &CompressOptions,
    task_id: &str,
    progress: &dyn ProgressSink,
    cancel: &CancelToken,
) -> CoreResult<CompressReport> {
    match opts.format {
        CreateFormat::Zip | CreateFormat::ZipZstd => {
            zip_fmt::create_zip_archive(inputs, output_path, opts, task_id, progress, cancel)
        }
        CreateFormat::TarZst | CreateFormat::TarGz | CreateFormat::TarXz => {
            tar_fmt::create_tar_archive(inputs, output_path, opts, task_id, progress, cancel)
        }
        CreateFormat::SevenZ => {
            sevenz_fmt::create_sevenz_archive(inputs, output_path, opts, task_id, progress, cancel)
        }
        CreateFormat::MpkVault => {
            mpk_fmt::create_mpk_vault(inputs, output_path, opts, task_id, progress, cancel)
        }
    }
}
