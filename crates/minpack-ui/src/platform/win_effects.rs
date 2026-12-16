//! Windows 11 Native Mica / Windows 10 Acrylic Backdrop Integration via `window-vibrancy`
//! + Iced `window::run`, reporting whether true translucent compositing succeeded.

use iced::{Task, window};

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

/// Applies native Windows 11 Mica (or Windows 10 Acrylic fallback) matching Dark/Light theme,
/// and invokes `on_done(translucent)` so the UI adjusts `window_bg` alpha cleanly.
pub fn apply_native_backdrop<M: Send + 'static>(is_dark: bool, on_done: fn(bool) -> M) -> Task<M> {
    window::oldest().then(move |maybe_id| match maybe_id {
        Some(id) => window::run(id, move |win| {
            #[cfg(target_os = "windows")]
            let translucent = {
                let build = windows_build_number();
                if build >= 22000 {
                    // Windows 11: Native Mica with Dark/Light tint
                    window_vibrancy::apply_mica(win, Some(is_dark)).is_ok()
                } else {
                    // Windows 10 fallback: Acrylic tint (gracefully falls back to solid if unsupported)
                    let tint = if is_dark {
                        Some((12, 16, 26, 200))
                    } else {
                        Some((244, 246, 250, 210))
                    };
                    window_vibrancy::apply_acrylic(win, tint).is_ok()
                }
            };
            #[cfg(not(target_os = "windows"))]
            let translucent = {
                let _ = win;
                false
            };
            on_done(translucent)
        }),
        None => Task::none(),
    })
}
