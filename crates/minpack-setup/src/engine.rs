//! Pure-Rust / Native Win32 Installation & Uninstallation Engine.
//!
//! Safety guarantees:
//! - Preserves `REG_EXPAND_SZ` on `HKCU\Environment\Path` (never corrupts `%USERPROFILE%` etc.).
//! - Verifies embedded payload BLAKE3 checksum & non-empty file count before installing.
//! - Uses Windows Restart Manager (`RmStartSession` / `RmShutdown`) to cleanly close running MinPack processes.
//! - Uses atomic swap with full rollback and unique `.minpack-upd-*.old` backup names.
//! - Records `.minpack-manifest.json` so Uninstall deletes ONLY MinPack-owned files (never wipes user data).
//! - Uses 0-UAC NTFS stream-rename self-deletion (zero 23.6 MB `%TEMP%` leaks).

use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{Cursor, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

#[allow(dead_code)]
mod payload_meta {
    include!(concat!(env!("OUT_DIR"), "/payload_meta.rs"));
}
use payload_meta::{
    PAYLOAD_BLAKE3_HEX, PAYLOAD_COMPRESSED_BYTES, PAYLOAD_FILE_COUNT, PAYLOAD_UNCOMPRESSED_BYTES,
};

pub const EMBEDDED_PAYLOAD: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/payload.tar.zst"));
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const INSTALLED_MARKER: &str = ".minpack-installed";
pub const INSTALL_MANIFEST_FILE: &str = ".minpack-manifest.json";

const KNOWN_LEGACY_FILES: &[&str] = &[
    "MinPack.exe",
    "mpk.exe",
    "minpack_shell_win.dll",
    "AppxManifest.xml",
    "register-win11-shell.ps1",
    "README.md",
    "Uninstall-MinPack.exe",
    INSTALLED_MARKER,
    INSTALL_MANIFEST_FILE,
    "icons/32x32.png",
    "icons/128x128.png",
    "icons/128x128@2x.png",
    "icons/icon.ico",
];

const ARCHIVE_EXTENSIONS: &[&str] = &[
    ".mpk", ".zip", ".7z", ".rar", ".tar", ".gz", ".tgz", ".zst", ".tzst", ".xz", ".txz", ".bz2",
    ".tbz2", ".iso", ".udf",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupArgs {
    pub silent: bool,
    pub relaunch: bool,
    pub uninstall: bool,
    pub uninstall_worker: bool,
    pub remove_data: bool,
    pub no_start_menu: bool,
    pub no_desktop: bool,
    pub no_path: bool,
    pub no_context_menu: bool,
    pub no_assoc: bool,
    pub show_help: bool,
    pub show_version: bool,
    pub wait_pid: Option<u32>,
    pub target_dir: PathBuf,
    pub target_dir_explicit: bool,
    pub updated_from: Option<String>,
    pub preview: Option<String>,
    pub qa_capture: Option<PathBuf>,
    pub qa_light: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallOptions {
    pub target_dir: PathBuf,
    pub create_start_menu: bool,
    pub create_desktop: bool,
    pub add_to_path: bool,
    pub register_context_menu: bool,
    pub register_file_associations: bool,
    pub language: String,
}

impl InstallOptions {
    pub fn defaults_for(target_dir: PathBuf) -> Self {
        Self {
            target_dir,
            create_start_menu: true,
            create_desktop: true,
            add_to_path: true,
            register_context_menu: true,
            register_file_associations: true,
            language: if detect_system_is_vietnamese() {
                "vi".to_string()
            } else {
                "en".to_string()
            },
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallManifest {
    pub version: String,
    pub installed_files: Vec<String>,
    #[serde(default = "default_true")]
    pub create_start_menu: bool,
    #[serde(default = "default_true")]
    pub create_desktop: bool,
    #[serde(default = "default_true")]
    pub add_to_path: bool,
    #[serde(default = "default_true")]
    pub register_context_menu: bool,
    #[serde(default = "default_true")]
    pub register_file_associations: bool,
    #[serde(default = "default_lang")]
    pub language: String,
}

fn default_true() -> bool {
    true
}

fn default_lang() -> String {
    if detect_system_is_vietnamese() {
        "vi".to_string()
    } else {
        "en".to_string()
    }
}

pub fn load_install_manifest(target_dir: &Path) -> Option<InstallManifest> {
    let bytes = fs::read(target_dir.join(INSTALL_MANIFEST_FILE)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UninstallOptions {
    pub target_dir: PathBuf,
    pub remove_user_data: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExistingInstall {
    pub version: String,
    pub install_dir: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallAction {
    Fresh,
    Upgrade { from: String },
    Repair { current: String },
    Downgrade { current: String },
}

#[derive(Debug, Clone)]
pub enum ProgressEvent {
    StepStarted {
        step: usize,
        detail: String,
    },
    ExtractionProgress {
        fraction: f32,
        current_file: String,
        file_size_bytes: u64,
        speed_bps: f64,
    },
    StepFinished {
        step: usize,
    },
    Completed {
        is_uninstall: bool,
        target_dir: PathBuf,
        created_start_menu: bool,
        created_desktop: bool,
        added_to_path: bool,
        registered_context_menu: bool,
        needs_self_cleanup_worker: bool,
    },
    Failed(String),
}

pub fn default_install_dir() -> PathBuf {
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        PathBuf::from(local).join("Programs").join("MinPack")
    } else {
        PathBuf::from("MinPack")
    }
}

pub fn user_data_dir() -> Option<PathBuf> {
    std::env::var("APPDATA")
        .ok()
        .map(|a| PathBuf::from(a).join("MinPack"))
}

pub fn append_setup_log(line: &str) {
    let Some(local) = std::env::var("LOCALAPPDATA").ok() else {
        return;
    };
    let dir = PathBuf::from(local).join("MinPack");
    let _ = fs::create_dir_all(&dir);
    let log_path = dir.join("setup.log");
    let ts = chrono::Utc::now().to_rfc3339();
    if let Ok(mut f) = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path)
    {
        let _ = writeln!(f, "[{ts}] {line}");
    }
}

#[allow(clippy::absurd_extreme_comparisons)]
pub fn required_disk_bytes() -> u64 {
    if PAYLOAD_UNCOMPRESSED_BYTES > 0 {
        PAYLOAD_UNCOMPRESSED_BYTES.saturating_add(4 * 1024 * 1024)
    } else {
        52 * 1024 * 1024
    }
}

#[allow(clippy::absurd_extreme_comparisons)]
pub fn compressed_payload_bytes() -> u64 {
    if PAYLOAD_COMPRESSED_BYTES > 0 {
        PAYLOAD_COMPRESSED_BYTES
    } else {
        EMBEDDED_PAYLOAD.len() as u64
    }
}

pub fn parse_args_from<I, S>(iter: I) -> SetupArgs
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let mut args = SetupArgs {
        silent: false,
        relaunch: false,
        uninstall: false,
        uninstall_worker: false,
        remove_data: false,
        no_start_menu: false,
        no_desktop: false,
        no_path: false,
        no_context_menu: false,
        no_assoc: false,
        show_help: false,
        show_version: false,
        wait_pid: None,
        target_dir: default_install_dir(),
        target_dir_explicit: false,
        updated_from: None,
        preview: None,
        qa_capture: None,
        qa_light: false,
    };

    let mut it = iter.into_iter().map(Into::into);
    while let Some(arg) = it.next() {
        let lower = arg.to_ascii_lowercase();
        if let Some(val) = arg
            .strip_prefix("--target-dir=")
            .or_else(|| arg.strip_prefix("--dir="))
            .or_else(|| arg.strip_prefix("/D="))
            .or_else(|| arg.strip_prefix("/d="))
        {
            if !val.trim().is_empty() {
                args.target_dir = PathBuf::from(val.trim());
                args.target_dir_explicit = true;
            }
            continue;
        }
        match lower.as_str() {
            "--silent" | "/s" | "/silent" | "/quiet" | "/verysilent" | "-s" => args.silent = true,
            "--relaunch" => args.relaunch = true,
            "--uninstall" | "/uninstall" => args.uninstall = true,
            "--uninstall-worker" => {
                args.uninstall_worker = true;
                args.silent = true;
            }
            "--remove-data" => args.remove_data = true,
            "--no-start-menu" => args.no_start_menu = true,
            "--no-desktop" => args.no_desktop = true,
            "--no-path" => args.no_path = true,
            "--no-context-menu" => args.no_context_menu = true,
            "--no-assoc" => args.no_assoc = true,
            "--help" | "-h" | "/?" => args.show_help = true,
            "--version" | "-v" => args.show_version = true,
            "--wait-pid" => {
                if let Some(v) = it.next() {
                    args.wait_pid = v.parse::<u32>().ok();
                }
            }
            "--target-dir" | "--dir" => {
                if let Some(v) = it.next()
                    && !v.trim().is_empty()
                {
                    args.target_dir = PathBuf::from(v.trim());
                    args.target_dir_explicit = true;
                }
            }
            "--updated-from" => {
                args.updated_from = it.next();
            }
            #[cfg(debug_assertions)]
            "--preview" => {
                args.preview = it.next();
            }
            #[cfg(debug_assertions)]
            "--qa-capture" => {
                args.qa_capture = it.next().map(PathBuf::from);
            }
            #[cfg(debug_assertions)]
            "--qa-light" => {
                args.qa_light = true;
            }
            _ => {}
        }
    }
    args
}

pub fn parse_args() -> SetupArgs {
    parse_args_from(std::env::args().skip(1))
}

pub fn parse_marker_version(content: &str) -> Option<String> {
    for line in content.lines() {
        if let Some(rest) = line.trim().strip_prefix("version=") {
            let v = rest.trim();
            if !v.is_empty() {
                return Some(v.to_string());
            }
        }
    }
    None
}

pub fn classify_install_action(
    existing: Option<&ExistingInstall>,
    new_version: &str,
) -> InstallAction {
    let Some(ex) = existing else {
        return InstallAction::Fresh;
    };
    let old_sem = semver::Version::parse(ex.version.trim().trim_start_matches(['v', 'V'])).ok();
    let new_sem = semver::Version::parse(new_version.trim().trim_start_matches(['v', 'V'])).ok();
    match (old_sem, new_sem) {
        (Some(old_v), Some(new_v)) if new_v > old_v => InstallAction::Upgrade {
            from: ex.version.clone(),
        },
        (Some(old_v), Some(new_v)) if new_v < old_v => InstallAction::Downgrade {
            current: ex.version.clone(),
        },
        _ => InstallAction::Repair {
            current: ex.version.clone(),
        },
    }
}

/// Validates that `dir` is a safe application directory and NOT a system/profile root
/// (prevents destructive operations against `C:\`, `%USERPROFILE%`, `Desktop`, `Windows`, etc.).
pub fn validate_safe_target_dir(dir: &Path) -> Result<(), String> {
    let raw = dir.display().to_string();
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Installation path cannot be empty.".to_string());
    }

    let norm = normalize_path_key(dir);
    // Reject drive roots like `c:` or `d:`
    if norm.len() <= 3 && norm.ends_with(':') {
        return Err(format!(
            "Refusing to install/uninstall directly in drive root: {raw}"
        ));
    }
    let normal_count = dir
        .components()
        .filter(|c| matches!(c, Component::Normal(_)))
        .count();
    if normal_count == 0 {
        return Err(format!("Refusing unsafe root directory: {raw}"));
    }

    let mut forbidden: Vec<String> = vec![
        r"c:\windows".into(),
        r"c:\program files".into(),
        r"c:\program files (x86)".into(),
        r"c:\users".into(),
    ];
    for var in [
        "USERPROFILE",
        "LOCALAPPDATA",
        "APPDATA",
        "SYSTEMROOT",
        "PROGRAMFILES",
    ] {
        if let Ok(val) = std::env::var(var) {
            let p = PathBuf::from(&val);
            forbidden.push(normalize_path_key(&p));
            if var == "USERPROFILE" {
                for sub in ["Desktop", "Documents", "Downloads", "Pictures", "Videos"] {
                    forbidden.push(normalize_path_key(&p.join(sub)));
                }
            }
            if var == "LOCALAPPDATA" {
                forbidden.push(normalize_path_key(&p.join("Programs")));
            }
        }
    }

    if forbidden.iter().any(|f| f == &norm) {
        return Err(format!(
            "Refusing unsafe system/profile directory as target: {raw} (choose a dedicated subfolder like MinPack)"
        ));
    }
    Ok(())
}

fn normalize_path_key(p: &Path) -> String {
    let s = p.to_string_lossy();
    let stripped = s.strip_prefix(r"\\?\").unwrap_or(&s);
    stripped
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase()
}

pub fn detect_existing_install() -> Option<ExistingInstall> {
    #[cfg(windows)]
    {
        use winreg::RegKey;
        use winreg::enums::*;
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        if let Ok(key) =
            hkcu.open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\MinPack")
        {
            let loc: Result<String, _> = key.get_value("InstallLocation");
            let ver: Result<String, _> = key.get_value("DisplayVersion");
            if let Ok(dir_str) = loc {
                let dir = PathBuf::from(dir_str);
                if dir.join("MinPack.exe").exists() || dir.join(INSTALLED_MARKER).exists() {
                    let version = ver
                        .ok()
                        .filter(|s| !s.trim().is_empty())
                        .or_else(|| {
                            fs::read_to_string(dir.join(INSTALLED_MARKER))
                                .ok()
                                .and_then(|c| parse_marker_version(&c))
                        })
                        .unwrap_or_else(|| "0.1.0".to_string());
                    return Some(ExistingInstall {
                        version,
                        install_dir: dir,
                    });
                }
            }
        }
    }

    let def = default_install_dir();
    if let Ok(content) = fs::read_to_string(def.join(INSTALLED_MARKER))
        && let Some(version) = parse_marker_version(&content)
    {
        return Some(ExistingInstall {
            version,
            install_dir: def,
        });
    }
    None
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.1} GB", b / GB)
    } else if b >= MB {
        if b >= 100.0 * MB {
            format!("{:.0} MB", b / MB)
        } else {
            format!("{:.1} MB", b / MB)
        }
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

pub fn format_speed(bytes_per_sec: f64) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    const KB: f64 = 1024.0;
    if bytes_per_sec >= MB {
        format!("{:.0} MB/s", bytes_per_sec / MB)
    } else if bytes_per_sec >= KB {
        format!("{:.0} KB/s", bytes_per_sec / KB)
    } else {
        "0 KB/s".to_string()
    }
}

pub fn merge_user_path(current: &str, target: &str) -> String {
    let target_trimmed = target.trim().trim_end_matches('\\');
    let already = current.split(';').any(|seg| {
        seg.trim()
            .trim_end_matches('\\')
            .eq_ignore_ascii_case(target_trimmed)
    });
    if already {
        return current.to_string();
    }
    if current.trim().is_empty() {
        target.trim().to_string()
    } else {
        format!("{};{}", current.trim_end_matches(';'), target.trim())
    }
}

pub fn remove_from_user_path(current: &str, target: &str) -> String {
    let target_trimmed = target.trim().trim_end_matches('\\');
    let kept: Vec<&str> = current
        .split(';')
        .map(str::trim)
        .filter(|seg| {
            !seg.is_empty()
                && !seg
                    .trim_end_matches('\\')
                    .eq_ignore_ascii_case(target_trimmed)
        })
        .collect();
    kept.join(";")
}

struct StagingCleanupGuard {
    dir: PathBuf,
}

impl Drop for StagingCleanupGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

pub fn run_install_with_progress<F>(opts: &InstallOptions, mut emit: F) -> Result<(), String>
where
    F: FnMut(ProgressEvent),
{
    let target = &opts.target_dir;
    validate_safe_target_dir(target)?;

    // 1. Refuse to report success on an empty shell-only build
    if PAYLOAD_FILE_COUNT == 0 || EMBEDDED_PAYLOAD.is_empty() {
        return Err(
            "Embedded installer payload is empty (built without MINPACK_SETUP_PAYLOAD_DIR)."
                .to_string(),
        );
    }

    // 2. Cryptographic BLAKE3 integrity verification of embedded payload before extraction
    let actual_b3 = blake3::hash(EMBEDDED_PAYLOAD).to_hex().to_string();
    if !actual_b3.eq_ignore_ascii_case(PAYLOAD_BLAKE3_HEX) {
        return Err(format!(
            "Installer payload integrity check failed (expected {PAYLOAD_BLAKE3_HEX}, got {actual_b3})."
        ));
    }

    // 3. Enforce disk space availability before mutating disk
    let req_bytes = required_disk_bytes();
    if let Some(free) = available_disk_space(target)
        && free < req_bytes
    {
        return Err(format!(
            "Insufficient disk space at {} (requires {}, only {} available).",
            target.display(),
            format_bytes(req_bytes),
            format_bytes(free)
        ));
    }

    // Capture previous install dir if migrating so we clean stale PATH entries
    let prev_install_dir = detect_existing_install()
        .map(|e| e.install_dir)
        .filter(|old| !paths_equal_ci(old, target));

    // Keep `#[allow(clippy::unnecessary_min_or_max)]` because `PAYLOAD_UNCOMPRESSED_BYTES` is 0
    // in payload-less dev builds, but > 20 MB in release builds with `MINPACK_SETUP_PAYLOAD_DIR`.
    #[allow(clippy::unnecessary_min_or_max)]
    let total_expected = PAYLOAD_UNCOMPRESSED_BYTES.max(1);

    // Step 0: Extract Zstd package entry-by-entry with real byte-proportional progress
    emit(ProgressEvent::StepStarted {
        step: 0,
        detail: format!(
            "payload.tar.zst ({})",
            format_bytes(compressed_payload_bytes())
        ),
    });

    fs::create_dir_all(target).map_err(|e| format!("Failed to create install directory: {e}"))?;

    let staging = std::env::temp_dir().join(format!(
        "minpack_setup_stage_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    fs::create_dir_all(&staging).map_err(|e| format!("Failed to create staging directory: {e}"))?;
    let _staging_guard = StagingCleanupGuard {
        dir: staging.clone(),
    };

    let decoder = zstd::stream::Decoder::new(Cursor::new(EMBEDDED_PAYLOAD))
        .map_err(|e| format!("Failed to initialize Zstd decoder: {e}"))?;
    let mut archive = tar::Archive::new(decoder);

    let start_time = Instant::now();
    let mut extracted_total = 0u64;
    let mut extracted_files: Vec<String> = Vec::new();
    let mut last_emit = Instant::now()
        .checked_sub(Duration::from_millis(100))
        .unwrap_or_else(Instant::now);
    let mut buf = vec![0u8; 64 * 1024];

    let entries = archive
        .entries()
        .map_err(|e| format!("Failed to read installer archive entries: {e}"))?;

    for entry_res in entries {
        let mut entry = entry_res.map_err(|e| format!("Failed to read archive entry: {e}"))?;
        let rel_path = entry
            .path()
            .map_err(|e| format!("Failed to decode entry path: {e}"))?
            .into_owned();

        // Reject traversal, absolute paths, drive prefixes, and non-file/dir tar entries
        if rel_path.components().any(|c| {
            matches!(
                c,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        }) {
            return Err(format!(
                "Blocked unsafe path inside installer payload: {}",
                rel_path.display()
            ));
        }

        let etype = entry.header().entry_type();
        if etype.is_dir() {
            let dest = staging.join(&rel_path);
            fs::create_dir_all(&dest).map_err(|e| format!("Failed to create directory: {e}"))?;
            continue;
        }
        if !etype.is_file() {
            continue;
        }

        let clean_rel = rel_path
            .components()
            .filter_map(|c| match c {
                Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("/");
        if clean_rel.is_empty() {
            continue;
        }

        let dest = staging.join(&rel_path);
        let entry_size = entry.size();
        let display_name = rel_path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| clean_rel.clone());

        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create parent directory: {e}"))?;
        }

        let mut out =
            File::create(&dest).map_err(|e| format!("Failed to create {}: {e}", dest.display()))?;

        loop {
            let n = entry
                .read(&mut buf)
                .map_err(|e| format!("Failed to decompress {display_name}: {e}"))?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n])
                .map_err(|e| format!("Failed to write {display_name}: {e}"))?;
            extracted_total = extracted_total.saturating_add(n as u64);

            if last_emit.elapsed() >= Duration::from_millis(35) {
                let elapsed = start_time.elapsed().as_secs_f64().max(0.001);
                let speed_bps = extracted_total as f64 / elapsed;
                // Proportional 0.0 -> 0.72 range (fixes previous clamp-at-72% freeze)
                let frac =
                    ((extracted_total as f32 / total_expected as f32) * 0.72).clamp(0.0, 0.72);
                emit(ProgressEvent::ExtractionProgress {
                    fraction: frac,
                    current_file: display_name.clone(),
                    file_size_bytes: entry_size,
                    speed_bps,
                });
                last_emit = Instant::now();
            }
        }
        out.flush()
            .map_err(|e| format!("Failed to flush {display_name}: {e}"))?;
        extracted_files.push(clean_rel);
    }

    if extracted_files.len() != PAYLOAD_FILE_COUNT || !staging.join("MinPack.exe").exists() {
        return Err(format!(
            "Installer payload verification failed (extracted {} of {} files, MinPack.exe missing={}).",
            extracted_files.len(),
            PAYLOAD_FILE_COUNT,
            !staging.join("MinPack.exe").exists()
        ));
    }

    let elapsed = start_time.elapsed().as_secs_f64().max(0.001);
    emit(ProgressEvent::ExtractionProgress {
        fraction: 0.74,
        current_file: "MinPack.exe".to_string(),
        file_size_bytes: extracted_total,
        speed_bps: extracted_total as f64 / elapsed,
    });
    emit(ProgressEvent::StepFinished { step: 0 });

    // Step 1: Close running MinPack instances (Restart Manager) & atomic rollback-safe swap
    emit(ProgressEvent::StepStarted {
        step: 1,
        detail: "MinPack.exe".to_string(),
    });
    #[cfg(windows)]
    {
        shutdown_running_minpack_processes(target);
    }

    swap_directory_with_rollback(&staging, target, &mut |fname| {
        emit(ProgressEvent::ExtractionProgress {
            fraction: 0.82,
            current_file: fname.to_string(),
            file_size_bytes: 0,
            speed_bps: extracted_total as f64 / elapsed,
        });
    })?;

    if let Ok(self_exe) = std::env::current_exe() {
        let uninst = target.join("Uninstall-MinPack.exe");
        if !paths_equal_ci(&self_exe, &uninst) {
            copy_with_unique_backup(&self_exe, &uninst, 0)
                .map_err(|e| format!("Failed to install uninstaller binary: {e}"))?;
        }
    }
    extracted_files.push("Uninstall-MinPack.exe".to_string());
    extracted_files.push(INSTALLED_MARKER.to_string());
    extracted_files.push(INSTALL_MANIFEST_FILE.to_string());
    extracted_files.sort();
    extracted_files.dedup();

    fs::write(
        target.join(INSTALLED_MARKER),
        format!("version={APP_VERSION}\n"),
    )
    .map_err(|e| format!("Failed to write install marker: {e}"))?;

    let manifest = InstallManifest {
        version: APP_VERSION.to_string(),
        installed_files: extracted_files,
        create_start_menu: opts.create_start_menu,
        create_desktop: opts.create_desktop,
        add_to_path: opts.add_to_path,
        register_context_menu: opts.register_context_menu,
        register_file_associations: opts.register_file_associations,
        language: opts.language.clone(),
    };
    let manifest_bytes = serde_json::to_vec_pretty(&manifest)
        .map_err(|e| format!("Failed to serialize install manifest: {e}"))?;
    fs::write(target.join(INSTALL_MANIFEST_FILE), manifest_bytes)
        .map_err(|e| format!("Failed to write install manifest: {e}"))?;

    // Sync chosen language to `%APPDATA%\MinPack\settings.json` on fresh install
    let settings_path = minpack_updater::AppSettings::default_path();
    if !settings_path.exists() {
        let s = minpack_updater::AppSettings {
            language: opts.language.clone(),
            ..Default::default()
        };
        let _ = s.save_to(&settings_path);
    }

    emit(ProgressEvent::StepFinished { step: 1 });

    // Step 2: Shortcuts, Add/Remove Programs, & User PATH (preserving REG_EXPAND_SZ)
    emit(ProgressEvent::StepStarted {
        step: 2,
        detail: "Start Menu / PATH".to_string(),
    });
    emit(ProgressEvent::ExtractionProgress {
        fraction: 0.90,
        current_file: "Shortcuts & PATH".to_string(),
        file_size_bytes: 0,
        speed_bps: 0.0,
    });
    #[cfg(windows)]
    let (actual_start_menu, actual_desktop, actual_path) = {
        let reg_res =
            register_programs_and_shortcuts(opts, extracted_total, prev_install_dir.as_deref())?;
        (reg_res.start_menu, reg_res.desktop, reg_res.path)
    };
    #[cfg(not(windows))]
    let (actual_start_menu, actual_desktop, actual_path) = {
        let _ = prev_install_dir;
        (false, false, false)
    };
    emit(ProgressEvent::StepFinished { step: 2 });

    // Step 3: Windows Explorer Context Menu & File Associations
    emit(ProgressEvent::StepStarted {
        step: 3,
        detail: "Windows Explorer".to_string(),
    });
    emit(ProgressEvent::ExtractionProgress {
        fraction: 0.97,
        current_file: "Explorer & Associations".to_string(),
        file_size_bytes: 0,
        speed_bps: 0.0,
    });
    #[cfg(windows)]
    {
        if opts.register_context_menu {
            register_context_menu(target);
        } else {
            unregister_context_menu();
        }
        if opts.register_file_associations {
            register_file_associations(target);
        } else {
            unregister_file_associations();
        }
        notify_shell_assoc_changed();
    }
    emit(ProgressEvent::StepFinished { step: 3 });

    emit(ProgressEvent::ExtractionProgress {
        fraction: 1.0,
        current_file: String::new(),
        file_size_bytes: 0,
        speed_bps: 0.0,
    });

    emit(ProgressEvent::Completed {
        is_uninstall: false,
        target_dir: target.clone(),
        created_start_menu: actual_start_menu,
        created_desktop: actual_desktop,
        added_to_path: actual_path,
        registered_context_menu: opts.register_context_menu,
        needs_self_cleanup_worker: false,
    });

    Ok(())
}

pub fn run_uninstall_with_progress<F>(opts: &UninstallOptions, mut emit: F) -> Result<(), String>
where
    F: FnMut(ProgressEvent),
{
    let target = &opts.target_dir;
    validate_safe_target_dir(target)?;

    // Step 0: Shut down running MinPack processes, remove Registry, Associations & PATH
    emit(ProgressEvent::StepStarted {
        step: 0,
        detail: "Registry & PATH".to_string(),
    });
    emit(ProgressEvent::ExtractionProgress {
        fraction: 0.25,
        current_file: "Registry & PATH".to_string(),
        file_size_bytes: 0,
        speed_bps: 0.0,
    });

    #[cfg(windows)]
    {
        shutdown_running_minpack_processes(target);
        unregister_windows_integration(target);
        notify_shell_assoc_changed();
    }
    emit(ProgressEvent::StepFinished { step: 0 });

    // Step 1: Shortcuts & optional %APPDATA%\MinPack
    emit(ProgressEvent::StepStarted {
        step: 1,
        detail: "Shortcuts".to_string(),
    });
    emit(ProgressEvent::ExtractionProgress {
        fraction: 0.55,
        current_file: "Start Menu & Desktop".to_string(),
        file_size_bytes: 0,
        speed_bps: 0.0,
    });

    #[cfg(windows)]
    {
        remove_shortcuts();
    }
    if opts.remove_user_data
        && let Some(data_dir) = user_data_dir()
        && data_dir.exists()
    {
        let _ = fs::remove_dir_all(&data_dir);
    }
    emit(ProgressEvent::StepFinished { step: 1 });

    // Step 2: Manifest-guided removal of ONLY MinPack-owned files (never wipes unrelated user files!)
    emit(ProgressEvent::StepStarted {
        step: 2,
        detail: target.display().to_string(),
    });
    emit(ProgressEvent::ExtractionProgress {
        fraction: 0.85,
        current_file: "MinPack.exe".to_string(),
        file_size_bytes: 0,
        speed_bps: 0.0,
    });

    let self_exe = std::env::current_exe().ok();
    let mut needs_self_cleanup_worker = false;
    let mut locked_remaining: Vec<String> = Vec::new();

    if target.exists() {
        let tracked_files: Vec<String> = load_install_manifest(target)
            .map(|m| m.installed_files)
            .unwrap_or_else(|| {
                KNOWN_LEGACY_FILES
                    .iter()
                    .map(|s| (*s).to_string())
                    .collect()
            });

        let mut dirs_to_prune: Vec<PathBuf> = Vec::new();
        for rel in &tracked_files {
            if rel.contains("..") {
                continue;
            }
            let p = target.join(rel);
            if !p.exists() {
                continue;
            }
            if let Some(ref me) = self_exe
                && paths_equal_ci(&p, me)
            {
                needs_self_cleanup_worker = true;
                continue;
            }
            if let Some(parent) = p.parent()
                && !paths_equal_ci(parent, target)
            {
                dirs_to_prune.push(parent.to_path_buf());
            }
            if let Err(e) = fs::remove_file(&p) {
                // Explorer may hold minpack_shell_win.dll; rename aside for cleanup or report other locks
                let is_shell_dll = p
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.eq_ignore_ascii_case("minpack_shell_win.dll"));
                if is_shell_dll {
                    let temp_trash = std::env::temp_dir()
                        .join(format!("minpack_shell_old_{}.dll", std::process::id()));
                    if fs::rename(&p, &temp_trash).is_err() {
                        locked_remaining.push(format!("{} ({e})", p.display()));
                    } else {
                        #[cfg(windows)]
                        schedule_hkcu_runonce_delete(&temp_trash);
                    }
                } else {
                    locked_remaining.push(format!("{} ({e})", p.display()));
                }
            }
        }

        // Also clean any leftover MinPack `.minpack-upd-*.old` backup files
        if let Ok(entries) = fs::read_dir(target) {
            for entry in entries.flatten() {
                let p = entry.path();
                if let Some(name) = p.file_name().and_then(|n| n.to_str())
                    && name.contains(minpack_updater::UPDATE_BACKUP_MARKER)
                    && name.ends_with(".old")
                {
                    let _ = fs::remove_file(&p);
                }
            }
        }

        // Remove ONLY empty subdirectories (deepest first), preserving any user files!
        dirs_to_prune.sort_by_key(|b| std::cmp::Reverse(b.components().count()));
        dirs_to_prune.dedup();
        for d in dirs_to_prune {
            let _ = fs::remove_dir(&d);
        }
        if !needs_self_cleanup_worker {
            let _ = fs::remove_dir(target);
        }
    }

    if !locked_remaining.is_empty() {
        return Err(format!(
            "Some application files could not be removed because they are still in use:\n{}",
            locked_remaining.join("\n")
        ));
    }

    emit(ProgressEvent::StepFinished { step: 2 });
    emit(ProgressEvent::ExtractionProgress {
        fraction: 1.0,
        current_file: String::new(),
        file_size_bytes: 0,
        speed_bps: 0.0,
    });
    emit(ProgressEvent::Completed {
        is_uninstall: true,
        target_dir: target.clone(),
        created_start_menu: false,
        created_desktop: false,
        added_to_path: false,
        registered_context_menu: false,
        needs_self_cleanup_worker,
    });

    Ok(())
}

/// Safe 0-UAC self-cleanup worker: waits for parent `Uninstall-MinPack.exe` to exit,
/// deletes ONLY `Uninstall-MinPack.exe` and `target_dir` if empty (NEVER `remove_dir_all`!),
/// and self-deletes the temp worker binary via 0-UAC NTFS stream rename (zero 23.6 MB leaks!).
pub fn run_uninstall_worker(args: &SetupArgs) {
    if let Some(pid) = args.wait_pid {
        wait_for_pid_exit(pid, 15_000);
    }
    if validate_safe_target_dir(&args.target_dir).is_ok() && args.target_dir.exists() {
        let uninst = args.target_dir.join("Uninstall-MinPack.exe");
        for _ in 0..15 {
            if !uninst.exists() || fs::remove_file(&uninst).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(150));
        }
        let _ = fs::remove_file(args.target_dir.join(INSTALLED_MARKER));
        let _ = fs::remove_file(args.target_dir.join(INSTALL_MANIFEST_FILE));
        // Only remove target_dir if empty — never wipe unrelated user files!
        let _ = fs::remove_dir(&args.target_dir);
    }

    #[cfg(windows)]
    {
        if !self_delete_running_exe_0uac()
            && let Ok(self_exe) = std::env::current_exe()
        {
            schedule_hkcu_runonce_delete(&self_exe);
        }
    }
}

pub fn spawn_self_cleanup_worker(target_dir: &Path) {
    let Ok(self_exe) = std::env::current_exe() else {
        return;
    };
    let pid = std::process::id();
    let temp_worker = std::env::temp_dir().join(format!("minpack_uninst_{pid}.exe"));
    if fs::copy(&self_exe, &temp_worker).is_ok() {
        let _ = Command::new(&temp_worker)
            .arg("--uninstall-worker")
            .arg("--wait-pid")
            .arg(pid.to_string())
            .arg("--target-dir")
            .arg(target_dir)
            .spawn();
    }
}

pub fn paths_equal_ci(a: &Path, b: &Path) -> bool {
    let ca = fs::canonicalize(a).unwrap_or_else(|_| a.to_path_buf());
    let cb = fs::canonicalize(b).unwrap_or_else(|_| b.to_path_buf());
    normalize_path_key(&ca) == normalize_path_key(&cb)
}

fn copy_with_unique_backup(src: &Path, dst: &Path, seq: u32) -> Result<Option<PathBuf>, String> {
    if dst.exists() {
        let name = dst
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "file".into());
        let pid = std::process::id();
        let mut moved_bak: Option<PathBuf> = None;

        for attempt in 0..12u32 {
            let candidate = dst.with_file_name(format!(
                "{name}{}{pid}-{seq}-{attempt}.old",
                minpack_updater::UPDATE_BACKUP_MARKER
            ));
            if fs::rename(dst, &candidate).is_ok() {
                moved_bak = Some(candidate);
                break;
            }
            std::thread::sleep(Duration::from_millis(120));
        }
        let Some(bak) = moved_bak else {
            return Err(format!(
                "File is locked by another process: {}",
                dst.display()
            ));
        };

        if let Err(e) = fs::copy(src, dst) {
            // Immediately restore the original binary so copy failure never leaves file missing!
            let _ = fs::remove_file(dst);
            let _ = fs::rename(&bak, dst);
            return Err(format!("Failed to copy {}: {e}", dst.display()));
        }
        Ok(Some(bak))
    } else {
        fs::copy(src, dst).map_err(|e| format!("Failed to copy {}: {e}", dst.display()))?;
        Ok(None)
    }
}

fn swap_directory_with_rollback<F>(src: &Path, dst: &Path, on_file: &mut F) -> Result<(), String>
where
    F: FnMut(&str),
{
    let mut backups: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut created_files: Vec<PathBuf> = Vec::new();
    let mut created_dirs: Vec<PathBuf> = Vec::new();
    let mut seq = 0u32;

    let res = swap_recursive(
        src,
        dst,
        on_file,
        &mut backups,
        &mut created_files,
        &mut created_dirs,
        &mut seq,
    );

    if let Err(err) = res {
        for f in created_files.into_iter().rev() {
            let _ = fs::remove_file(f);
        }
        for d in created_dirs.into_iter().rev() {
            let _ = fs::remove_dir(d);
        }
        for (orig, bak) in backups.into_iter().rev() {
            let _ = fs::remove_file(&orig);
            let _ = fs::rename(&bak, &orig);
        }
        return Err(err);
    }

    // Best-effort removal of backup files (locked Explorer DLL stays until next app launch)
    for (_, bak) in backups {
        let _ = fs::remove_file(&bak);
    }
    Ok(())
}

fn swap_recursive<F>(
    src: &Path,
    dst: &Path,
    on_file: &mut F,
    backups: &mut Vec<(PathBuf, PathBuf)>,
    created_files: &mut Vec<PathBuf>,
    created_dirs: &mut Vec<PathBuf>,
    seq: &mut u32,
) -> Result<(), String>
where
    F: FnMut(&str),
{
    for entry in fs::read_dir(src).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let s = entry.path();
        let name = entry.file_name();
        let d = dst.join(&name);

        if s.is_dir() {
            if !d.exists() {
                fs::create_dir_all(&d).map_err(|e| e.to_string())?;
                created_dirs.push(d.clone());
            }
            swap_recursive(&s, &d, on_file, backups, created_files, created_dirs, seq)?;
            continue;
        }

        on_file(&name.to_string_lossy());
        *seq = seq.wrapping_add(1);
        match copy_with_unique_backup(&s, &d, *seq)? {
            Some(bak) => backups.push((d, bak)),
            None => created_files.push(d),
        }
    }
    Ok(())
}

pub fn launch_minpack(target_dir: &Path, updated_from: Option<&str>) {
    let exe = target_dir.join("MinPack.exe");
    if exe.exists() {
        let mut cmd = Command::new(&exe);
        if let Some(prev) = updated_from {
            cmd.arg("--updated-from").arg(prev);
        }
        let _ = cmd.spawn();
    }
}

#[cfg(windows)]
pub fn open_folder_native(path: &Path) {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::PCWSTR;

    let verb = to_wide("explore");
    let target = to_wide(&path.display().to_string());
    unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(target.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

#[cfg(not(windows))]
pub fn open_folder_native(_path: &Path) {}

#[cfg(windows)]
pub fn available_disk_space(path: &Path) -> Option<u64> {
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    use windows::core::PCWSTR;

    let mut probe = path.to_path_buf();
    while !probe.exists() {
        if !probe.pop() {
            break;
        }
    }
    let query_str = if probe.as_os_str().is_empty() {
        path.components()
            .next()
            .map(|c| format!("{}\\", c.as_os_str().to_string_lossy()))
            .unwrap_or_else(|| "C:\\".to_string())
    } else {
        probe.display().to_string()
    };
    let wide = to_wide(&query_str);
    let mut free_avail = 0u64;
    let mut total = 0u64;
    let mut total_free = 0u64;
    unsafe {
        if GetDiskFreeSpaceExW(
            PCWSTR(wide.as_ptr()),
            Some(&mut free_avail),
            Some(&mut total),
            Some(&mut total_free),
        )
        .is_ok()
        {
            return Some(free_avail);
        }
    }
    None
}

#[cfg(not(windows))]
pub fn available_disk_space(_path: &Path) -> Option<u64> {
    None
}

#[cfg(windows)]
pub fn detect_system_is_vietnamese() -> bool {
    use windows::Win32::Globalization::GetUserDefaultUILanguage;
    unsafe {
        let lang_id = GetUserDefaultUILanguage();
        (lang_id & 0x03FF) == 0x2A
    }
}

#[cfg(not(windows))]
pub fn detect_system_is_vietnamese() -> bool {
    true
}

#[cfg(windows)]
pub fn detect_system_prefers_light_theme() -> bool {
    use winreg::RegKey;
    use winreg::enums::*;
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if let Ok(key) =
        hkcu.open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
        && let Ok(val) = key.get_value::<u32, _>("AppsUseLightTheme")
    {
        return val == 1;
    }
    false
}

#[cfg(not(windows))]
pub fn detect_system_prefers_light_theme() -> bool {
    false
}

#[cfg(windows)]
pub fn windows_build_number() -> u32 {
    use winreg::RegKey;
    use winreg::enums::*;
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    if let Ok(key) = hklm.open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion") {
        let build_str: String = key.get_value("CurrentBuildNumber").unwrap_or_default();
        if let Ok(build) = build_str.trim().parse::<u32>() {
            return build;
        }
    }
    0
}

#[cfg(not(windows))]
pub fn windows_build_number() -> u32 {
    0
}

#[cfg(windows)]
struct RegistrationOutcome {
    start_menu: bool,
    desktop: bool,
    path: bool,
}

/// Preserves `REG_EXPAND_SZ` when writing `HKCU\Environment\Path` so `%USERPROFILE%` and other
/// environment variables in the user's PATH continue expanding properly.
#[cfg(windows)]
fn write_user_path_preserving_type(env_key: &winreg::RegKey, updated: &str) -> std::io::Result<()> {
    use winreg::RegValue;
    use winreg::enums::RegType;

    let vtype = env_key
        .get_raw_value("Path")
        .map(|rv| rv.vtype)
        .unwrap_or(RegType::REG_EXPAND_SZ);

    if updated.is_empty() {
        let _ = env_key.delete_value("Path");
        return Ok(());
    }

    let wide: Vec<u16> = updated.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes: Vec<u8> = wide.iter().flat_map(|w| w.to_le_bytes()).collect();
    env_key.set_raw_value(
        "Path",
        &RegValue {
            bytes: bytes.into(),
            vtype,
        },
    )
}

#[cfg(windows)]
fn register_programs_and_shortcuts(
    opts: &InstallOptions,
    extracted_bytes: u64,
    prev_install_dir: Option<&Path>,
) -> Result<RegistrationOutcome, String> {
    use winreg::RegKey;
    use winreg::enums::*;

    let target = &opts.target_dir;
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (key, _) = hkcu
        .create_subkey(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\MinPack")
        .map_err(|e| format!("Failed to open Uninstall registry key: {e}"))?;

    let exe = target.join("MinPack.exe");
    let uninst = target.join("Uninstall-MinPack.exe");
    let icon_loc = format!("{},0", exe.display());
    let est_kb = (extracted_bytes / 1024).max(1).min(u32::MAX as u64) as u32;
    let install_date = chrono::Local::now().format("%Y%m%d").to_string();

    let _ = key.set_value("DisplayName", &"MinPack");
    let _ = key.set_value("DisplayVersion", &APP_VERSION);
    let _ = key.set_value("Publisher", &"MinPack Contributors");
    let _ = key.set_value("InstallLocation", &target.display().to_string());
    let _ = key.set_value("DisplayIcon", &icon_loc);
    let _ = key.set_value("EstimatedSize", &est_kb);
    let _ = key.set_value("InstallDate", &install_date);
    let _ = key.set_value("URLInfoAbout", &"https://github.com/pqminh-4/MinPack");
    let _ = key.set_value(
        "UninstallString",
        &format!(
            "\"{}\" --uninstall --target-dir \"{}\"",
            uninst.display(),
            target.display()
        ),
    );
    let _ = key.set_value(
        "QuietUninstallString",
        &format!(
            "\"{}\" --uninstall --silent --target-dir \"{}\"",
            uninst.display(),
            target.display()
        ),
    );
    let _ = key.set_value(
        "ModifyPath",
        &format!(
            "\"{}\" --target-dir \"{}\"",
            uninst.display(),
            target.display()
        ),
    );
    let _ = key.set_value("NoModify", &0u32);
    let _ = key.set_value("NoRepair", &0u32);

    // User PATH management preserving REG_EXPAND_SZ + cleaning old migrated directory
    let mut path_ok = false;
    if let Ok((env_key, _)) = hkcu.create_subkey("Environment") {
        let cur_path: String = env_key.get_value("Path").unwrap_or_default();
        let mut working = cur_path.clone();
        if let Some(old_dir) = prev_install_dir {
            working = remove_from_user_path(&working, &old_dir.display().to_string());
        }
        let target_str = target.display().to_string();
        let updated = if opts.add_to_path {
            merge_user_path(&working, &target_str)
        } else {
            remove_from_user_path(&working, &target_str)
        };
        if updated != cur_path {
            write_user_path_preserving_type(&env_key, &updated)
                .map_err(|e| format!("Failed to update User PATH: {e}"))?;
            broadcast_env_change();
        }
        path_ok = opts.add_to_path;
    }

    // Start Menu shortcut (native FOLDERID_Programs + balanced COM IShellLinkW)
    let mut start_menu_ok = false;
    if let Some(programs_dir) = start_menu_programs_dir() {
        let lnk = programs_dir.join("MinPack.lnk");
        if opts.create_start_menu {
            if create_shortcut_com(&lnk, &exe, target).is_ok() {
                start_menu_ok = true;
            }
        } else {
            let _ = fs::remove_file(&lnk);
        }
    }

    // Desktop shortcut (native FOLDERID_Desktop + balanced COM IShellLinkW)
    let mut desktop_ok = false;
    if let Some(desktop) = desktop_dir() {
        let lnk = desktop.join("MinPack.lnk");
        if opts.create_desktop {
            if create_shortcut_com(&lnk, &exe, target).is_ok() {
                desktop_ok = true;
            }
        } else {
            let _ = fs::remove_file(&lnk);
        }
    }

    Ok(RegistrationOutcome {
        start_menu: start_menu_ok,
        desktop: desktop_ok,
        path: path_ok,
    })
}

/// Registers a clean cascading HKCU Explorer submenu (standard Windows-compatible Deflate `.zip`
/// default, separate Zip-Zstd / 7z / `.mpk` Vault actions, never polluting `*` with Extract on `.txt`).
#[cfg(windows)]
fn register_context_menu(target: &Path) {
    use winreg::RegKey;
    use winreg::enums::*;

    // Clean any legacy flat v0.2.1 keys first
    unregister_context_menu();

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let exe_str = target.join("MinPack.exe").display().to_string();
    let mpk_str = target.join("mpk.exe").display().to_string();
    let icon_val = format!("{exe_str},0");

    // 1. Cascading compress submenu on both files (`*`) and folders (`Directory`)
    for root in [
        r"Software\Classes\*\shell\MinPackMenu",
        r"Software\Classes\Directory\shell\MinPackMenu",
    ] {
        if let Ok((rk, _)) = hkcu.create_subkey(root) {
            let _ = rk.set_value("MUIVerb", &"MinPack");
            let _ = rk.set_value("Icon", &icon_val);
            let _ = rk.set_value("SubCommands", &"");

            let sub_verbs: &[(&str, &str, String)] = &[
                (
                    r"shell\01_Open",
                    "Open in MinPack",
                    format!("\"{exe_str}\" \"%1\""),
                ),
                (
                    r"shell\02_ZipDeflate",
                    "Compress to .zip (Standard)",
                    format!("\"{mpk_str}\" a \"%1.zip\" \"%1\" --format zip"),
                ),
                (
                    r"shell\03_ZipZstd",
                    "Compress to .zip (Zstd Fast)",
                    format!("\"{mpk_str}\" a \"%1.zip\" \"%1\" --format zip-zstd"),
                ),
                (
                    r"shell\04_7z",
                    "Compress to .7z (Solid LZMA2)",
                    format!("\"{mpk_str}\" a \"%1.7z\" \"%1\" --format 7z"),
                ),
                (
                    r"shell\05_TarZst",
                    "Compress to .tar.zst (Multi-Core)",
                    format!("\"{mpk_str}\" a \"%1.tar.zst\" \"%1\" --format tar.zst"),
                ),
                (
                    r"shell\06_Vault",
                    "Encrypt with MinPack Vault (.mpk)...",
                    format!("\"{exe_str}\" --create-vault \"%1\""),
                ),
            ];
            for (sub, label, cmd) in sub_verbs {
                if let Ok((vk, _)) = rk.create_subkey(sub) {
                    let _ = vk.set_value("MUIVerb", label);
                    let _ = vk.set_value("Icon", &icon_val);
                    if let Ok((ck, _)) = vk.create_subkey("command") {
                        let _ = ck.set_value("", cmd);
                    }
                }
            }
        }
    }

    // 2. Archive-specific Extract / Test / Fix UTF-8 verbs on `MinPack.Archive` and `SystemFileAssociations\<ext>`
    let archive_verbs: &[(&str, &str, String)] = &[
        (
            "01_Open",
            "Open with MinPack",
            format!("\"{exe_str}\" \"%1\""),
        ),
        (
            "02_SmartExtract",
            "Smart Extract Here",
            format!("\"{exe_str}\" --action smart-extract \"%1\""),
        ),
        (
            "03_ExtractSubfolder",
            "Extract to Subfolder\\",
            format!("\"{exe_str}\" --action extract-subfolder \"%1\""),
        ),
        (
            "04_Test",
            "Test Archive Integrity",
            format!("\"{exe_str}\" --action verify \"%1\""),
        ),
    ];

    if let Ok((ak, _)) = hkcu.create_subkey(r"Software\Classes\MinPack.Archive\shell") {
        for (sub, label, cmd) in archive_verbs {
            if let Ok((vk, _)) = ak.create_subkey(sub) {
                let _ = vk.set_value("", label);
                let _ = vk.set_value("Icon", &icon_val);
                if let Ok((ck, _)) = vk.create_subkey("command") {
                    let _ = ck.set_value("", cmd);
                }
            }
        }
    }

    for &ext in ARCHIVE_EXTENSIONS {
        let root_key = format!(r"Software\Classes\SystemFileAssociations\{ext}\shell\MinPackMenu");
        let _ = hkcu.delete_subkey_all(&root_key);
        if let Ok((rk, _)) = hkcu.create_subkey(&root_key) {
            let _ = rk.set_value("MUIVerb", &"MinPack");
            let _ = rk.set_value("Icon", &icon_val);
            let _ = rk.set_value("SubCommands", &"");
            for (sub, label, cmd) in archive_verbs {
                if let Ok((vk, _)) = rk.create_subkey(format!(r"shell\{sub}")) {
                    let _ = vk.set_value("MUIVerb", label);
                    let _ = vk.set_value("Icon", &icon_val);
                    if let Ok((ck, _)) = vk.create_subkey("command") {
                        let _ = ck.set_value("", cmd);
                    }
                }
            }
            if ext == ".zip"
                && let Ok((vk, _)) = rk.create_subkey(r"shell\05_FixUtf8")
            {
                let _ = vk.set_value("MUIVerb", &"Fix Legacy / Vietnamese UTF-8 (.zip)");
                let _ = vk.set_value("Icon", &icon_val);
                if let Ok((ck, _)) = vk.create_subkey("command") {
                    let _ = ck.set_value("", &format!("\"{exe_str}\" --action fix-utf8 \"%1\""));
                }
            }
        }
    }

    // 3. On Windows 11 with Developer Mode enabled, also register the modern IExplorerCommand Sparse Package
    maybe_register_win11_sparse_package(target);
}

#[cfg(windows)]
fn is_developer_mode_enabled() -> bool {
    use winreg::RegKey;
    use winreg::enums::*;
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    hklm.open_subkey(r"SOFTWARE\Microsoft\Windows\CurrentVersion\AppModelUnlock")
        .ok()
        .and_then(|k| {
            k.get_value::<u32, _>("AllowDevelopmentWithoutDevLicense")
                .ok()
        })
        .map(|v| v == 1)
        .unwrap_or(false)
}

#[cfg(windows)]
fn maybe_register_win11_sparse_package(target: &Path) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    if windows_build_number() < 22000 || !is_developer_mode_enabled() {
        return;
    }
    let manifest = target.join("AppxManifest.xml");
    let dll = target.join("minpack_shell_win.dll");
    if !manifest.is_file() || !dll.is_file() {
        return;
    }

    // Pass paths strictly via environment variables to avoid shell interpolation/quoting bugs
    let script = "Get-AppxPackage -Name 'MinPack.ShellExtension' -ErrorAction SilentlyContinue | Remove-AppxPackage -ErrorAction SilentlyContinue; Add-AppxPackage -Register $env:MINPACK_APPX_MANIFEST -ExternalLocation $env:MINPACK_APPX_DIR";
    let res = std::process::Command::new("powershell.exe")
        .creation_flags(CREATE_NO_WINDOW)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-Command",
            script,
        ])
        .env("MINPACK_APPX_MANIFEST", &manifest)
        .env("MINPACK_APPX_DIR", target)
        .output();
    match res {
        Ok(o) if o.status.success() => {
            append_setup_log("Registered Windows 11 Sparse Package (MinPack.ShellExtension).");
        }
        Ok(o) => {
            append_setup_log(&format!(
                "Win11 Sparse Package skipped (fallback HKCU active): {}",
                String::from_utf8_lossy(&o.stderr).trim()
            ));
        }
        Err(e) => {
            append_setup_log(&format!(
                "Win11 Sparse Package registration unavailable (fallback HKCU active): {e}"
            ));
        }
    }
}

#[cfg(windows)]
fn maybe_unregister_win11_sparse_package() {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    if windows_build_number() < 22000 {
        return;
    }
    let script = "Get-AppxPackage -Name 'MinPack.ShellExtension' -ErrorAction SilentlyContinue | Remove-AppxPackage -ErrorAction SilentlyContinue";
    let _ = std::process::Command::new("powershell.exe")
        .creation_flags(CREATE_NO_WINDOW)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-Command",
            script,
        ])
        .output();
}

#[cfg(windows)]
fn unregister_context_menu() {
    use winreg::RegKey;
    use winreg::enums::*;
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    for key in [
        r"Software\Classes\*\shell\MinPackOpen",
        r"Software\Classes\*\shell\MinPackSmartExtract",
        r"Software\Classes\*\shell\MinPackMenu",
        r"Software\Classes\*\shell\MinPack",
        r"Software\Classes\Directory\shell\MinPackCompressZip",
        r"Software\Classes\Directory\shell\MinPackCompressZst",
        r"Software\Classes\Directory\shell\MinPackMenu",
        r"Software\Classes\Directory\shell\MinPack",
    ] {
        let _ = hkcu.delete_subkey_all(key);
    }
    for &ext in ARCHIVE_EXTENSIONS {
        let _ = hkcu.delete_subkey_all(format!(
            r"Software\Classes\SystemFileAssociations\{ext}\shell\MinPackMenu"
        ));
        let _ = hkcu.delete_subkey_all(format!(
            r"Software\Classes\SystemFileAssociations\{ext}\shell\MinPack"
        ));
    }
    maybe_unregister_win11_sparse_package();
}

/// Registers Per-User File Type Associations:
/// - Sets `.mpk` (MinPack's own vault format) default ProgID to `MinPack.Archive`
/// - Registers non-hijacking `OpenWithProgids` and `Applications\MinPack.exe\SupportedTypes`
///   for `.zip`, `.7z`, `.rar`, `.tar`, `.gz`, `.zst`, `.xz`, `.bz2`, `.iso`, etc.
#[cfg(windows)]
fn register_file_associations(target: &Path) {
    use winreg::RegKey;
    use winreg::enums::*;

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let exe_str = target.join("MinPack.exe").display().to_string();
    let icon_val = format!("{exe_str},0");

    if let Ok((prog, _)) = hkcu.create_subkey(r"Software\Classes\MinPack.Archive") {
        let _ = prog.set_value("", &"MinPack Archive / Vault");
        if let Ok((di, _)) = prog.create_subkey("DefaultIcon") {
            let _ = di.set_value("", &icon_val);
        }
        if let Ok((cmd, _)) = prog.create_subkey(r"shell\open\command") {
            let _ = cmd.set_value("", &format!("\"{exe_str}\" \"%1\""));
        }
    }

    if let Ok((app, _)) = hkcu.create_subkey(r"Software\Classes\Applications\MinPack.exe") {
        let _ = app.set_value("FriendlyAppName", &"MinPack");
        if let Ok((cmd, _)) = app.create_subkey(r"shell\open\command") {
            let _ = cmd.set_value("", &format!("\"{exe_str}\" \"%1\""));
        }
        if let Ok((st, _)) = app.create_subkey("SupportedTypes") {
            for ext in ARCHIVE_EXTENSIONS {
                let _ = st.set_value(ext, &"");
            }
        }
    }

    for &ext in ARCHIVE_EXTENSIONS {
        let ext_path = format!(r"Software\Classes\{ext}");
        if let Ok((ek, _)) = hkcu.create_subkey(&ext_path) {
            if ext == ".mpk" {
                let _ = ek.set_value("", &"MinPack.Archive");
            }
            if let Ok((ow, _)) = ek.create_subkey("OpenWithProgids") {
                let _ = ow.set_value("MinPack.Archive", &"");
            }
        }
    }
}

#[cfg(windows)]
fn unregister_file_associations() {
    use winreg::RegKey;
    use winreg::enums::*;

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let _ = hkcu.delete_subkey_all(r"Software\Classes\MinPack.Archive");
    let _ = hkcu.delete_subkey_all(r"Software\Classes\Applications\MinPack.exe");

    for &ext in ARCHIVE_EXTENSIONS {
        let ow_path = format!(r"Software\Classes\{ext}\OpenWithProgids");
        if let Ok(ow) = hkcu.open_subkey_with_flags(&ow_path, KEY_SET_VALUE) {
            let _ = ow.delete_value("MinPack.Archive");
        }
        if ext == ".mpk" {
            let ext_path = format!(r"Software\Classes\{ext}");
            if let Ok(ek) = hkcu.open_subkey_with_flags(&ext_path, KEY_READ | KEY_SET_VALUE) {
                let cur: String = ek.get_value("").unwrap_or_default();
                if cur == "MinPack.Archive" {
                    let _ = ek.delete_value("");
                }
            }
        }
    }
}

#[cfg(windows)]
fn unregister_windows_integration(target: &Path) {
    use winreg::RegKey;
    use winreg::enums::*;

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let _ = hkcu.delete_subkey_all(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\MinPack");
    unregister_context_menu();
    unregister_file_associations();

    if let Ok((env_key, _)) = hkcu.create_subkey("Environment") {
        let cur_path: String = env_key.get_value("Path").unwrap_or_default();
        let cleaned = remove_from_user_path(&cur_path, &target.display().to_string());
        if cleaned != cur_path {
            let _ = write_user_path_preserving_type(&env_key, &cleaned);
            broadcast_env_change();
        }
    }
}

#[cfg(windows)]
fn remove_shortcuts() {
    if let Some(programs) = start_menu_programs_dir() {
        let _ = fs::remove_file(programs.join("MinPack.lnk"));
    }
    if let Some(desktop) = desktop_dir() {
        let _ = fs::remove_file(desktop.join("MinPack.lnk"));
    }
}

#[cfg(windows)]
fn start_menu_programs_dir() -> Option<PathBuf> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_Programs, KF_FLAG_DEFAULT, SHGetKnownFolderPath};

    unsafe {
        if let Ok(pwstr) = SHGetKnownFolderPath(&FOLDERID_Programs, KF_FLAG_DEFAULT, None) {
            let s = pwstr.to_string().ok();
            CoTaskMemFree(Some(pwstr.0 as *const _));
            if let Some(dir) = s {
                return Some(PathBuf::from(dir));
            }
        }
    }
    std::env::var("APPDATA")
        .ok()
        .map(|a| PathBuf::from(a).join(r"Microsoft\Windows\Start Menu\Programs"))
}

#[cfg(windows)]
fn desktop_dir() -> Option<PathBuf> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_Desktop, KF_FLAG_DEFAULT, SHGetKnownFolderPath};

    unsafe {
        if let Ok(pwstr) = SHGetKnownFolderPath(&FOLDERID_Desktop, KF_FLAG_DEFAULT, None) {
            let s = pwstr.to_string().ok();
            CoTaskMemFree(Some(pwstr.0 as *const _));
            if let Some(dir) = s {
                return Some(PathBuf::from(dir));
            }
        }
    }
    std::env::var("USERPROFILE")
        .ok()
        .map(|u| PathBuf::from(u).join("Desktop"))
}

/// Gracefully shuts down running `MinPack.exe` / `mpk.exe` instances holding files inside `target`
/// via native Windows Restart Manager (`RmStartSession` -> `RmRegisterResources` -> `RmShutdown`).
#[cfg(windows)]
fn shutdown_running_minpack_processes(target: &Path) {
    use windows::Win32::System::RestartManager::{
        RmEndSession, RmForceShutdown, RmRegisterResources, RmShutdown, RmStartSession,
    };
    use windows::core::{PCWSTR, PWSTR};

    let targets: Vec<Vec<u16>> = ["MinPack.exe", "mpk.exe"]
        .iter()
        .map(|name| target.join(name))
        .filter(|p| p.exists())
        .map(|p| to_wide(&p.display().to_string()))
        .collect();
    if targets.is_empty() {
        return;
    }

    unsafe {
        let mut session_handle = 0u32;
        let mut session_key = [0u16; 64];
        let start_err = RmStartSession(&mut session_handle, 0, PWSTR(session_key.as_mut_ptr()));
        if start_err.0 != 0 {
            return;
        }
        let ptrs: Vec<PCWSTR> = targets.iter().map(|w| PCWSTR(w.as_ptr())).collect();
        let reg_err = RmRegisterResources(session_handle, Some(&ptrs), None, None);
        if reg_err.0 == 0 {
            let _ = RmShutdown(session_handle, RmForceShutdown.0 as u32, None);
            std::thread::sleep(Duration::from_millis(250));
        }
        let _ = RmEndSession(session_handle);
    }
}

/// 0-UAC Windows NTFS self-deletion of the running executable:
/// Renames the primary `:DATA` stream to `:mpkdel` via `SetFileInformationByHandle(FileRenameInfo)`
/// and marks the file for deletion (`FileDispositionInfo`), deleting the 23.6 MB temp worker EXE
/// immediately when the process exits — ZERO admin rights, ZERO `cmd.exe`, ZERO `%TEMP%` leak!
#[cfg(windows)]
fn self_delete_running_exe_0uac() -> bool {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, DELETE, FILE_DISPOSITION_INFO, FILE_FLAGS_AND_ATTRIBUTES, FILE_RENAME_INFO,
        FILE_SHARE_READ, FileDispositionInfo, FileRenameInfo, OPEN_EXISTING, SYNCHRONIZE,
        SetFileInformationByHandle,
    };
    use windows::core::PCWSTR;

    let Ok(self_exe) = std::env::current_exe() else {
        return false;
    };
    let path_w = to_wide(&self_exe.display().to_string());
    let stream_name: Vec<u16> = ":mpkdel".encode_utf16().collect();

    unsafe {
        // Phase 1: Rename default data stream to `:mpkdel`
        let Ok(h1) = CreateFileW(
            PCWSTR(path_w.as_ptr()),
            (DELETE | SYNCHRONIZE).0,
            FILE_SHARE_READ,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        ) else {
            return false;
        };

        let stream_bytes = stream_name.len() * 2;
        let alloc_size = std::mem::size_of::<FILE_RENAME_INFO>() + stream_bytes;
        let mut rename_buf = vec![0u8; alloc_size];
        let info = rename_buf.as_mut_ptr() as *mut FILE_RENAME_INFO;
        (*info).FileNameLength = stream_bytes as u32;
        std::ptr::copy_nonoverlapping(
            stream_name.as_ptr(),
            (*info).FileName.as_mut_ptr(),
            stream_name.len(),
        );

        let renamed = SetFileInformationByHandle(
            h1,
            FileRenameInfo,
            rename_buf.as_ptr() as *const _,
            alloc_size as u32,
        )
        .is_ok();
        let _ = CloseHandle(h1);
        if !renamed {
            return false;
        }

        // Phase 2: Re-open and mark for deletion on close
        let Ok(h2) = CreateFileW(
            PCWSTR(path_w.as_ptr()),
            (DELETE | SYNCHRONIZE).0,
            FILE_SHARE_READ,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        ) else {
            return false;
        };

        let disp = FILE_DISPOSITION_INFO {
            DeleteFile: true.into(),
        };
        let marked = SetFileInformationByHandle(
            h2,
            FileDispositionInfo,
            &disp as *const _ as *const _,
            std::mem::size_of::<FILE_DISPOSITION_INFO>() as u32,
        )
        .is_ok();
        let _ = CloseHandle(h2);
        marked
    }
}

/// Fallback 0-UAC cleanup via `HKCU\...\RunOnce` if running on non-NTFS filesystem (FAT32/exFAT).
#[cfg(windows)]
fn schedule_hkcu_runonce_delete(path: &Path) {
    use winreg::RegKey;
    use winreg::enums::*;
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if let Ok((rk, _)) = hkcu.create_subkey(r"Software\Microsoft\Windows\CurrentVersion\RunOnce") {
        let name = format!("MinPackCleanup_{}", std::process::id());
        let cmd = format!("cmd.exe /C del /F /Q \"{}\"", path.display());
        let _ = rk.set_value(&name, &cmd);
    }
}

#[cfg(windows)]
fn notify_shell_assoc_changed() {
    use windows::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
    unsafe {
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
    }
}

#[cfg(windows)]
fn broadcast_env_change() {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
    };
    let env_w = to_wide("Environment");
    unsafe {
        let _ = SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(env_w.as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            1500,
            None,
        );
    }
}

#[cfg(windows)]
fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Balanced COM shortcut creator: only invokes `CoUninitialize()` when `CoInitializeEx`
/// succeeded (`S_OK` or `S_FALSE`), never tearing down a foreign MTA apartment.
#[cfg(windows)]
fn create_shortcut_com(lnk_path: &Path, target_exe: &Path, work_dir: &Path) -> Result<(), String> {
    use windows::Win32::Foundation::{S_FALSE, S_OK};
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize, IPersistFile,
    };
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    use windows::core::{Interface, PCWSTR};

    if let Some(parent) = lnk_path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }

    unsafe {
        let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let should_uninit = hr == S_OK || hr == S_FALSE;
        let res = (|| -> Result<(), String> {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| e.to_string())?;
            let exe_w = to_wide(&target_exe.display().to_string());
            let dir_w = to_wide(&work_dir.display().to_string());
            let desc_w = to_wide("MinPack — Multi-Core Native Rust Archiver");
            link.SetPath(PCWSTR(exe_w.as_ptr()))
                .map_err(|e| e.to_string())?;
            link.SetWorkingDirectory(PCWSTR(dir_w.as_ptr()))
                .map_err(|e| e.to_string())?;
            link.SetDescription(PCWSTR(desc_w.as_ptr()))
                .map_err(|e| e.to_string())?;
            link.SetIconLocation(PCWSTR(exe_w.as_ptr()), 0)
                .map_err(|e| e.to_string())?;

            let pf: IPersistFile = link.cast().map_err(|e| e.to_string())?;
            let lnk_w = to_wide(&lnk_path.display().to_string());
            pf.Save(PCWSTR(lnk_w.as_ptr()), true)
                .map_err(|e| e.to_string())?;
            Ok(())
        })();
        if should_uninit {
            CoUninitialize();
        }
        res
    }
}

#[cfg(windows)]
pub fn wait_for_pid_exit(pid: u32, timeout_ms: u32) {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    };

    unsafe {
        if let Ok(handle) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            let _ = WaitForSingleObject(handle, timeout_ms);
            let _ = CloseHandle(handle);
            std::thread::sleep(Duration::from_millis(250));
        }
    }
}

#[cfg(not(windows))]
pub fn wait_for_pid_exit(_pid: u32, _timeout_ms: u32) {}

#[cfg(windows)]
pub fn show_message_box(title: &str, text: &str, is_error: bool) {
    use windows::Win32::UI::WindowsAndMessaging::{
        MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MessageBoxW,
    };
    use windows::core::PCWSTR;

    let title_w = to_wide(title);
    let text_w = to_wide(text);
    let flags = MB_OK
        | if is_error {
            MB_ICONERROR
        } else {
            MB_ICONINFORMATION
        };
    unsafe {
        MessageBoxW(
            None,
            PCWSTR(text_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            flags,
        );
    }
}

#[cfg(not(windows))]
pub fn show_message_box(_title: &str, _text: &str, _is_error: bool) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_silent_and_unattended_flags() {
        let args = parse_args_from([
            "/quiet",
            "--wait-pid",
            "4321",
            "--target-dir=C:\\Apps\\MinPack",
            "--no-desktop",
            "--no-assoc",
            "--relaunch",
            "--updated-from",
            "0.2.1",
        ]);
        assert!(args.silent);
        assert!(args.relaunch);
        assert!(args.no_desktop);
        assert!(args.no_assoc);
        assert!(!args.uninstall);
        assert_eq!(args.wait_pid, Some(4321));
        assert_eq!(args.target_dir, PathBuf::from(r"C:\Apps\MinPack"));
        assert!(args.target_dir_explicit);
        assert_eq!(args.updated_from.as_deref(), Some("0.2.1"));

        let d_flag = parse_args_from(["/S", r"/D=D:\Tools\MinPack"]);
        assert!(d_flag.silent);
        assert_eq!(d_flag.target_dir, PathBuf::from(r"D:\Tools\MinPack"));
    }

    #[test]
    fn classifies_upgrade_repair_downgrade_and_prerelease() {
        let ex = ExistingInstall {
            version: "0.2.2".into(),
            install_dir: PathBuf::from(r"C:\Users\Me\AppData\Local\Programs\MinPack"),
        };
        assert_eq!(
            classify_install_action(Some(&ex), "0.3.0"),
            InstallAction::Upgrade {
                from: "0.2.2".into()
            }
        );
        assert_eq!(
            classify_install_action(Some(&ex), "0.2.2"),
            InstallAction::Repair {
                current: "0.2.2".into()
            }
        );
        assert_eq!(
            classify_install_action(Some(&ex), "0.2.1"),
            InstallAction::Downgrade {
                current: "0.2.2".into()
            }
        );
        let pre = ExistingInstall {
            version: "0.2.2-beta.1".into(),
            install_dir: ex.install_dir.clone(),
        };
        assert_eq!(
            classify_install_action(Some(&pre), "0.2.2"),
            InstallAction::Upgrade {
                from: "0.2.2-beta.1".into()
            }
        );
    }

    #[test]
    fn forbidden_directory_guard_blocks_roots_and_profile_dirs() {
        assert!(validate_safe_target_dir(Path::new("")).is_err());
        assert!(validate_safe_target_dir(Path::new(r"C:\")).is_err());
        assert!(validate_safe_target_dir(Path::new(r"C:\Windows")).is_err());
        assert!(validate_safe_target_dir(Path::new(r"C:\Program Files")).is_err());
        assert!(validate_safe_target_dir(Path::new(r"D:\Apps\MinPack")).is_ok());
    }

    #[test]
    fn manifest_uninstall_preserves_unrelated_user_files() {
        let tmp = std::env::temp_dir().join(format!("mpk_setup_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join("icons")).unwrap();
        fs::write(tmp.join("MinPack.exe"), b"bin").unwrap();
        fs::write(tmp.join("icons/icon.ico"), b"ico").unwrap();
        fs::write(tmp.join("user_important_notes.txt"), b"DO NOT DELETE").unwrap();
        let manifest = InstallManifest {
            version: "0.2.2".into(),
            installed_files: vec![
                "MinPack.exe".into(),
                "icons/icon.ico".into(),
                INSTALL_MANIFEST_FILE.into(),
            ],
            create_start_menu: false,
            create_desktop: false,
            add_to_path: false,
            register_context_menu: false,
            register_file_associations: false,
            language: "en".into(),
        };
        fs::write(
            tmp.join(INSTALL_MANIFEST_FILE),
            serde_json::to_vec(&manifest).unwrap(),
        )
        .unwrap();

        let opts = UninstallOptions {
            target_dir: tmp.clone(),
            remove_user_data: false,
        };
        run_uninstall_with_progress(&opts, |_| {}).unwrap();

        assert!(!tmp.join("MinPack.exe").exists());
        assert!(!tmp.join("icons/icon.ico").exists());
        assert!(
            tmp.join("user_important_notes.txt").exists(),
            "Uninstall MUST preserve unrelated user files!"
        );
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn merges_and_cleans_user_path_without_duplicates() {
        let p = r"%USERPROFILE%\AppData\Local\Microsoft\WindowsApps;C:\Tools";
        let target = r"C:\Users\Me\AppData\Local\Programs\MinPack";
        let merged = merge_user_path(p, target);
        assert_eq!(merged, format!("{p};{target}"));
        let dedup = merge_user_path(&merged, r"c:\users\me\appdata\local\programs\minpack\");
        assert_eq!(dedup, merged);
        let cleaned = remove_from_user_path(&merged, target);
        assert_eq!(cleaned, p);
    }
}
