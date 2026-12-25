//! Safe Update Application & Crash-Resilient Atomic Portable Swap (Zero PowerShell,
//! Private Per-User Staging, Pre-Execution Dual-Hash Re-Verification, Unique `.minpack-upd-*.old`
//! Backups, Rollback, and Native Win32 `WaitForSingleObject`).

use crate::error::{UpdateError, UpdateResult};
use crate::manifest::{INSTALLED_MARKER_FILE, SelectedArtifact};
use crate::verify::verify_file_integrity;
use minpack_core::{
    CancelToken, EncodingChoice, ExtractOptions, NoopProgress, OpenedArchive, SmartExtractMode,
};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Unique marker embedded in MinPack's own update backup filenames so startup cleanup
/// NEVER touches unrelated user `*.old` or `*.bak` files!
pub use minpack_shared::UPDATE_BACKUP_MARKER;

/// Private per-user staging root under `%LOCALAPPDATA%\MinPack\UpdateStage` (mitigates `%TEMP%` TOCTOU).
pub fn update_staging_root() -> PathBuf {
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        PathBuf::from(local).join("MinPack").join("UpdateStage")
    } else {
        std::env::temp_dir().join("MinPackUpdateStage")
    }
}

pub fn create_private_staging_dir(tag: &str) -> UpdateResult<PathBuf> {
    let root = update_staging_root();
    std::fs::create_dir_all(&root)?;
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = root.join(format!("{tag}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// Re-verifies downloaded artifact integrity (SHA-256 + BLAKE3 + exact size) immediately before
/// launching the typed applier, preventing TOCTOU tampering between download and execution.
pub fn launch_update_apply(
    downloaded_artifact: &Path,
    selected: &SelectedArtifact,
    current_exe: &Path,
    current_version: &str,
    relaunch_gui: bool,
) -> UpdateResult<()> {
    // Defense-in-depth TOCTOU check immediately before execution / extraction!
    let info = selected.info();
    verify_file_integrity(
        downloaded_artifact,
        &info.sha256,
        &info.blake3,
        info.size_bytes,
    )?;

    let pid = std::process::id();
    let target_dir = current_exe
        .parent()
        .ok_or_else(|| UpdateError::ApplyFailed("Cannot determine executable directory".into()))?;

    match selected {
        SelectedArtifact::SetupExe(_) => {
            let mut cmd = Command::new(downloaded_artifact);
            cmd.arg("--silent")
                .arg("--wait-pid")
                .arg(pid.to_string())
                .arg("--target-dir")
                .arg(target_dir)
                .arg("--updated-from")
                .arg(current_version);
            if relaunch_gui {
                cmd.arg("--relaunch");
            }
            cmd.spawn().map_err(|e| {
                UpdateError::ApplyFailed(format!("Failed to launch setup installer: {e}"))
            })?;
            Ok(())
        }
        SelectedArtifact::PortableZip(_) => {
            let staging = create_private_staging_dir("suite")?;
            let unpacked = staging.join("unpacked");
            std::fs::create_dir_all(&unpacked)?;

            let opened = OpenedArchive::open(downloaded_artifact, None, None, EncodingChoice::Auto)
                .map_err(|e| UpdateError::ApplyFailed(format!("Failed to open update ZIP: {e}")))?;
            let opts = ExtractOptions {
                mode: SmartExtractMode::Direct,
                allow_high_ratio: true, // Signed Ed25519 official release payload
                ..Default::default()
            };
            opened
                .extract(
                    None,
                    &unpacked,
                    &opts,
                    "self-update",
                    &NoopProgress,
                    &CancelToken::new(),
                )
                .map_err(|e| {
                    UpdateError::ApplyFailed(format!("Failed to extract update ZIP: {e}"))
                })?;

            // Prefer newly extracted mpk.exe, then existing mpk.exe, then current_exe itself
            let current_is_cli = current_exe
                .file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|n| {
                    n.eq_ignore_ascii_case("mpk.exe") || n.eq_ignore_ascii_case("mpk")
                });
            let (swapper_src, use_gui_flag) = if unpacked.join("mpk.exe").exists() {
                (unpacked.join("mpk.exe"), false)
            } else if target_dir.join("mpk.exe").exists() {
                (target_dir.join("mpk.exe"), false)
            } else {
                (current_exe.to_path_buf(), !current_is_cli)
            };

            let swapper_tmp = staging.join("minpack_swapper.exe");
            std::fs::copy(&swapper_src, &swapper_tmp)?;

            let relaunch_name = if relaunch_gui {
                Some("MinPack.exe")
            } else {
                None
            };
            spawn_native_swapper(
                &swapper_tmp,
                use_gui_flag,
                pid,
                &unpacked,
                target_dir,
                current_version,
                relaunch_name,
            )
        }
        SelectedArtifact::SingleGuiExe(_) | SelectedArtifact::SingleCliExe(_) => {
            let staging = create_private_staging_dir("single")?;
            let single_dir = staging.join("payload");
            std::fs::create_dir_all(&single_dir)?;

            let exe_name =
                current_exe
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or(match selected {
                        SelectedArtifact::SingleCliExe(_) => "mpk.exe",
                        _ => "MinPack.exe",
                    });
            std::fs::copy(downloaded_artifact, single_dir.join(exe_name))?;

            // Pure-Rust detached self-swapper: copy current_exe to private staging and invoke
            // its built-in swapper command (ZERO powershell.exe, ZERO quoting/wildcard hazards!).
            let is_cli = matches!(selected, SelectedArtifact::SingleCliExe(_));
            let swapper_tmp = staging.join("minpack_swapper.exe");
            std::fs::copy(current_exe, &swapper_tmp)?;

            let relaunch_name = if relaunch_gui && !is_cli {
                Some(exe_name)
            } else {
                None
            };
            spawn_native_swapper(
                &swapper_tmp,
                !is_cli,
                pid,
                &single_dir,
                target_dir,
                current_version,
                relaunch_name,
            )
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_native_swapper(
    swapper_exe: &Path,
    use_gui_flag: bool,
    wait_pid: u32,
    source_dir: &Path,
    target_dir: &Path,
    updated_from: &str,
    relaunch_exe: Option<&str>,
) -> UpdateResult<()> {
    let mut cmd = Command::new(swapper_exe);
    if use_gui_flag {
        cmd.arg("--internal-apply-update");
    } else {
        cmd.arg("internal-apply-update");
    }
    cmd.arg("--wait-pid")
        .arg(wait_pid.to_string())
        .arg("--source")
        .arg(source_dir)
        .arg("--target")
        .arg(target_dir)
        .arg("--updated-from")
        .arg(updated_from);
    if let Some(exe) = relaunch_exe {
        cmd.arg("--relaunch-exe").arg(exe);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.spawn()
        .map_err(|e| UpdateError::ApplyFailed(format!("Failed to launch native swapper: {e}")))?;
    Ok(())
}

fn append_updater_log(line: &str) {
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let dir = PathBuf::from(local).join("MinPack");
        let _ = std::fs::create_dir_all(&dir);
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join("updater.log"))
        {
            use std::io::Write;
            let _ = writeln!(f, "[{}] {line}", chrono::Utc::now().to_rfc3339());
        }
    }
}

/// Executes the detached crash-safe directory swap with full rollback (files + newly created dirs)
/// and unique `.minpack-upd-*.old` backup naming for Explorer-locked DLLs.
pub fn execute_portable_swap(
    wait_pid: Option<u32>,
    source_dir: &Path,
    target_dir: &Path,
    relaunch_exe: Option<&str>,
    updated_from: Option<&str>,
) -> UpdateResult<()> {
    if let Some(pid) = wait_pid
        && !wait_for_pid_exit(pid, Duration::from_secs(15))
    {
        let msg = format!("Timed out waiting for process {pid} to exit before portable swap");
        append_updater_log(&msg);
        return Err(UpdateError::ApplyFailed(msg));
    }

    if let Err(err) =
        minpack_shared::swap_directory_with_rollback(source_dir, target_dir, &mut |_| {})
    {
        append_updater_log(&format!("Portable swap failed (rolled back): {err}"));
        return Err(UpdateError::ApplyFailed(err.to_string()));
    }

    if let Some(exe_name) = relaunch_exe {
        let exe_path = target_dir.join(exe_name);
        if exe_path.exists() {
            let mut cmd = Command::new(&exe_path);
            if let Some(prev) = updated_from {
                cmd.arg("--updated-from").arg(prev);
            }
            let _ = cmd.spawn();
        }
    }

    Ok(())
}

/// Safely cleans ONLY MinPack's own `.minpack-upd-*.old` backup files (never deleting
/// unrelated user `*.old` / `*.bak` files in Downloads/Desktop!) and old staging directories.
/// Accepts either the install directory or the running executable path (normalizing files to parent).
pub fn cleanup_old_update_files(app_dir_or_exe: &Path) {
    let app_dir = if app_dir_or_exe.is_file() {
        app_dir_or_exe.parent().unwrap_or(app_dir_or_exe)
    } else {
        app_dir_or_exe
    };
    let is_minpack_owned_dir = app_dir.join(INSTALLED_MARKER_FILE).exists()
        || (app_dir.join("MinPack.exe").exists() && app_dir.join("mpk.exe").exists());
    clean_marked_backups_in_dir(app_dir, is_minpack_owned_dir, 0);

    // Clean stale staging folders older than 30 seconds so we never race an exiting swapper
    let staging_root = update_staging_root();
    if let Ok(entries) = std::fs::read_dir(&staging_root) {
        let now = SystemTime::now();
        for entry in entries.flatten() {
            let p = entry.path();
            let old_enough = entry
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| now.duration_since(t).ok())
                .is_some_and(|age| age >= Duration::from_secs(30));
            if old_enough {
                if p.is_dir() {
                    let _ = std::fs::remove_dir_all(&p);
                } else {
                    let _ = std::fs::remove_file(&p);
                }
            }
        }
    }
}

fn clean_marked_backups_in_dir(dir: &Path, recurse: bool, depth: usize) {
    if depth > 4 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            if recurse {
                clean_marked_backups_in_dir(&p, true, depth + 1);
            }
            continue;
        }
        if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
            let lower = name.to_ascii_lowercase();
            if lower.contains(UPDATE_BACKUP_MARKER) && lower.ends_with(".old") {
                let _ = std::fs::remove_file(&p);
            }
        }
    }
}

/// Waits for `pid` to terminate using native Win32 `OpenProcess(SYNCHRONIZE) + WaitForSingleObject`
/// (zero `tasklist.exe` process spawns, fails closed on `WAIT_TIMEOUT`!).
#[cfg(windows)]
fn wait_for_pid_exit(pid: u32, timeout: Duration) -> bool {
    type Handle = *mut std::ffi::c_void;
    const SYNCHRONIZE: u32 = 0x0010_0000;
    const WAIT_TIMEOUT: u32 = 0x0000_0102;

    unsafe extern "system" {
        fn OpenProcess(desired_access: u32, inherit_handle: i32, process_id: u32) -> Handle;
        fn WaitForSingleObject(handle: Handle, millis: u32) -> u32;
        fn CloseHandle(handle: Handle) -> i32;
    }

    let exited = unsafe {
        let h = OpenProcess(SYNCHRONIZE, 0, pid);
        if !h.is_null() {
            let ms = timeout.as_millis().min(u32::MAX as u128) as u32;
            let rc = WaitForSingleObject(h, ms);
            let _ = CloseHandle(h);
            rc != WAIT_TIMEOUT
        } else {
            // Process already exited before handle open
            true
        }
    };
    if exited {
        // Brief grace delay for Windows kernel file-handle tear-down
        std::thread::sleep(Duration::from_millis(200));
    }
    exited
}

#[cfg(not(windows))]
fn wait_for_pid_exit(_pid: u32, _timeout: Duration) -> bool {
    std::thread::sleep(Duration::from_millis(300));
    true
}
