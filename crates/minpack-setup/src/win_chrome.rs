//! Windows 11 Native DWM Rounded Corners + Mica/Acrylic Frameless Chrome.
//!
//! Automatically detects Windows 11 (build >= 22000) to activate native
//! `DWMWCP_ROUND` rounded corners + translucent Mica/Acrylic frosted backdrop,
//! while falling back cleanly to solid COSMIC Aurora Dark / Swiss Porcelain Light on Windows 10.

use iced::{Task, window};

pub fn apply_frameless_chrome<M: Send + 'static>(
    is_dark: bool,
    on_done: fn(bool) -> M,
) -> Task<M> {
    window::oldest().then(move |maybe_id| match maybe_id {
        Some(id) => window::run(id, move |win| {
            let translucent = apply_to_window(win, is_dark);
            on_done(translucent)
        }),
        None => Task::none(),
    })
}

#[cfg(target_os = "windows")]
fn apply_to_window(win: &dyn iced::window::Window, is_dark: bool) -> bool {
    use raw_window_handle::RawWindowHandle;
    use std::ffi::c_void;
    use windows::Win32::Foundation::{BOOL, HWND};
    use windows::Win32::Graphics::Dwm::{
        DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
        DwmSetWindowAttribute,
    };

    let win11 = crate::engine::is_windows_11();

    if let Ok(handle) = win.window_handle() {
        if let RawWindowHandle::Win32(h) = handle.as_raw() {
            let hwnd = HWND(h.hwnd.get() as *mut c_void);
            unsafe {
                let dark_val = BOOL(if is_dark { 1 } else { 0 });
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_USE_IMMERSIVE_DARK_MODE,
                    &dark_val as *const _ as *const c_void,
                    std::mem::size_of::<BOOL>() as u32,
                );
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

    if !win11 {
        return false;
    }

    // Prefer native Windows 11 Acrylic tint for rich translucent frameless glass,
    // falling back to Windows 11 Mica if Acrylic is unavailable.
    let tint = if is_dark {
        Some((11, 15, 24, 175))
    } else {
        Some((244, 246, 250, 200))
    };
    if window_vibrancy::apply_acrylic(win, tint).is_ok() {
        return true;
    }
    window_vibrancy::apply_mica(win, Some(is_dark)).is_ok()
}

#[cfg(not(target_os = "windows"))]
fn apply_to_window(_win: &dyn iced::window::Window, _is_dark: bool) -> bool {
    false
}
