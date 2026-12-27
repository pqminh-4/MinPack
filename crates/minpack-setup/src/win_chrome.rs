//! Windows 11 Native DWM Rounded Corners, Dark Mode Polarity & `WM_STYLECHANGING`
//! Frameless Guard for `minpack-setup`.
//!
//! Because `minpack-setup` renders via `tiny-skia` CPU + `softbuffer` GDI BitBlt,
//! `apply_frameless_chrome` enables Windows 11 native `DWMWCP_ROUND` rounded corners,
//! `DWMWA_USE_IMMERSIVE_DARK_MODE`, and strips `WS_SYSMENU` via `WM_STYLECHANGING`
//! while keeping crisp opaque Sequoia Dark / Warm Porcelain rendering.

use iced::{Task, window};

pub fn apply_frameless_chrome<M: Send + 'static>(is_dark: bool, on_done: fn() -> M) -> Task<M> {
    window::latest().then(move |maybe_id| match maybe_id {
        Some(id) => window::run(id, move |win| {
            apply_to_window(win, is_dark);
            on_done()
        }),
        None => Task::none(),
    })
}

#[cfg(target_os = "windows")]
const SETUP_FRAMELESS_SUBCLASS_ID: usize = 0x4D50_5355; // "MPSU"

#[cfg(target_os = "windows")]
const WS_SYSMENU_BITS: u32 = 0x0008_0000;

#[cfg(target_os = "windows")]
unsafe extern "system" fn setup_frameless_style_guard(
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
        ss.styleNew &= !WS_SYSMENU_BITS;
    } else if msg == WM_NCDESTROY {
        unsafe {
            let _ = RemoveWindowSubclass(hwnd, Some(setup_frameless_style_guard), uid_subclass);
        }
    }

    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

#[cfg(target_os = "windows")]
fn apply_to_window(win: &dyn iced::window::Window, is_dark: bool) {
    use raw_window_handle::RawWindowHandle;
    use std::ffi::c_void;
    use windows::Win32::Foundation::{BOOL, HWND};
    use windows::Win32::Graphics::Dwm::{
        DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
        DwmSetWindowAttribute,
    };
    use windows::Win32::UI::Shell::SetWindowSubclass;
    use windows::Win32::UI::WindowsAndMessaging::{
        GWL_STYLE, GetWindowLongPtrW, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
        SWP_NOZORDER, SetWindowLongPtrW, SetWindowPos,
    };

    let build = minpack_shared::windows_build_number();
    let win11 = build >= 22000;

    if let Ok(handle) = win.window_handle()
        && let RawWindowHandle::Win32(h) = handle.as_raw()
    {
        let hwnd = HWND(h.hwnd.get() as *mut c_void);
        unsafe {
            let _ = SetWindowSubclass(
                hwnd,
                Some(setup_frameless_style_guard),
                SETUP_FRAMELESS_SUBCLASS_ID,
                0,
            );
            let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
            if (style as u32 & WS_SYSMENU_BITS) != 0 {
                SetWindowLongPtrW(hwnd, GWL_STYLE, (style as u32 & !WS_SYSMENU_BITS) as isize);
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

            if build >= 19041 {
                let dark_val = BOOL(if is_dark { 1 } else { 0 });
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_USE_IMMERSIVE_DARK_MODE,
                    &dark_val as *const _ as *const c_void,
                    std::mem::size_of::<BOOL>() as u32,
                );
            }
            if win11 {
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
}

#[cfg(not(target_os = "windows"))]
fn apply_to_window(_win: &dyn iced::window::Window, _is_dark: bool) {}
