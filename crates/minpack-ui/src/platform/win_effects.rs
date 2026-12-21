//! Windows 11 Native DWM Acrylic / ClearGlass 0-Blur Backdrop Integration powered by
//! `minstudio_ui::backdrop` (MinDesign v3.1).

use iced::Task;
use minstudio_ui::{BackdropBlurMode, BackdropStatus, ThemeMode, apply_window_backdrop_with_blur};

/// Applies unified MinDesign v3.1 Windows 11 DWM Acrylic / ClearGlass / Safe Opaque Fallback.
pub fn apply_vision_backdrop<M: Send + 'static>(
    mode: ThemeMode,
    blur_mode: BackdropBlurMode,
    on_done: fn(BackdropStatus) -> M,
) -> Task<M> {
    apply_window_backdrop_with_blur(mode, blur_mode, on_done)
}
