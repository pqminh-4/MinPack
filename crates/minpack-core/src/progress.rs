use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use zeroize::Zeroizing;

#[derive(Debug, Clone, Default)]
pub struct CancelToken {
    inner: Arc<AtomicBool>,
}

impl CancelToken {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn cancel(&self) {
        self.inner.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.inner.load(Ordering::Relaxed)
    }

    pub fn raw(&self) -> &AtomicBool {
        &self.inner
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgressEvent {
    pub task_id: String,
    pub phase: String,
    pub current_file: String,
    pub files_done: u64,
    pub files_total: u64,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub speed_bps: u64,
    pub eta_seconds: Option<u64>,
    pub percent: f32,
}

pub trait ProgressSink: Send + Sync {
    fn on_progress(&self, event: ProgressEvent);
}

pub struct NoopProgress;
impl ProgressSink for NoopProgress {
    fn on_progress(&self, _event: ProgressEvent) {}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[derive(Default)]
pub enum SmartExtractMode {
    /// Extract directly if archive has 1 root folder; wrap in `<stem>/` if multiple loose files.
    #[default]
    Smart,
    /// Extract directly into destination folder without creating wrapper folder.
    Direct,
    /// Always extract into `<dest>/<archive_stem>/`.
    IntoSubfolder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[derive(Default)]
pub enum OverwritePolicy {
    #[default]
    Overwrite,
    Skip,
    Rename,
}

#[derive(Debug, Clone)]
pub struct ExtractOptions {
    pub mode: SmartExtractMode,
    pub overwrite: OverwritePolicy,
    pub password: Option<Zeroizing<String>>,
    pub keyfile_path: Option<PathBuf>,
    pub strip_os_junk: bool,
    pub allow_high_ratio: bool,
    pub threads: usize,
    pub encoding_override: Option<crate::encoding::EncodingChoice>,
    pub restore_mtime: bool,
    pub flat_extract: bool,
}

impl Default for ExtractOptions {
    fn default() -> Self {
        Self {
            mode: SmartExtractMode::Smart,
            overwrite: OverwritePolicy::Overwrite,
            password: None,
            keyfile_path: None,
            strip_os_junk: true,
            allow_high_ratio: false,
            threads: num_threads_default(),
            encoding_override: None,
            restore_mtime: true,
            flat_extract: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CreateFormat {
    Zip,
    ZipZstd,
    SevenZ,
    TarZst,
    TarGz,
    TarXz,
    MpkVault,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[derive(Default)]
pub enum Argon2Preset {
    /// 64 MiB RAM, 3 iterations, 4 lanes — fast interactive (~150-300ms)
    #[default]
    Balanced,
    /// 256 MiB RAM, 4 iterations, 4 lanes — high security (~800ms-1.5s)
    Paranoid,
    /// 16 MiB RAM, 2 iterations, 2 lanes — fast testing / constrained systems
    Fast,
}

impl Argon2Preset {
    pub fn params(self) -> (u32, u32, u32) {
        match self {
            Argon2Preset::Fast => (16 * 1024, 2, 2),
            Argon2Preset::Balanced => (64 * 1024, 3, 4),
            Argon2Preset::Paranoid => (256 * 1024, 4, 4),
        }
    }
}

#[derive(Debug, Clone)]
pub struct CompressOptions {
    pub format: CreateFormat,
    /// 1 (fastest) .. 9 (max compression)
    pub level: i32,
    pub threads: usize,
    pub password: Option<Zeroizing<String>>,
    pub keyfile_path: Option<PathBuf>,
    pub encrypt_headers: bool,
    pub argon2_preset: Argon2Preset,
    pub skip_os_junk: bool,
    pub solid: bool,
    pub split_size_bytes: Option<u64>,
}

impl Default for CompressOptions {
    fn default() -> Self {
        Self {
            format: CreateFormat::Zip,
            level: 5,
            threads: num_threads_default(),
            password: None,
            keyfile_path: None,
            encrypt_headers: true,
            argon2_preset: Argon2Preset::Balanced,
            skip_os_junk: true,
            solid: true,
            split_size_bytes: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractReport {
    pub output_dir: String,
    pub files_extracted: u64,
    pub dirs_created: u64,
    pub bytes_written: u64,
    pub skipped_files: u64,
    pub elapsed_ms: u64,
    pub smart_folder_created: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompressReport {
    pub output_path: String,
    pub files_archived: u64,
    pub input_bytes: u64,
    pub output_bytes: u64,
    pub ratio_percent: f32,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyReport {
    pub ok: bool,
    pub files_checked: u64,
    pub bytes_checked: u64,
    pub failures: Vec<String>,
    pub elapsed_ms: u64,
    #[serde(default)]
    pub chunks_verified: u64,
    #[serde(default)]
    pub chunks_total: u64,
}

pub fn num_threads_default() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
}
