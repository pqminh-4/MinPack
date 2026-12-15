//! Safe Update Application & Crash-Resilient Atomic Portable Swap (with Rollback & Locked DLL Rename).

use crate::error::{UpdateError, UpdateResult};
use crate::manifest::InstallMode;
use minpack_core::{CancelToken, EncodingChoice, ExtractOptions, NoopProgress, OpenedArchive, SmartExtractMode};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

pub fn update_staging_root() -> PathBuf {
    std::env::temp_dir().join("MinPackUpdate")
}

/// Launches the appropriate applier for the detected `InstallMode` and returns immediately
/// so the caller (`MinPack.exe` or `mpk.exe`) can exit cleanly before swap occurs.
pub fn launch_update_apply(
    downloaded_artifact: &Path,
    mode: InstallMode,
    current_exe: &Path,
    current_version: &str,
    relaunch_gui: bool,
) -> UpdateResult<()> {
    let pid = std::process::id();
    let target_dir = current_exe
        .parent()
        .ok_or_else(|| UpdateError::ApplyFailed("Cannot determine executable directory".into()))?;

    match mode {
        InstallMode::InstalledSetup => {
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
            cmd.spawn()
                .map_err(|e| UpdateError::ApplyFailed(format!("Failed to launch setup installer: {e}")))?;
            Ok(())
        }
        InstallMode::PortableSuite => {
            let staging = update_staging_root();
            let unpacked = staging.join("unpacked");
            if unpacked.exists() {
                let _ = std::fs::remove_dir_all(&unpacked);
            }
            std::fs::create_dir_all(&unpacked)?;

            // Extract verified portable ZIP using our own pure-Rust minpack-core!
            let opened = OpenedArchive::open(downloaded_artifact, None, None, EncodingChoice::Auto)
                .map_err(|e| UpdateError::ApplyFailed(format!("Failed to open update ZIP: {e}")))?;
            let opts = ExtractOptions {
                mode: SmartExtractMode::Direct,
                ..Default::default()
            };
            opened
                .extract(None, &unpacked, &opts, "self-update", &NoopProgress, &CancelToken::new())
                .map_err(|e| UpdateError::ApplyFailed(format!("Failed to extract update ZIP: {e}")))?;

            // Use the newly extracted mpk.exe (or existing mpk.exe copied to TEMP) as detached swapper
            let swapper_src = if unpacked.join("mpk.exe").exists() {
                unpacked.join("mpk.exe")
            } else {
                target_dir.join("mpk.exe")
            };
            let swapper_tmp = staging.join("mpk_swapper.exe");
            std::fs::copy(&swapper_src, &swapper_tmp)?;

            let mut cmd = Command::new(&swapper_tmp);
            cmd.arg("internal-apply-update")
                .arg("--wait-pid")
                .arg(pid.to_string())
                .arg("--source")
                .arg(&unpacked)
                .arg("--target")
                .arg(target_dir)
                .arg("--updated-from")
                .arg(current_version);
            if relaunch_gui {
                cmd.arg("--relaunch-exe").arg("MinPack.exe");
            }
            cmd.spawn()
                .map_err(|e| UpdateError::ApplyFailed(format!("Failed to launch portable swapper: {e}")))?;
            Ok(())
        }
        InstallMode::PortableSingleExe => {
            let staging = update_staging_root();
            let single_dir = staging.join("single_exe");
            if single_dir.exists() {
                let _ = std::fs::remove_dir_all(&single_dir);
            }
            std::fs::create_dir_all(&single_dir)?;
            let exe_name = current_exe
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("MinPack.exe");
            std::fs::copy(downloaded_artifact, single_dir.join(exe_name))?;

            // If mpk.exe exists alongside, use it; otherwise spawn PowerShell atomic swapper
            let mpk_local = target_dir.join("mpk.exe");
            if mpk_local.exists() {
                let swapper_tmp = staging.join("mpk_swapper.exe");
                std::fs::copy(&mpk_local, &swapper_tmp)?;
                let mut cmd = Command::new(&swapper_tmp);
                cmd.arg("internal-apply-update")
                    .arg("--wait-pid")
                    .arg(pid.to_string())
                    .arg("--source")
                    .arg(&single_dir)
                    .arg("--target")
                    .arg(target_dir)
                    .arg("--updated-from")
                    .arg(current_version);
                if relaunch_gui {
                    cmd.arg("--relaunch-exe").arg(exe_name);
                }
                cmd.spawn().map_err(|e| {
                    UpdateError::ApplyFailed(format!("Failed to launch single-exe swapper: {e}"))
                })?;
            } else {
                // Self-contained detached PowerShell swapper for standalone single-file MinPack.exe
                let target_exe = target_dir.join(exe_name);
                let new_exe = single_dir.join(exe_name);
                let ps_script = format!(
                    "try {{ Wait-Process -Id {pid} -Timeout 12 -ErrorAction SilentlyContinue }} catch {{}}; \
                     Start-Sleep -Milliseconds 350; \
                     $old = '{t}.old'; if (Test-Path $old) {{ Remove-Item -Force $old -ErrorAction SilentlyContinue }}; \
                     if (Test-Path '{t}') {{ Move-Item -Force '{t}' $old }}; \
                     Move-Item -Force '{n}' '{t}'; \
                     {relaunch}",
                    t = target_exe.display().to_string().replace('\'', "''"),
                    n = new_exe.display().to_string().replace('\'', "''"),
                    relaunch = if relaunch_gui {
                        format!(
                            "Start-Process -FilePath '{}' -ArgumentList '--updated-from','{}'",
                            target_exe.display().to_string().replace('\'', "''"),
                            current_version.replace('\'', "''")
                        )
                    } else {
                        String::new()
                    }
                );
                #[cfg(windows)]
                {
                    use std::os::windows::process::CommandExt;
                    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                    Command::new("powershell.exe")
                        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps_script])
                        .creation_flags(CREATE_NO_WINDOW)
                        .spawn()
                        .map_err(|e| {
                            UpdateError::ApplyFailed(format!("Failed to spawn PowerShell swapper: {e}"))
                        })?;
                }
                #[cfg(not(windows))]
                {
                    let _ = ps_script;
                }
            }
            Ok(())
        }
    }
}

/// Executes the detached crash-safe directory swap with automatic `.bak` rollback and `.old` rename for locked DLLs.
pub fn execute_portable_swap(
    wait_pid: Option<u32>,
    source_dir: &Path,
    target_dir: &Path,
    relaunch_exe: Option<&str>,
    updated_from: Option<&str>,
) -> UpdateResult<()> {
    if let Some(pid) = wait_pid {
        wait_for_pid_exit(pid, Duration::from_secs(12));
    }

    std::fs::create_dir_all(target_dir)?;
    let mut backups: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut newly_created: Vec<PathBuf> = Vec::new();

    let copy_result = copy_tree_with_backup(source_dir, target_dir, &mut backups, &mut newly_created);
    if let Err(err) = copy_result {
        // Automatic rollback!
        for created in newly_created.into_iter().rev() {
            let _ = std::fs::remove_file(created);
        }
        for (orig, bak) in backups.into_iter().rev() {
            let _ = std::fs::remove_file(&orig);
            let _ = std::fs::rename(&bak, &orig);
        }
        return Err(err);
    }

    // Best-effort cleanup of backup files (locked explorer DLL `.old` stays until next launch)
    for (_, bak) in backups {
        let _ = std::fs::remove_file(&bak);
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

fn copy_tree_with_backup(
    src_root: &Path,
    dst_root: &Path,
    backups: &mut Vec<(PathBuf, PathBuf)>,
    newly_created: &mut Vec<PathBuf>,
) -> UpdateResult<()> {
    for entry in std::fs::read_dir(src_root)? {
        let entry = entry?;
        let src_path = entry.path();
        let file_name = entry.file_name();
        let dst_path = dst_root.join(&file_name);

        if src_path.is_dir() {
            std::fs::create_dir_all(&dst_path)?;
            copy_tree_with_backup(&src_path, &dst_path, backups, newly_created)?;
            continue;
        }

        if dst_path.exists() {
            // Rename existing binary/DLL first (works on NTFS even when Explorer holds a DLL lock!)
            let bak_name = format!("{}.old", file_name.to_string_lossy());
            let bak_path = dst_root.join(&bak_name);
            if bak_path.exists() {
                let _ = std::fs::remove_file(&bak_path);
            }
            let mut renamed = false;
            for _ in 0..10 {
                if std::fs::rename(&dst_path, &bak_path).is_ok() {
                    renamed = true;
                    break;
                }
                std::thread::sleep(Duration::from_millis(150));
            }
            if !renamed {
                return Err(UpdateError::ApplyFailed(format!(
                    "Cannot replace locked file: {}",
                    dst_path.display()
                )));
            }
            backups.push((dst_path.clone(), bak_path));
        } else {
            newly_created.push(dst_path.clone());
        }

        std::fs::copy(&src_path, &dst_path)?;
    }
    Ok(())
}

/// Cleans leftover `.old` / `.bak` binaries and temporary staging folders on app startup.
pub fn cleanup_old_update_files(app_dir: &Path) {
    if let Ok(entries) = std::fs::read_dir(app_dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if let Some(ext) = p.extension().and_then(|e| e.to_str()) {
                if ext.eq_ignore_ascii_case("old") || ext.eq_ignore_ascii_case("bak") {
                    let _ = std::fs::remove_file(&p);
                }
            }
        }
    }
    let staging = update_staging_root();
    if staging.exists() {
        let _ = std::fs::remove_dir_all(&staging);
    }
}

fn wait_for_pid_exit(pid: u32, timeout: Duration) {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if !is_pid_running(pid) {
            // Brief grace delay for OS file handle flush
            std::thread::sleep(Duration::from_millis(250));
            return;
        }
        std::thread::sleep(Duration::from_millis(150));
    }
}

#[cfg(windows)]
fn is_pid_running(pid: u32) -> bool {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/NH"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).contains(&pid.to_string()))
        .unwrap_or(false)
}

#[cfg(not(windows))]
fn is_pid_running(_pid: u32) -> bool {
    false
}
