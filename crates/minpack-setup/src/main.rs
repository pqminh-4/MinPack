#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! Pure-Rust 1-File Windows Installer & Silent Auto-Updater (`MinPack_X.Y.Z_x64-setup.exe`).
//! - 100% native Win32 API (`WaitForSingleObject`, `MessageBoxW`, COM `IShellLinkW`, Registry)
//! - Zero `powershell.exe` / Zero hidden script spawns / Zero UAC / Zero NSIS / Zero WebView2
//! - Supports interactive double-click install, `--silent --wait-pid <PID> --relaunch`, and `--uninstall`.

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

const EMBEDDED_PAYLOAD: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/payload.tar.zst"));
const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
const INSTALLED_MARKER: &str = ".minpack-installed";

struct SetupArgs {
    silent: bool,
    relaunch: bool,
    uninstall: bool,
    wait_pid: Option<u32>,
    target_dir: PathBuf,
    updated_from: Option<String>,
}

fn default_install_dir() -> PathBuf {
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        PathBuf::from(local).join("Programs").join("MinPack")
    } else {
        PathBuf::from("MinPack")
    }
}

fn parse_args() -> SetupArgs {
    let mut args = SetupArgs {
        silent: false,
        relaunch: false,
        uninstall: false,
        wait_pid: None,
        target_dir: default_install_dir(),
        updated_from: None,
    };

    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--silent" | "/S" | "/silent" => args.silent = true,
            "--relaunch" => args.relaunch = true,
            "--uninstall" => args.uninstall = true,
            "--wait-pid" => {
                if let Some(v) = it.next() {
                    args.wait_pid = v.parse::<u32>().ok();
                }
            }
            "--target-dir" => {
                if let Some(v) = it.next() {
                    args.target_dir = PathBuf::from(v);
                }
            }
            "--updated-from" => {
                args.updated_from = it.next();
            }
            _ => {}
        }
    }
    args
}

fn main() {
    let args = parse_args();
    if let Some(pid) = args.wait_pid {
        wait_for_pid_exit(pid, 15_000);
    }

    let result = if args.uninstall {
        run_uninstall(&args.target_dir)
    } else {
        run_install(&args)
    };

    match result {
        Ok(()) => {
            if !args.uninstall && (args.relaunch || !args.silent) {
                let exe = args.target_dir.join("MinPack.exe");
                if exe.exists() {
                    let mut cmd = Command::new(&exe);
                    if let Some(ref prev) = args.updated_from {
                        cmd.arg("--updated-from").arg(prev);
                    }
                    let _ = cmd.spawn();
                }
            }
            if !args.silent {
                let msg = if args.uninstall {
                    "Đã gỡ cài đặt MinPack thành công."
                } else {
                    "Đã cài đặt MinPack (Native Iced 0.14 • 0% WebView2) thành công!\n\nỨng dụng đã sẵn sàng trong Start Menu và Menu chuột phải Windows."
                };
                show_message_box("MinPack Setup", msg, false);
            }
        }
        Err(err) => {
            if !args.silent {
                show_message_box(
                    "MinPack Setup — Lỗi",
                    &format!("Không thể hoàn tất cài đặt:\n{err}"),
                    true,
                );
            }
            std::process::exit(1);
        }
    }
}

fn run_install(args: &SetupArgs) -> Result<(), String> {
    let target = &args.target_dir;
    std::fs::create_dir_all(target).map_err(|e| format!("Tạo thư mục cài đặt lỗi: {e}"))?;

    let staging = std::env::temp_dir().join(format!("minpack_setup_stage_{}", std::process::id()));
    if staging.exists() {
        let _ = std::fs::remove_dir_all(&staging);
    }
    std::fs::create_dir_all(&staging).map_err(|e| e.to_string())?;

    let decoder =
        zstd::stream::Decoder::new(Cursor::new(EMBEDDED_PAYLOAD)).map_err(|e| e.to_string())?;
    let mut archive = tar::Archive::new(decoder);
    archive
        .unpack(&staging)
        .map_err(|e| format!("Giải nén gói cài đặt lỗi: {e}"))?;

    swap_directory(&staging, target)?;
    let _ = std::fs::remove_dir_all(&staging);

    if let Ok(self_exe) = std::env::current_exe() {
        let uninst = target.join("Uninstall-MinPack.exe");
        if self_exe != uninst {
            let _ = std::fs::copy(&self_exe, &uninst);
        }
    }

    let _ = std::fs::write(target.join(INSTALLED_MARKER), format!("version={APP_VERSION}\n"));

    #[cfg(windows)]
    {
        let _ = register_windows_integration(target);
    }

    Ok(())
}

fn swap_directory(src: &Path, dst: &Path) -> Result<(), String> {
    for entry in std::fs::read_dir(src).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let s = entry.path();
        let name = entry.file_name();
        let d = dst.join(&name);

        if s.is_dir() {
            std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
            swap_directory(&s, &d)?;
            continue;
        }

        if d.exists() {
            let old = dst.join(format!("{}.old", name.to_string_lossy()));
            if old.exists() {
                let _ = std::fs::remove_file(&old);
            }
            let mut moved = false;
            for _ in 0..10 {
                if std::fs::rename(&d, &old).is_ok() {
                    moved = true;
                    break;
                }
                std::thread::sleep(Duration::from_millis(150));
            }
            if !moved {
                return Err(format!("Tệp đang bị khóa bởi tiến trình khác: {}", d.display()));
            }
            std::fs::copy(&s, &d).map_err(|e| format!("Sao chép {} lỗi: {e}", d.display()))?;
            let _ = std::fs::remove_file(&old);
        } else {
            std::fs::copy(&s, &d).map_err(|e| format!("Sao chép {} lỗi: {e}", d.display()))?;
        }
    }
    Ok(())
}

fn run_uninstall(target: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        use winreg::RegKey;
        use winreg::enums::*;
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let _ = hkcu.delete_subkey_all(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\MinPack");
        if let Ok(appdata) = std::env::var("APPDATA") {
            let lnk = PathBuf::from(appdata)
                .join(r"Microsoft\Windows\Start Menu\Programs\MinPack.lnk");
            let _ = std::fs::remove_file(lnk);
        }
        // Remove HKCU Explorer Context Menu keys directly via Registry (zero subprocess!)
        for key in [
            r"Software\Classes\*\shell\MinPackOpen",
            r"Software\Classes\*\shell\MinPackSmartExtract",
            r"Software\Classes\Directory\shell\MinPackCompressZip",
            r"Software\Classes\Directory\shell\MinPackCompressZst",
        ] {
            let _ = hkcu.delete_subkey_all(key);
        }
    }

    if target.exists() {
        for entry in std::fs::read_dir(target).into_iter().flatten().flatten() {
            let p = entry.path();
            if p.is_dir() {
                let _ = std::fs::remove_dir_all(&p);
            } else {
                let _ = std::fs::remove_file(&p);
            }
        }
    }
    Ok(())
}

#[cfg(windows)]
fn register_windows_integration(target: &Path) -> Result<(), String> {
    use winreg::RegKey;
    use winreg::enums::*;

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (key, _) = hkcu
        .create_subkey(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\MinPack")
        .map_err(|e| e.to_string())?;

    let exe = target.join("MinPack.exe");
    let mpk = target.join("mpk.exe");
    let uninst = target.join("Uninstall-MinPack.exe");
    let exe_str = exe.display().to_string();
    let mpk_str = mpk.display().to_string();

    let _ = key.set_value("DisplayName", &"MinPack");
    let _ = key.set_value("DisplayVersion", &APP_VERSION);
    let _ = key.set_value("Publisher", &"MinPack Contributors");
    let _ = key.set_value("InstallLocation", &target.display().to_string());
    let _ = key.set_value("DisplayIcon", &exe_str);
    let _ = key.set_value(
        "UninstallString",
        &format!("\"{}\" --uninstall", uninst.display()),
    );
    let _ = key.set_value("NoModify", &1u32);
    let _ = key.set_value("NoRepair", &1u32);

    // Add target dir to per-user PATH if not present
    if let Ok((env_key, _)) = hkcu.create_subkey("Environment") {
        let cur_path: String = env_key.get_value("Path").unwrap_or_default();
        let target_str = target.display().to_string();
        let already = cur_path
            .split(';')
            .any(|seg| seg.trim().eq_ignore_ascii_case(&target_str));
        if !already {
            let new_path = if cur_path.trim().is_empty() {
                target_str
            } else {
                format!("{};{target_str}", cur_path.trim_end_matches(';'))
            };
            let _ = env_key.set_value("Path", &new_path);
        }
    }

    // Register HKCU Explorer context menu directly via Win32 Registry (zero subprocess!)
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

    // Create Start Menu shortcut via pure native COM IShellLinkW (zero powershell.exe!)
    if let Ok(appdata) = std::env::var("APPDATA") {
        let lnk = PathBuf::from(appdata)
            .join(r"Microsoft\Windows\Start Menu\Programs\MinPack.lnk");
        let _ = create_shortcut_com(&lnk, &exe, target);
    }

    Ok(())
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
            link.SetPath(PCWSTR(exe_w.as_ptr())).map_err(|e| e.to_string())?;
            link.SetWorkingDirectory(PCWSTR(dir_w.as_ptr())).map_err(|e| e.to_string())?;
            link.SetDescription(PCWSTR(desc_w.as_ptr())).map_err(|e| e.to_string())?;
            link.SetIconLocation(PCWSTR(exe_w.as_ptr()), 0).map_err(|e| e.to_string())?;

            let pf: IPersistFile = link.cast().map_err(|e| e.to_string())?;
            let lnk_w = to_wide(&lnk_path.display().to_string());
            pf.Save(PCWSTR(lnk_w.as_ptr()), true).map_err(|e| e.to_string())?;
            Ok(())
        })();
        CoUninitialize();
        res
    }
}

#[cfg(windows)]
fn wait_for_pid_exit(pid: u32, timeout_ms: u32) {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};

    unsafe {
        if let Ok(handle) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            let _ = WaitForSingleObject(handle, timeout_ms);
            let _ = CloseHandle(handle);
            std::thread::sleep(Duration::from_millis(250));
        }
    }
}

#[cfg(not(windows))]
fn wait_for_pid_exit(_pid: u32, _timeout_ms: u32) {}

#[cfg(windows)]
fn show_message_box(title: &str, text: &str, is_error: bool) {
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
fn show_message_box(_title: &str, _text: &str, _is_error: bool) {}
