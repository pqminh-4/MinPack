//! Windows 11 Native Mica / Acrylic Backdrop Integration via `window-vibrancy` + Iced `window::run`.

use iced::Task;
use iced::window;

/// Applies native Windows 11 Mica Alt / Mica effect matching Dark or Light theme preset.
pub fn apply_native_backdrop<M: Send + 'static>(
    is_dark: bool,
    on_done: fn() -> M,
) -> Task<M> {
    window::oldest().then(move |maybe_id| match maybe_id {
        Some(id) => window::run(id, move |win| {
            #[cfg(target_os = "windows")]
            {
                let _ = window_vibrancy::apply_mica(win, Some(is_dark));
            }
            let _ = win;
            on_done()
        }),
        None => Task::none(),
    })
}
