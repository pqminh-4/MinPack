//! Native Windows Explorer File Transfer (`CF_HDROP` Clipboard Copy + dedicated STA thread).
//!
//! Because button clicks release the mouse button before extraction finishes, calling `DoDragDrop`
//! post-release fails or cancels immediately. Staging extracted files in a per-session directory
//! and placing a standard Windows `CF_HDROP` drop list onto the clipboard (on a dedicated STA
//! thread) lets users immediately press `Ctrl+V` in any File Explorer window or Desktop reliably,
//! with stale staging directories cleaned automatically on next startup.

use std::path::PathBuf;

/// Encodes file paths into the UTF-16 double-NUL terminated list required by Windows `DROPFILES`
/// (`CF_HDROP`), stripping `\\?\` extended path prefixes so Explorer accepts them cleanly.
pub fn encode_hdrop_wide_buffer(paths: &[PathBuf]) -> Vec<u16> {
    let mut wide_list: Vec<u16> = Vec::new();
    for p in paths {
        let s = p.to_string_lossy();
        let clean = if let Some(unc) = s.strip_prefix(r"\\?\UNC\") {
            format!(r"\\{unc}")
        } else {
            s.strip_prefix(r"\\?\").unwrap_or(&s).to_string()
        };
        wide_list.extend(clean.encode_utf16());
        wide_list.push(0);
    }
    wide_list.push(0); // double NUL terminator
    wide_list
}

/// Copies `staged_files` onto the Windows Clipboard as a native `CF_HDROP` file list so users
/// can press `Ctrl+V` directly inside File Explorer or Desktop. Runs on a dedicated STA thread.
pub fn copy_files_to_clipboard_hdrop(staged_files: Vec<PathBuf>) -> Result<bool, String> {
    if staged_files.is_empty() {
        return Ok(false);
    }

    #[cfg(not(windows))]
    {
        let _ = staged_files;
        return Err(
            "Explorer CF_HDROP clipboard transfer is only supported on Windows".to_string(),
        );
    }

    #[cfg(windows)]
    {
        // Always spawn a dedicated STA thread (never initialize OLE/clipboard on a tokio worker!)
        std::thread::spawn(move || win_hdrop::set_clipboard_hdrop(&staged_files))
            .join()
            .map_err(|_| "Explorer clipboard worker thread panicked".to_string())?
    }
}

#[cfg(windows)]
mod win_hdrop {
    use super::encode_hdrop_wide_buffer;
    use std::path::PathBuf;
    use windows::Win32::Foundation::{
        BOOL, E_OUTOFMEMORY, GlobalFree, HANDLE, HGLOBAL, HWND, POINT,
    };
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::Memory::{
        GMEM_MOVEABLE, GMEM_ZEROINIT, GlobalAlloc, GlobalLock, GlobalUnlock,
    };
    use windows::Win32::System::Ole::CF_HDROP;
    use windows::Win32::UI::Shell::DROPFILES;
    use windows_core::{Error as WinError, Result as WinResult};

    fn build_hdrop_global(paths: &[PathBuf]) -> WinResult<HGLOBAL> {
        let wide_list = encode_hdrop_wide_buffer(paths);
        let header_size = std::mem::size_of::<DROPFILES>();
        let total_bytes = header_size + wide_list.len() * std::mem::size_of::<u16>();

        let hmem = unsafe { GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, total_bytes) }
            .map_err(|_| WinError::from(E_OUTOFMEMORY))?;
        let ptr = unsafe { GlobalLock(hmem) } as *mut u8;
        if ptr.is_null() {
            unsafe {
                let _ = GlobalFree(hmem);
            }
            return Err(E_OUTOFMEMORY.into());
        }
        unsafe {
            let header = DROPFILES {
                pFiles: header_size as u32,
                pt: POINT { x: 0, y: 0 },
                fNC: BOOL(0),
                fWide: BOOL(1),
            };
            std::ptr::write_unaligned(ptr as *mut DROPFILES, header);
            std::ptr::copy_nonoverlapping(
                wide_list.as_ptr() as *const u8,
                ptr.add(header_size),
                wide_list.len() * std::mem::size_of::<u16>(),
            );
            let _ = GlobalUnlock(hmem);
        }
        Ok(hmem)
    }

    pub fn set_clipboard_hdrop(paths: &[PathBuf]) -> Result<bool, String> {
        let hmem = build_hdrop_global(paths).map_err(|e| format!("GlobalAlloc failed: {e}"))?;

        let mut opened = false;
        for _ in 0..5 {
            if unsafe { OpenClipboard(HWND(std::ptr::null_mut())) }.is_ok() {
                opened = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        if !opened {
            unsafe {
                let _ = GlobalFree(hmem);
            }
            return Err("Could not open Windows Clipboard (busy)".to_string());
        }

        let res = unsafe {
            let _ = EmptyClipboard();
            let set_res = SetClipboardData(CF_HDROP.0 as u32, HANDLE(hmem.0));
            let _ = CloseClipboard();
            set_res
        };

        match res {
            Ok(_) => Ok(true),
            Err(e) => {
                unsafe {
                    let _ = GlobalFree(hmem);
                }
                Err(format!("SetClipboardData(CF_HDROP) failed: {e}"))
            }
        }
    }
}
