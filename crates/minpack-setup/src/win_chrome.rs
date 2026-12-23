//! Windows 11 Native DWM Rounded Corners + Dark Mode Frameless Chrome.
//!
//! Because `minpack-setup` renders via `tiny-skia` CPU + `softbuffer` GDI BitBlt,
//! `apply_frameless_chrome` enables Windows 11 native `DWMWCP_ROUND` rounded corners and
//! `DWMWA_USE_IMMERSIVE_DARK_MODE` cleanly while keeping crisp opaque Aurora/Porcelain rendering.

use iced::{Task, window};

pub fn apply_frameless_chrome<M: Send + 'static>(is_dark: bool, on_done: fn() -> M) -> Task<M> {
    window::oldest().then(move |maybe_id| match maybe_id {
        Some(id) => window::run(id, move |win| {
            apply_to_window(win, is_dark);
            on_done()
        }),
        None => Task::none(),
    })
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

    let build = minpack_shared::windows_build_number();
    let win11 = build >= 22000;

    if let Ok(handle) = win.window_handle()
        && let RawWindowHandle::Win32(h) = handle.as_raw()
    {
        let hwnd = HWND(h.hwnd.get() as *mut c_void);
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
