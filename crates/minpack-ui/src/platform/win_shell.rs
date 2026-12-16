//! Safe Win32 `ShellExecuteW` URL and Folder launchers (ZERO `cmd.exe /C start` shell injection).

use std::path::Path;

/// Validates `url` strictly allows only `https://` (or `http://` when explicitly checked)
/// without control characters or whitespace, then opens it via native Win32 `ShellExecuteW`.
pub fn open_url_safe(url: &str) -> Result<(), String> {
    let trimmed = url.trim();
    if trimmed.is_empty()
        || trimmed.len() > 2048
        || trimmed.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err("Refusing to open malformed URL".to_string());
    }
    let lower = trimmed.to_ascii_lowercase();
    if !lower.starts_with("https://") {
        return Err("Only HTTPS URLs can be opened from MinPack".to_string());
    }

    #[cfg(windows)]
    {
        shell_execute_w("open", trimmed)
    }
    #[cfg(not(windows))]
    {
        let _ = trimmed;
        Err("URL opening is only implemented on Windows".to_string())
    }
}

/// Opens a local directory in Windows File Explorer via `ShellExecuteW` (never `cmd.exe`).
pub fn open_folder_in_explorer(dir: &Path) -> Result<(), String> {
    if !dir.exists() {
        return Err(format!("Folder does not exist: {}", dir.display()));
    }
    #[cfg(windows)]
    {
        shell_execute_w("explore", &dir.to_string_lossy())
    }
    #[cfg(not(windows))]
    {
        let _ = dir;
        Ok(())
    }
}

#[cfg(windows)]
fn shell_execute_w(verb: &str, target: &str) -> Result<(), String> {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows_core::PCWSTR;

    let verb_w: Vec<u16> = verb.encode_utf16().chain(std::iter::once(0)).collect();
    let target_w: Vec<u16> = target.encode_utf16().chain(std::iter::once(0)).collect();
    let hinst = unsafe {
        ShellExecuteW(
            HWND(std::ptr::null_mut()),
            PCWSTR(verb_w.as_ptr()),
            PCWSTR(target_w.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if (hinst.0 as isize) <= 32 {
        Err(format!("ShellExecuteW failed (code {})", hinst.0 as isize))
    } else {
        Ok(())
    }
}
