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

mod payload_meta {
    include!(concat!(env!("OUT_DIR"), "/payload_meta.rs"));
}
use payload_meta::{
    PAYLOAD_BLAKE3_HEX, PAYLOAD_COMPRESSED_BYTES, PAYLOAD_FILE_COUNT, PAYLOAD_UNCOMPRESSED_BYTES,
};

pub const EMBEDDED_PAYLOAD: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/payload.tar.zst"));
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const INSTALLED_MARKER: &str = minpack_shared::INSTALLED_MARKER_FILE;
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupArgs {
    pub silent: bool,
    pub relaunch: bool,
    pub repair: bool,
    pub allow_downgrade: bool,
    pub uninstall: bool,
    pub uninstall_worker: bool,
    pub remove_data: bool,
    pub no_start_menu: bool,
    pub no_desktop: bool,
    pub no_path: bool,
    pub no_context_menu: bool,
    pub no_assoc: bool,
    pub no_system_integration: bool,
    pub show_help: bool,
    pub show_version: bool,
    pub lang_override: Option<String>,
    pub wait_pid: Option<u32>,
    pub target_dir: PathBuf,
    pub target_dir_explicit: bool,
    pub updated_from: Option<String>,
    pub preview: Option<String>,
    pub qa_capture: Option<PathBuf>,
    pub qa_light: bool,
    pub unknown_args: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallOptions {
    pub target_dir: PathBuf,
    pub create_start_menu: bool,
    pub create_desktop: bool,
    pub add_to_path: bool,
    pub register_context_menu: bool,
    pub register_file_associations: bool,
    pub skip_os_integration: bool,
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
            skip_os_integration: false,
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
    pub skip_os_integration: bool,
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
        registered_file_associations: bool,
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
        repair: false,
        allow_downgrade: false,
        uninstall: false,
        uninstall_worker: false,
        remove_data: false,
        no_start_menu: false,
        no_desktop: false,
        no_path: false,
        no_context_menu: false,
        no_assoc: false,
        no_system_integration: false,
        show_help: false,
        show_version: false,
        lang_override: None,
        wait_pid: None,
        target_dir: default_install_dir(),
        target_dir_explicit: false,
        updated_from: None,
        preview: None,
        qa_capture: None,
        qa_light: false,
        unknown_args: Vec::new(),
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
        if let Some(val) = arg.strip_prefix("--lang=") {
            let v = val.trim().to_ascii_lowercase();
            if v == "vi" || v == "en" {
                args.lang_override = Some(v);
            } else {
                args.unknown_args.push(arg);
            }
            continue;
        }
        match lower.as_str() {
            "--silent" | "/s" | "/silent" | "/quiet" | "/verysilent" | "-s" => args.silent = true,
            "--relaunch" => args.relaunch = true,
            "--repair" | "/repair" => args.repair = true,
            "--allow-downgrade" => args.allow_downgrade = true,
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
            "--no-system-integration" => args.no_system_integration = true,
            "--help" | "-h" | "/?" => args.show_help = true,
            "--version" | "-v" => args.show_version = true,
            "--lang" => {
                if let Some(v) = it.next() {
                    let lv = v.trim().to_ascii_lowercase();
                    if lv == "vi" || lv == "en" {
                        args.lang_override = Some(lv);
                    } else {
                        args.unknown_args.push(format!("--lang {v}"));
                    }
                } else {
                    args.unknown_args.push(arg);
                }
            }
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
            _ => {
                args.unknown_args.push(arg);
            }
        }
    }
    args
}

pub fn parse_args() -> SetupArgs {
    parse_args_from(std::env::args().skip(1))
}

pub fn parse_marker_version(content: &str) -> Option<String> {
    for line in content.lines() {
        let trimmed = line.trim_start_matches('\u{FEFF}').trim();
        if let Some(rest) = trimmed.strip_prefix("version=") {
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
    if dir.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(format!(
            "Refusing installation path containing parent traversal ('..'): {raw}"
        ));
    }

    let abs = if dir.is_absolute() {
        dir.to_path_buf()
    } else {
        std::path::absolute(dir)
            .map_err(|e| format!("Failed to resolve installation path '{raw}': {e}"))?
    };

    let mut clean = PathBuf::new();
    for comp in abs.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                clean.pop();
            }
            other => clean.push(other.as_os_str()),
        }
    }

    let norm = normalize_path_key(&clean);
    // Reject drive roots like `c:` or `d:`
    if norm.len() <= 3 && norm.ends_with(':') {
        return Err(format!(
            "Refusing to install/uninstall directly in drive root: {raw}"
        ));
    }
    let normal_count = clean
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
        r"c:\programdata".into(),
        r"c:\users".into(),
    ];
    for var in [
        "USERPROFILE",
        "LOCALAPPDATA",
        "APPDATA",
        "SYSTEMROOT",
        "PROGRAMFILES",
        "PROGRAMFILES(X86)",
        "PROGRAMDATA",
        "TEMP",
        "TMP",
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

pub fn detect_existing_install_in_dir(dir: &Path) -> Option<ExistingInstall> {
    if let Ok(content) = fs::read_to_string(dir.join(INSTALLED_MARKER))
        && let Some(version) = parse_marker_version(&content)
    {
        return Some(ExistingInstall {
            version,
            install_dir: dir.to_path_buf(),
        });
    }
    if let Some(manifest) = load_install_manifest(dir)
        && !manifest.version.trim().is_empty()
    {
        return Some(ExistingInstall {
            version: manifest.version,
            install_dir: dir.to_path_buf(),
        });
    }
    None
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

fn normalize_path_segment(seg: &str) -> String {
    seg.trim()
        .trim_matches('"')
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase()
}

pub fn merge_user_path(current: &str, target: &str) -> String {
    let target_norm = normalize_path_segment(target);
    let already = current
        .split(';')
        .any(|seg| normalize_path_segment(seg) == target_norm);
    if already {
        return current.to_string();
    }
    let clean_target = target.trim().trim_matches('"').replace('/', "\\");
    if current.trim().is_empty() {
        clean_target
    } else {
        format!("{};{}", current.trim_end_matches(';'), clean_target)
    }
}

pub fn remove_from_user_path(current: &str, target: &str) -> String {
    let target_norm = normalize_path_segment(target);
    let kept: Vec<&str> = current
        .split(';')
        .map(str::trim)
        .filter(|seg| !seg.is_empty() && normalize_path_segment(seg) != target_norm)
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
    let prev_install_dir = if opts.skip_os_integration {
        None
    } else {
        detect_existing_install()
            .map(|e| e.install_dir)
            .filter(|old| !paths_equal_ci(old, target))
    };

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
    if !opts.skip_os_integration {
        shutdown_running_minpack_processes(target);
    }

    minpack_shared::swap_directory_with_rollback(&staging, target, &mut |fname| {
        emit(ProgressEvent::ExtractionProgress {
            fraction: 0.82,
            current_file: fname.to_string(),
            file_size_bytes: 0,
            speed_bps: extracted_total as f64 / elapsed,
        });
    })
    .map_err(|e| format!("Failed to install application files: {e}"))?;

    if let Ok(self_exe) = std::env::current_exe() {
        let uninst = target.join("Uninstall-MinPack.exe");
        if !paths_equal_ci(&self_exe, &uninst) {
            minpack_shared::copy_file_with_backup(&self_exe, &uninst)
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
    if !opts.skip_os_integration {
        let settings_path = minpack_shared::AppSettings::default_path();
        if !settings_path.exists() {
            let s = minpack_shared::AppSettings {
                language: opts.language.clone(),
                ..Default::default()
            };
            let _ = s.save_to(&settings_path);
        }
    }

    emit(ProgressEvent::StepFinished { step: 1 });

    // Step 2: Shortcuts, Add/Remove Programs, & User PATH (preserving REG_EXPAND_SZ)
    let is_vi = opts.language.eq_ignore_ascii_case("vi");
    emit(ProgressEvent::StepStarted {
        step: 2,
        detail: if is_vi {
            "Phím tắt & PATH".to_string()
        } else {
            "Start Menu / PATH".to_string()
        },
    });
    emit(ProgressEvent::ExtractionProgress {
        fraction: 0.90,
        current_file: if is_vi {
            "Phím tắt & biến PATH".to_string()
        } else {
            "Shortcuts & PATH".to_string()
        },
        file_size_bytes: 0,
        speed_bps: 0.0,
    });
    #[cfg(windows)]
    let (actual_start_menu, actual_desktop, actual_path) = if opts.skip_os_integration {
        (false, false, false)
    } else {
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
        current_file: if is_vi {
            "Explorer & Định dạng tệp".to_string()
        } else {
            "Explorer & Associations".to_string()
        },
        file_size_bytes: 0,
        speed_bps: 0.0,
    });
    #[cfg(windows)]
    let (actual_ctx, actual_assoc) = if opts.skip_os_integration {
        (false, false)
    } else {
        let gui_exe = target.join("MinPack.exe");
        let shell_opts = minpack_shared::ShellInstallOptions {
            install_dir: target,
            gui_exe: &gui_exe,
            register_context_menu: opts.register_context_menu,
            register_file_associations: opts.register_file_associations,
            try_win11_sparse: true,
        };
        match minpack_shared::install_windows_shell(&shell_opts) {
            Ok(out) => {
                for note in out.notes {
                    append_setup_log(&note);
                }
                (
                    out.sparse_package_registered || out.classic_context_menu_registered,
                    out.file_associations_registered,
                )
            }
            Err(err) => {
                append_setup_log(&format!("Shell registration warning: {err}"));
                (false, false)
            }
        }
    };
    #[cfg(not(windows))]
    let (actual_ctx, actual_assoc) = (false, false);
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
        registered_context_menu: actual_ctx,
        registered_file_associations: actual_assoc,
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
    if !opts.skip_os_integration {
        shutdown_running_minpack_processes(target);
        unregister_windows_integration(target);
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
    if !opts.skip_os_integration {
        remove_shortcuts();
    }
    if opts.remove_user_data && !opts.skip_os_integration {
        if let Some(data_dir) = user_data_dir()
            && data_dir.exists()
        {
            let _ = fs::remove_dir_all(&data_dir);
        }
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            let local_data = PathBuf::from(local).join("MinPack");
            if local_data.exists() {
                let _ = fs::remove_dir_all(&local_data);
            }
        }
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
                    // Rename on the SAME volume first (cross-volume rename to %TEMP% fails on D:\!)
                    let same_vol_trash = p.with_file_name(format!(
                        "minpack_shell_win.dll{}-{}.old",
                        minpack_shared::UPDATE_BACKUP_MARKER,
                        std::process::id()
                    ));
                    if fs::rename(&p, &same_vol_trash).is_ok() {
                        #[cfg(windows)]
                        if !opts.skip_os_integration {
                            schedule_hkcu_runonce_delete(&same_vol_trash);
                        }
                    } else {
                        let temp_trash = std::env::temp_dir()
                            .join(format!("minpack_shell_old_{}.dll", std::process::id()));
                        if fs::rename(&p, &temp_trash).is_err() {
                            locked_remaining.push(format!("{} ({e})", p.display()));
                        } else {
                            #[cfg(windows)]
                            if !opts.skip_os_integration {
                                schedule_hkcu_runonce_delete(&temp_trash);
                            }
                        }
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
                    && name.contains(minpack_shared::UPDATE_BACKUP_MARKER)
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
        registered_file_associations: false,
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
    for var in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(val) = std::env::var(var) {
            let lower = val.to_ascii_lowercase();
            if lower.starts_with("vi") {
                return true;
            }
            if !lower.is_empty() && lower != "c" && lower != "posix" {
                return false;
            }
        }
    }
    false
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

#[cfg(windows)]
fn unregister_windows_integration(target: &Path) {
    use winreg::RegKey;
    use winreg::enums::*;

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let _ = hkcu.delete_subkey_all(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\MinPack");
    let _ = minpack_shared::uninstall_windows_shell();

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
/// via native Windows Restart Manager (`RmStartSession` -> `RmRegisterResources` -> graceful
/// `RmShutdown(0)` first, falling back to `RmForceShutdown` only if still running).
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
            // Try graceful WM_CLOSE shutdown first so MinPack can save settings & flush state
            let graceful = RmShutdown(session_handle, 0, None);
            if graceful.0 != 0 {
                let _ = RmShutdown(session_handle, RmForceShutdown.0 as u32, None);
            }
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
        FILE_SHARE_DELETE, FILE_SHARE_READ, FileDispositionInfo, FileRenameInfo, OPEN_EXISTING,
        SYNCHRONIZE, SetFileInformationByHandle,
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
            FILE_SHARE_READ | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        ) else {
            return false;
        };

        // Allocate strictly 8-byte aligned buffer for `FILE_RENAME_INFO` (zero Rust UB!)
        let stream_bytes = stream_name.len() * 2;
        let alloc_size = std::mem::size_of::<FILE_RENAME_INFO>() + stream_bytes;
        let words = alloc_size.div_ceil(std::mem::size_of::<u64>());
        let mut rename_buf = vec![0u64; words];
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
            FILE_SHARE_READ | FILE_SHARE_DELETE,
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
    use std::sync::atomic::{AtomicU64, Ordering};
    use winreg::RegKey;
    use winreg::enums::*;
    static RUNONCE_SEQ: AtomicU64 = AtomicU64::new(1);
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if let Ok((rk, _)) = hkcu.create_subkey(r"Software\Microsoft\Windows\CurrentVersion\RunOnce") {
        let seq = RUNONCE_SEQ.fetch_add(1, Ordering::Relaxed);
        let name = format!("MinPackCleanup_{}_{seq}", std::process::id());
        let cmd = format!("cmd.exe /C del /F /Q \"{}\"", path.display());
        let _ = rk.set_value(&name, &cmd);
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
            skip_os_integration: true,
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

    #[test]
    fn parses_repair_lang_allow_downgrade_and_rejects_unknown_args() {
        let args = parse_args_from([
            "--silent",
            "--repair",
            "--allow-downgrade",
            "--lang",
            "en",
            "--no-system-integration",
        ]);
        assert!(args.silent);
        assert!(args.repair);
        assert!(args.allow_downgrade);
        assert!(args.no_system_integration);
        assert_eq!(args.lang_override.as_deref(), Some("en"));
        assert!(args.unknown_args.is_empty());

        let args_eq = parse_args_from(["--lang=vi"]);
        assert_eq!(args_eq.lang_override.as_deref(), Some("vi"));
        assert!(args_eq.unknown_args.is_empty());

        let bad = parse_args_from(["--bogus-flag", "--lang=fr"]);
        assert_eq!(bad.unknown_args.len(), 2);
    }

    #[test]
    fn target_dir_guard_blocks_parent_traversal_and_relative_system_paths() {
        assert!(validate_safe_target_dir(Path::new(r"C:\Apps\..\Windows")).is_err());
        assert!(validate_safe_target_dir(Path::new(r"..\MinPack")).is_err());
        assert!(validate_safe_target_dir(Path::new(r"D:\")).is_err());
    }

    #[test]
    fn setup_i18n_vi_and_en_have_full_non_empty_parity() {
        use crate::i18n::Lang;

        for lang in [Lang::Vi, Lang::En] {
            for s in [
                lang.window_title(),
                lang.hero_subtitle(),
                lang.pill_no_uac(),
                lang.customize_label(true),
                lang.customize_label(false),
                lang.browse_btn(),
                lang.opt_start_menu(),
                lang.opt_desktop(),
                lang.opt_path(),
                lang.opt_context_menu(),
                lang.opt_file_assoc(),
                lang.install_now(),
                lang.license_note(),
                lang.uninstall_link(),
                lang.uninstalling_title(),
                lang.step_done(),
                lang.running_footer(),
                lang.done_install_title(),
                lang.done_uninstall_title(),
                lang.done_uninstall_sub(),
                lang.pill_shortcuts(),
                lang.pill_start_only(),
                lang.pill_desktop_only(),
                lang.pill_path(),
                lang.pill_explorer(),
                lang.pill_file_assoc(),
                lang.launch_now_check(),
                lang.open_folder_btn(),
                lang.finish_btn(),
                lang.close_btn(),
                lang.manage_title(),
                lang.uninstall_bullet_1(),
                lang.uninstall_bullet_2(),
                lang.uninstall_bullet_3(),
                lang.remove_data_check(),
                lang.remove_data_hint(),
                lang.repair_btn(),
                lang.uninstall_btn(),
                lang.error_title(),
                lang.retry_btn(),
            ] {
                assert!(!s.trim().is_empty(), "Empty setup i18n text for {lang:?}");
            }
            assert!(!lang.space_info("10 MB", Some("5 GB")).is_empty());
            assert!(!lang.upgrade_now("0.4.0").is_empty());
            assert!(!lang.repair_now("0.4.0").is_empty());
            assert!(!lang.downgrade_now("0.3.0").is_empty());
            assert!(!lang.downgrade_banner("0.4.0", "0.3.0").is_empty());
            assert!(!lang.insufficient_space_err("50 MB", "10 MB").is_empty());
            assert_eq!(lang.install_step_labels("12 MB").len(), 4);
            assert_eq!(lang.uninstall_step_labels().len(), 3);
        }
    }
}
