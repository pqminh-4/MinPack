//! Windows 11 Native Mica / Windows 10 Acrylic Backdrop Integration, DWM Dark Polarity,
//! and Win32 `WM_STYLECHANGING` Borderless Maximize Guard (`windows` 0.58 + `window-vibrancy`).

use iced::{Task, window};

/// Win32 `WS_SYSMENU` style bit (`0x0008_0000`).
pub const WS_SYSMENU_BITS: u32 = 0x0008_0000;

/// Unique subclass identifier (`"MPKF"`) for idempotent `SetWindowSubclass` installation.
pub const BORDERLESS_SUBCLASS_ID: usize = 0x4D50_4B46;

/// Strips `WS_SYSMENU` from a `GWL_STYLE` value so `winit 0.30`'s `WindowFlags::apply_diff`
/// cannot re-inject native caption buttons (`_ [] ×`) or flash a white titlebar strip on
/// maximize, restore, minimize, or Windows 11 Aero Snap on borderless windows.
#[inline]
pub const fn strip_borderless_sysmenu(style: u32) -> u32 {
    style & !WS_SYSMENU_BITS
}

/// Returns the Windows OS build number (22000+ = Windows 11).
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

/// Win32 window subclass proc that permanently strips `WS_SYSMENU` from `GWL_STYLE`
/// before Windows applies any style update (`WM_STYLECHANGING`), preventing ghost native
/// caption buttons and white titlebar flashes on borderless maximize / restore / Aero Snap.
#[cfg(target_os = "windows")]
unsafe extern "system" fn borderless_style_guard_proc(
    hwnd: windows::Win32::Foundation::HWND,
    msg: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
    uid_subclass: usize,
    _dw_ref_data: usize,
) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass};
    use windows::Win32::UI::WindowsAndMessaging::{
        GWL_STYLE, STYLESTRUCT, WM_NCDESTROY, WM_STYLECHANGING,
    };

    if msg == WM_STYLECHANGING && (wparam.0 as i32) == GWL_STYLE.0 && lparam.0 != 0 {
        let ss = unsafe { &mut *(lparam.0 as *mut STYLESTRUCT) };
        ss.styleNew = strip_borderless_sysmenu(ss.styleNew);
    } else if msg == WM_NCDESTROY {
        unsafe {
            let _ = RemoveWindowSubclass(hwnd, Some(borderless_style_guard_proc), uid_subclass);
        }
    }

    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

/// Installs the idempotent `WM_STYLECHANGING` borderless maximize guard on `hwnd` and
/// strips any currently active `WS_SYSMENU` bit with `SWP_FRAMECHANGED`.
#[cfg(target_os = "windows")]
pub fn install_borderless_maximize_guard(hwnd: windows::Win32::Foundation::HWND) -> bool {
    use windows::Win32::UI::Shell::SetWindowSubclass;
    use windows::Win32::UI::WindowsAndMessaging::{
        GWL_STYLE, GetWindowLongPtrW, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
        SWP_NOZORDER, SetWindowLongPtrW, SetWindowPos,
    };

    unsafe {
        let installed = SetWindowSubclass(
            hwnd,
            Some(borderless_style_guard_proc),
            BORDERLESS_SUBCLASS_ID,
            0,
        )
        .as_bool();

        let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        if (style as u32 & WS_SYSMENU_BITS) != 0 {
            let clean = strip_borderless_sysmenu(style as u32) as isize;
            SetWindowLongPtrW(hwnd, GWL_STYLE, clean);
            let _ = SetWindowPos(
                hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        installed
    }
}

/// Applies native Windows 11 Mica (or Windows 10 Acrylic fallback) + DWM Immersive Dark Mode
/// matching Dark/Light theme, and invokes `on_done(translucent)` so the UI adjusts `window_bg` alpha.
///
/// For natively decorated windows (`decorations: true`), `WS_SYSMENU` is preserved so standard
/// OS caption controls stay intact; for borderless windows (`decorations: false`), call
/// [`apply_native_backdrop_with_chrome`] with `borderless = true`.
pub fn apply_native_backdrop<M: Send + 'static>(is_dark: bool, on_done: fn(bool) -> M) -> Task<M> {
    apply_native_backdrop_with_chrome(is_dark, false, on_done)
}

/// Applies native backdrop + DWM attributes, optionally activating the Win32 `WM_STYLECHANGING`
/// borderless maximize guard when `borderless` is `true`.
pub fn apply_native_backdrop_with_chrome<M: Send + 'static>(
    is_dark: bool,
    borderless: bool,
    on_done: fn(bool) -> M,
) -> Task<M> {
    window::latest().then(move |maybe_id| match maybe_id {
        Some(id) => window::run(id, move |win| {
            #[cfg(target_os = "windows")]
            let translucent = apply_windows_effects(win, is_dark, borderless);
            #[cfg(not(target_os = "windows"))]
            let translucent = {
                let _ = (win, is_dark, borderless);
                false
            };
            on_done(translucent)
        }),
        None => Task::none(),
    })
}

#[cfg(target_os = "windows")]
fn apply_windows_effects(win: &dyn iced::window::Window, is_dark: bool, borderless: bool) -> bool {
    use raw_window_handle::RawWindowHandle;
    use std::ffi::c_void;
    use windows::Win32::Foundation::{BOOL, HWND};
    use windows::Win32::Graphics::Dwm::{
        DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
        DwmSetWindowAttribute,
    };

    let build = windows_build_number();

    if let Ok(handle) = win.window_handle()
        && let RawWindowHandle::Win32(h) = handle.as_raw()
    {
        let hwnd = HWND(h.hwnd.get() as *mut c_void);
        if borderless {
            let _ = install_borderless_maximize_guard(hwnd);
        }
        unsafe {
            if build >= 19041 {
                let dark_val = BOOL(if is_dark { 1 } else { 0 });
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_USE_IMMERSIVE_DARK_MODE,
                    &dark_val as *const _ as *const c_void,
                    std::mem::size_of::<BOOL>() as u32,
                );
            }
            if build >= 22000 && borderless {
                let round = DWMWCP_ROUND;
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_WINDOW_CORNER_PREFERENCE,
                    &round as *const _ as *const c_void,
                    std::mem::size_of_val(&round) as u32,
                );
            }
        }
    }

    if build >= 22000 {
        // Windows 11: Native Mica with Dark/Light tint
        window_vibrancy::apply_mica(win, Some(is_dark)).is_ok()
    } else {
        // Windows 10 fallback: Acrylic tint (gracefully falls back to solid if unsupported)
        let tint = if is_dark {
            Some((20, 19, 18, 204))
        } else {
            Some((246, 244, 241, 214))
        };
        window_vibrancy::apply_acrylic(win, tint).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn borderless_style_guard_strips_only_ws_sysmenu() {
        const WS_OVERLAPPED_CAPTION_THICKFRAME: u32 = 0x00CF_0000;
        let sanitized = strip_borderless_sysmenu(WS_OVERLAPPED_CAPTION_THICKFRAME);
        assert_eq!(sanitized & WS_SYSMENU_BITS, 0);
        // Preserves caption/thickframe/min/max bits needed for Win11 DWM shadow & Aero Snap
        assert_eq!(
            sanitized,
            WS_OVERLAPPED_CAPTION_THICKFRAME & !WS_SYSMENU_BITS
        );
        // Idempotent when WS_SYSMENU is already cleared
        assert_eq!(strip_borderless_sysmenu(sanitized), sanitized);
    }
}
