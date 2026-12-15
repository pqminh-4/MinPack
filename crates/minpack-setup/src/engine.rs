//! Pure-Rust / Native Win32 Installation & Uninstallation Engine.
//!
//! Safety guarantees:
//! - Zero `powershell.exe`, zero `cmd.exe`, zero `reg.exe`, zero hidden scripts.
//! - 100% pure Win32 APIs (`IShellLinkW`, `SHGetKnownFolderPath`, `ShellExecuteW`,
//!   `GetDiskFreeSpaceExW`, `MoveFileExW`, `SendMessageTimeoutW`, `WaitForSingleObject`, `winreg`).
//! - Streaming entry-by-entry Zstd extraction with real byte-accurate progress & MB/s telemetry.

use std::fs::{self, File};
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

#[allow(dead_code)]
mod payload_meta {
    include!(concat!(env!("OUT_DIR"), "/payload_meta.rs"));
}
use payload_meta::{PAYLOAD_COMPRESSED_BYTES, PAYLOAD_UNCOMPRESSED_BYTES};

pub const EMBEDDED_PAYLOAD: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/payload.tar.zst"));
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const INSTALLED_MARKER: &str = ".minpack-installed";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupArgs {
    pub silent: bool,
    pub relaunch: bool,
    pub uninstall: bool,
    pub uninstall_worker: bool,
    pub remove_data: bool,
    pub wait_pid: Option<u32>,
    pub target_dir: PathBuf,
    pub target_dir_explicit: bool,
    pub updated_from: Option<String>,
    pub preview: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallOptions {
    pub target_dir: PathBuf,
    pub create_start_menu: bool,
    pub create_desktop: bool,
    pub add_to_path: bool,
    pub register_context_menu: bool,
}

impl InstallOptions {
    pub fn defaults_for(target_dir: PathBuf) -> Self {
        Self {
            target_dir,
            create_start_menu: true,
            create_desktop: true,
            add_to_path: true,
            register_context_menu: true,
        }
    }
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

pub fn required_disk_bytes() -> u64 {
    if PAYLOAD_UNCOMPRESSED_BYTES > 0 {
        PAYLOAD_UNCOMPRESSED_BYTES.saturating_add(4 * 1024 * 1024)
    } else {
        52 * 1024 * 1024
    }
}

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
        wait_pid: None,
        target_dir: default_install_dir(),
        target_dir_explicit: false,
        updated_from: None,
        preview: None,
    };

    let mut it = iter.into_iter().map(Into::into);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--silent" | "/S" | "/silent" => args.silent = true,
            "--relaunch" => args.relaunch = true,
            "--uninstall" => args.uninstall = true,
            "--uninstall-worker" => {
                args.uninstall_worker = true;
                args.silent = true;
            }
            "--remove-data" => args.remove_data = true,
            "--wait-pid" => {
                if let Some(v) = it.next() {
                    args.wait_pid = v.parse::<u32>().ok();
                }
            }
            "--target-dir" => {
                if let Some(v) = it.next() {
                    args.target_dir = PathBuf::from(v);
                    args.target_dir_explicit = true;
                }
            }
            "--updated-from" => {
                args.updated_from = it.next();
            }
            "--preview" => {
                args.preview = it.next();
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

fn parse_semver_tuple(v: &str) -> Option<(u64, u64, u64)> {
    let trimmed = v.trim().trim_start_matches('v');
    let core = trimmed.split('-').next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next()?.parse::<u64>().ok()?;
    Some((major, minor, patch))
}

pub fn classify_install_action(existing: Option<&ExistingInstall>, new_version: &str) -> InstallAction {
    let Some(ex) = existing else {
        return InstallAction::Fresh;
    };
    match (parse_semver_tuple(&ex.version), parse_semver_tuple(new_version)) {
        (Some(old_v), Some(new_v)) if new_v > old_v => InstallAction::Upgrade {
            from: ex.version.clone(),
        },
        _ => InstallAction::Repair {
            current: ex.version.clone(),
        },
    }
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
    if let Ok(content) = fs::read_to_string(def.join(INSTALLED_MARKER)) {
        if let Some(version) = parse_marker_version(&content) {
            return Some(ExistingInstall {
                version,
                install_dir: def,
            });
        }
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

pub fn run_install_with_progress<F>(opts: &InstallOptions, mut emit: F) -> Result<(), String>
where
    F: FnMut(ProgressEvent),
{
    let target = &opts.target_dir;
    let total_expected = PAYLOAD_UNCOMPRESSED_BYTES.max(1);

    // Step 0: Extract Zstd package entry-by-entry with live byte progress
    emit(ProgressEvent::StepStarted {
        step: 0,
        detail: format!("payload.tar.zst ({})", format_bytes(compressed_payload_bytes())),
    });

    fs::create_dir_all(target).map_err(|e| format!("Tạo thư mục cài đặt lỗi: {e}"))?;

    let staging = std::env::temp_dir().join(format!("minpack_setup_stage_{}", std::process::id()));
    if staging.exists() {
        let _ = fs::remove_dir_all(&staging);
    }
    fs::create_dir_all(&staging).map_err(|e| format!("Tạo thư mục tạm lỗi: {e}"))?;

    let decoder = zstd::stream::Decoder::new(Cursor::new(EMBEDDED_PAYLOAD))
        .map_err(|e| format!("Khởi tạo bộ giải nén Zstd lỗi: {e}"))?;
    let mut archive = tar::Archive::new(decoder);

    let start_time = Instant::now();
    let mut extracted_total = 0u64;
    let mut last_emit = Instant::now()
        .checked_sub(Duration::from_millis(100))
        .unwrap_or_else(Instant::now);
    let mut buf = vec![0u8; 64 * 1024];

    let entries = archive
        .entries()
        .map_err(|e| format!("Đọc danh sách tệp trong gói cài đặt lỗi: {e}"))?;

    for entry_res in entries {
        let mut entry = entry_res.map_err(|e| format!("Giải nén tệp lỗi: {e}"))?;
        let rel_path = entry
            .path()
            .map_err(|e| format!("Đọc đường dẫn tệp lỗi: {e}"))?
            .into_owned();

        // Guard against path traversal inside archive
        if rel_path.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
            continue;
        }

        let dest = staging.join(&rel_path);
        let entry_size = entry.size();
        let display_name = rel_path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| rel_path.display().to_string());

        if entry.header().entry_type().is_dir() {
            fs::create_dir_all(&dest).map_err(|e| format!("Tạo thư mục lỗi: {e}"))?;
            continue;
        }

        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("Tạo thư mục con lỗi: {e}"))?;
        }

        let mut out = File::create(&dest)
            .map_err(|e| format!("Tạo tệp {} lỗi: {e}", dest.display()))?;

        loop {
            let n = entry
                .read(&mut buf)
                .map_err(|e| format!("Giải nén {} lỗi: {e}", display_name))?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n])
                .map_err(|e| format!("Ghi tệp {} lỗi: {e}", display_name))?;
            extracted_total = extracted_total.saturating_add(n as u64);

            if last_emit.elapsed() >= Duration::from_millis(35) {
                let elapsed = start_time.elapsed().as_secs_f64().max(0.001);
                let speed_bps = extracted_total as f64 / elapsed;
                let frac = (extracted_total as f32 / total_expected as f32).clamp(0.0, 0.72);
                emit(ProgressEvent::ExtractionProgress {
                    fraction: frac,
                    current_file: display_name.clone(),
                    file_size_bytes: entry_size,
                    speed_bps,
                });
                last_emit = Instant::now();
            }
        }
    }

    let elapsed = start_time.elapsed().as_secs_f64().max(0.001);
    emit(ProgressEvent::ExtractionProgress {
        fraction: 0.74,
        current_file: "MinPack.exe".to_string(),
        file_size_bytes: extracted_total,
        speed_bps: extracted_total as f64 / elapsed,
    });
    emit(ProgressEvent::StepFinished { step: 0 });

    // Step 1: Atomic lock-safe swap into target_dir
    emit(ProgressEvent::StepStarted {
        step: 1,
        detail: "MinPack.exe".to_string(),
    });
    let swap_res = swap_directory(&staging, target, &mut |fname| {
        emit(ProgressEvent::ExtractionProgress {
            fraction: 0.82,
            current_file: fname.to_string(),
            file_size_bytes: 0,
            speed_bps: extracted_total as f64 / elapsed,
        });
    });
    let _ = fs::remove_dir_all(&staging);
    swap_res?;

    if let Ok(self_exe) = std::env::current_exe() {
        let uninst = target.join("Uninstall-MinPack.exe");
        if self_exe != uninst {
            let _ = copy_with_old_swap(&self_exe, &uninst);
        }
    }
    let _ = fs::write(
        target.join(INSTALLED_MARKER),
        format!("version={APP_VERSION}\n"),
    );

    emit(ProgressEvent::StepFinished { step: 1 });

    // Step 2: Shortcuts, Add/Remove Programs, & User PATH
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
    {
        register_programs_and_shortcuts(opts)?;
    }
    emit(ProgressEvent::StepFinished { step: 2 });

    // Step 3: Windows Explorer Context Menu
    emit(ProgressEvent::StepStarted {
        step: 3,
        detail: "Windows Explorer".to_string(),
    });
    emit(ProgressEvent::ExtractionProgress {
        fraction: 0.97,
        current_file: "Explorer Context Menu".to_string(),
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
        created_start_menu: opts.create_start_menu,
        created_desktop: opts.create_desktop,
        added_to_path: opts.add_to_path,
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

    // Step 0: Remove Registry & PATH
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
    {
        remove_shortcuts();
    }
    if opts.remove_user_data {
        if let Some(data_dir) = user_data_dir() {
            if data_dir.exists() {
                let _ = fs::remove_dir_all(&data_dir);
            }
        }
    }
    emit(ProgressEvent::StepFinished { step: 1 });

    // Step 2: Remove application files in target_dir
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

    if target.exists() {
        for entry in fs::read_dir(target).into_iter().flatten().flatten() {
            let p = entry.path();
            if let Some(ref me) = self_exe {
                if paths_equal_ci(&p, me) {
                    needs_self_cleanup_worker = true;
                    continue;
                }
            }
            if p.is_dir() {
                let _ = fs::remove_dir_all(&p);
            } else {
                let _ = fs::remove_file(&p);
            }
        }
        if !needs_self_cleanup_worker {
            let _ = fs::remove_dir(target);
        }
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

/// Pure-Win32 self-cleanup worker: waits for parent Uninstall-MinPack.exe to exit,
/// deletes remaining files & empty install directory, and schedules temp worker deletion on reboot.
pub fn run_uninstall_worker(args: &SetupArgs) {
    if let Some(pid) = args.wait_pid {
        wait_for_pid_exit(pid, 15_000);
    }
    if args.target_dir.exists() {
        for _ in 0..10 {
            if fs::remove_dir_all(&args.target_dir).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(150));
        }
    }
    #[cfg(windows)]
    {
        if let Ok(self_exe) = std::env::current_exe() {
            schedule_delete_on_reboot(&self_exe);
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

fn paths_equal_ci(a: &Path, b: &Path) -> bool {
    a.to_string_lossy()
        .eq_ignore_ascii_case(&b.to_string_lossy())
}

fn copy_with_old_swap(src: &Path, dst: &Path) -> Result<(), String> {
    if dst.exists() {
        let name = dst
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "file".into());
        let old = dst.with_file_name(format!("{name}.old"));
        if old.exists() {
            let _ = fs::remove_file(&old);
        }
        let mut moved = false;
        for _ in 0..10 {
            if fs::rename(dst, &old).is_ok() {
                moved = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(150));
        }
        if !moved {
            return Err(format!(
                "Tệp đang bị khóa bởi tiến trình khác: {}",
                dst.display()
            ));
        }
        fs::copy(src, dst).map_err(|e| format!("Sao chép {} lỗi: {e}", dst.display()))?;
        let _ = fs::remove_file(&old);
    } else {
        fs::copy(src, dst).map_err(|e| format!("Sao chép {} lỗi: {e}", dst.display()))?;
    }
    Ok(())
}

fn swap_directory<F>(src: &Path, dst: &Path, on_file: &mut F) -> Result<(), String>
where
    F: FnMut(&str),
{
    for entry in fs::read_dir(src).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let s = entry.path();
        let name = entry.file_name();
        let d = dst.join(&name);

        if s.is_dir() {
            fs::create_dir_all(&d).map_err(|e| e.to_string())?;
            swap_directory(&s, &d, on_file)?;
            continue;
        }

        on_file(&name.to_string_lossy());
        copy_with_old_swap(&s, &d)?;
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
        // Primary language ID 0x2A = LANG_VIETNAMESE (0x042A = vi-VN)
        (lang_id & 0x03FF) == 0x2A
    }
}

#[cfg(not(windows))]
pub fn detect_system_is_vietnamese() -> bool {
    true
}

#[cfg(windows)]
pub fn is_windows_11() -> bool {
    use winreg::RegKey;
    use winreg::enums::*;
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    if let Ok(key) = hklm.open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion") {
        let build_str: String = key.get_value("CurrentBuildNumber").unwrap_or_default();
        if let Ok(build) = build_str.trim().parse::<u32>() {
            return build >= 22000;
        }
    }
    false
}

#[cfg(not(windows))]
pub fn is_windows_11() -> bool {
    false
}

#[cfg(windows)]
fn register_programs_and_shortcuts(opts: &InstallOptions) -> Result<(), String> {
    use winreg::RegKey;
    use winreg::enums::*;

    let target = &opts.target_dir;
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (key, _) = hkcu
        .create_subkey(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\MinPack")
        .map_err(|e| e.to_string())?;

    let exe = target.join("MinPack.exe");
    let uninst = target.join("Uninstall-MinPack.exe");
    let exe_str = exe.display().to_string();
    let est_kb = (required_disk_bytes() / 1024).min(u32::MAX as u64) as u32;

    let _ = key.set_value("DisplayName", &"MinPack");
    let _ = key.set_value("DisplayVersion", &APP_VERSION);
    let _ = key.set_value("Publisher", &"MinPack Contributors");
    let _ = key.set_value("InstallLocation", &target.display().to_string());
    let _ = key.set_value("DisplayIcon", &exe_str);
    let _ = key.set_value("EstimatedSize", &est_kb);
    let _ = key.set_value(
        "UninstallString",
        &format!("\"{}\" --uninstall", uninst.display()),
    );
    let _ = key.set_value("NoModify", &1u32);
    let _ = key.set_value("NoRepair", &0u32);

    // User PATH management + WM_SETTINGCHANGE broadcast
    if let Ok((env_key, _)) = hkcu.create_subkey("Environment") {
        let cur_path: String = env_key.get_value("Path").unwrap_or_default();
        let target_str = target.display().to_string();
        let updated = if opts.add_to_path {
            merge_user_path(&cur_path, &target_str)
        } else {
            remove_from_user_path(&cur_path, &target_str)
        };
        if updated != cur_path {
            let _ = env_key.set_value("Path", &updated);
            broadcast_env_change();
        }
    }

    // Start Menu shortcut (native COM IShellLinkW)
    if let Ok(appdata) = std::env::var("APPDATA") {
        let lnk = PathBuf::from(appdata)
            .join(r"Microsoft\Windows\Start Menu\Programs\MinPack.lnk");
        if opts.create_start_menu {
            let _ = create_shortcut_com(&lnk, &exe, target);
        } else {
            let _ = fs::remove_file(&lnk);
        }
    }

    // Desktop shortcut (native SHGetKnownFolderPath + COM IShellLinkW)
    if let Some(desktop) = desktop_dir() {
        let lnk = desktop.join("MinPack.lnk");
        if opts.create_desktop {
            let _ = create_shortcut_com(&lnk, &exe, target);
        } else {
            let _ = fs::remove_file(&lnk);
        }
    }

    Ok(())
}

#[cfg(windows)]
fn register_context_menu(target: &Path) {
    use winreg::RegKey;
    use winreg::enums::*;

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let exe_str = target.join("MinPack.exe").display().to_string();
    let mpk_str = target.join("mpk.exe").display().to_string();

    let verbs: &[(&str, &str, String)] = &[
        (
            r"Software\Classes\*\shell\MinPackOpen",
            "Open with MinPack",
            format!("\"{exe_str}\" \"%1\""),
        ),
        (
            r"Software\Classes\*\shell\MinPackSmartExtract",
            "MinPack: Smart Extract Here",
            format!("\"{mpk_str}\" x \"%1\" --mode smart"),
        ),
        (
            r"Software\Classes\Directory\shell\MinPackCompressZip",
            "MinPack: Compress to .zip (Multi-Core)",
            format!("\"{mpk_str}\" a \"%1.zip\" \"%1\" --format zip-zstd"),
        ),
        (
            r"Software\Classes\Directory\shell\MinPackCompressZst",
            "MinPack: Compress to .tar.zst (Multi-Core)",
            format!("\"{mpk_str}\" a \"%1.tar.zst\" \"%1\" --format tar.zst"),
        ),
    ];
    for (subkey, label, cmd) in verbs {
        if let Ok((vk, _)) = hkcu.create_subkey(subkey) {
            let _ = vk.set_value("", label);
            let _ = vk.set_value("Icon", &exe_str);
            if let Ok((ck, _)) = vk.create_subkey("command") {
                let _ = ck.set_value("", cmd);
            }
        }
    }
}

#[cfg(windows)]
fn unregister_context_menu() {
    use winreg::RegKey;
    use winreg::enums::*;
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    for key in [
        r"Software\Classes\*\shell\MinPackOpen",
        r"Software\Classes\*\shell\MinPackSmartExtract",
        r"Software\Classes\Directory\shell\MinPackCompressZip",
        r"Software\Classes\Directory\shell\MinPackCompressZst",
    ] {
        let _ = hkcu.delete_subkey_all(key);
    }
}

#[cfg(windows)]
fn unregister_windows_integration(target: &Path) {
    use winreg::RegKey;
    use winreg::enums::*;

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let _ = hkcu.delete_subkey_all(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\MinPack");
    unregister_context_menu();

    if let Ok((env_key, _)) = hkcu.create_subkey("Environment") {
        let cur_path: String = env_key.get_value("Path").unwrap_or_default();
        let cleaned = remove_from_user_path(&cur_path, &target.display().to_string());
        if cleaned != cur_path {
            let _ = env_key.set_value("Path", &cleaned);
            broadcast_env_change();
        }
    }
}

#[cfg(windows)]
fn remove_shortcuts() {
    if let Ok(appdata) = std::env::var("APPDATA") {
        let lnk = PathBuf::from(appdata)
            .join(r"Microsoft\Windows\Start Menu\Programs\MinPack.lnk");
        let _ = fs::remove_file(lnk);
    }
    if let Some(desktop) = desktop_dir() {
        let _ = fs::remove_file(desktop.join("MinPack.lnk"));
    }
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
fn schedule_delete_on_reboot(path: &Path) {
    use windows::Win32::Storage::FileSystem::{MOVEFILE_DELAY_UNTIL_REBOOT, MoveFileExW};
    use windows::core::PCWSTR;
    let w = to_wide(&path.display().to_string());
    unsafe {
        let _ = MoveFileExW(PCWSTR(w.as_ptr()), PCWSTR::null(), MOVEFILE_DELAY_UNTIL_REBOOT);
    }
}

#[cfg(windows)]
fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
fn create_shortcut_com(lnk_path: &Path, target_exe: &Path, work_dir: &Path) -> Result<(), String> {
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize, IPersistFile,
    };
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    use windows::core::{Interface, PCWSTR};

    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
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
        CoUninitialize();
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
    let flags = MB_OK | if is_error { MB_ICONERROR } else { MB_ICONINFORMATION };
    unsafe {
        MessageBoxW(None, PCWSTR(text_w.as_ptr()), PCWSTR(title_w.as_ptr()), flags);
    }
}

#[cfg(not(windows))]
pub fn show_message_box(_title: &str, _text: &str, _is_error: bool) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_silent_and_auto_update_flags() {
        let args = parse_args_from([
            "--silent",
            "--wait-pid",
            "4321",
            "--target-dir",
            r"C:\Apps\MinPack",
            "--relaunch",
            "--updated-from",
            "0.2.0",
        ]);
        assert!(args.silent);
        assert!(args.relaunch);
        assert!(!args.uninstall);
        assert_eq!(args.wait_pid, Some(4321));
        assert_eq!(args.target_dir, PathBuf::from(r"C:\Apps\MinPack"));
        assert!(args.target_dir_explicit);
        assert_eq!(args.updated_from.as_deref(), Some("0.2.0"));
    }

    #[test]
    fn parses_uninstall_and_worker_flags() {
        let u = parse_args_from(["--uninstall", "--remove-data"]);
        assert!(u.uninstall);
        assert!(u.remove_data);
        assert!(!u.silent);

        let w = parse_args_from(["--uninstall-worker", "--wait-pid", "99"]);
        assert!(w.uninstall_worker);
        assert!(w.silent);
        assert_eq!(w.wait_pid, Some(99));
    }

    #[test]
    fn parses_marker_and_classifies_upgrade_vs_repair() {
        assert_eq!(parse_marker_version("version=0.2.0\n"), Some("0.2.0".into()));
        assert_eq!(parse_marker_version("  version=0.2.1  "), Some("0.2.1".into()));
        assert_eq!(parse_marker_version("empty"), None);

        let ex = ExistingInstall {
            version: "0.2.0".into(),
            install_dir: PathBuf::from(r"C:\Users\Me\AppData\Local\Programs\MinPack"),
        };
        assert_eq!(
            classify_install_action(Some(&ex), "0.2.1"),
            InstallAction::Upgrade {
                from: "0.2.0".into()
            }
        );
        assert_eq!(
            classify_install_action(Some(&ex), "0.2.0"),
            InstallAction::Repair {
                current: "0.2.0".into()
            }
        );
        assert_eq!(classify_install_action(None, "0.2.1"), InstallAction::Fresh);
    }

    #[test]
    fn merges_and_cleans_user_path_without_duplicates() {
        let p = r"C:\Windows\System32;C:\Users\Me\Tools";
        let target = r"C:\Users\Me\AppData\Local\Programs\MinPack";
        let merged = merge_user_path(p, target);
        assert_eq!(merged, format!("{p};{target}"));
        // Case-insensitive & trailing backslash dedup
        let dedup = merge_user_path(&merged, r"c:\users\me\appdata\local\programs\minpack\");
        assert_eq!(dedup, merged);
        // Clean removal
        let cleaned = remove_from_user_path(&merged, target);
        assert_eq!(cleaned, p);
    }

    #[test]
    fn formats_bytes_and_speeds_cleanly() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(18 * 1024 * 1024 + 200_000), "18.2 MB");
        assert_eq!(format_bytes(142 * 1024 * 1024 * 1024), "142.0 GB");
        assert_eq!(format_speed(184.0 * 1024.0 * 1024.0), "184 MB/s");
    }
}
