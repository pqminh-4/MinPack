//! Dual Design System for MinPack Setup (*Sequoia Tactile Craft*):
//! - `SequoiaDark` (`#141312` Charcoal Bronze + Warm Terracotta `#CC6D44` + Bronze Slate `#6E7A8C`)
//! - `WarmPorcelain` (`#F6F4F1` Warm Porcelain + Deep Terracotta `#B55830` + Bronze Slate)
//!
//! Note: `Shadow` blur_radius is intentionally omitted to prevent `iced_tiny_skia` smear artifacts.

use iced::gradient;
use iced::widget::{button, checkbox, container, text_input};
use iced::{Background, Border, Color, Radians, Theme};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SetupTheme {
    #[default]
    SequoiaDark,
    WarmPorcelain,
}

impl SetupTheme {
    pub fn is_dark(self) -> bool {
        matches!(self, Self::SequoiaDark)
    }

    pub fn toggle(self) -> Self {
        match self {
            Self::SequoiaDark => Self::WarmPorcelain,
            Self::WarmPorcelain => Self::SequoiaDark,
        }
    }

    pub fn iced_theme(self) -> Theme {
        if self.is_dark() {
            Theme::Dark
        } else {
            Theme::Light
        }
    }

    pub fn palette(self) -> Palette {
        match self {
            Self::SequoiaDark => Palette {
                base_bg: hex(0x141312),
                card_bg: hex(0x1F1D1B),
                card_elevated: hex(0x282522),
                pill_bg: rgba(255, 250, 245, 0.06),
                input_bg: rgba(17, 16, 15, 0.90),
                warning_bg: rgba(236, 106, 122, 0.10),
                warning_border: rgba(236, 106, 122, 0.30),
                border: rgba(255, 250, 245, 0.105),
                border_strong: rgba(255, 250, 245, 0.18),
                text_primary: hex(0xF5F2EE),
                text_secondary: hex(0xB9B2AA),
                text_muted: hex(0x8D857D),
                accent: hex(0xCC6D44),
                accent_alt: hex(0x6E7A8C),
                accent_soft: rgba(204, 109, 68, 0.16),
                accent_border: rgba(204, 109, 68, 0.44),
                accent_fg: hex(0x141312),
                success: hex(0x42C98A),
                danger: hex(0xF07585),
                danger_btn_bg: hex(0xC9384B),
                danger_hover: hex(0xB42B3E),
                danger_fg: hex(0xFFFFFF),
                track_bg: rgba(255, 250, 245, 0.09),
                is_dark: true,
            },
            Self::WarmPorcelain => Palette {
                base_bg: hex(0xF6F4F1),
                card_bg: hex(0xFFFFFF),
                card_elevated: hex(0xFFFFFF),
                pill_bg: rgba(28, 24, 21, 0.055),
                input_bg: hex(0xEDE9E3),
                warning_bg: hex(0xFFF3EE),
                warning_border: hex(0xEBB9A5),
                border: rgba(28, 24, 21, 0.11),
                border_strong: rgba(28, 24, 21, 0.18),
                text_primary: hex(0x1A1816),
                text_secondary: hex(0x524D48),
                text_muted: hex(0x726C65),
                accent: hex(0xB55830),
                accent_alt: hex(0x556275),
                accent_soft: rgba(181, 88, 48, 0.11),
                accent_border: rgba(181, 88, 48, 0.34),
                accent_fg: hex(0xFFFFFF),
                success: hex(0x157A4B),
                danger: hex(0xBE2929),
                danger_btn_bg: hex(0xBE2929),
                danger_hover: hex(0x9E2020),
                danger_fg: hex(0xFFFFFF),
                track_bg: hex(0xE5E0D8),
                is_dark: false,
            },
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub base_bg: Color,
    pub card_bg: Color,
    pub card_elevated: Color,
    pub pill_bg: Color,
    pub input_bg: Color,
    pub warning_bg: Color,
    pub warning_border: Color,
    pub border: Color,
    pub border_strong: Color,
    pub text_primary: Color,
    pub text_secondary: Color,
    pub text_muted: Color,
    pub accent: Color,
    pub accent_alt: Color,
    pub accent_soft: Color,
    pub accent_border: Color,
    pub accent_fg: Color,
    pub success: Color,
    pub danger: Color,
    pub danger_btn_bg: Color,
    pub danger_hover: Color,
    pub danger_fg: Color,
    pub track_bg: Color,
    pub is_dark: bool,
}

pub const fn hex(v: u32) -> Color {
    Color::from_rgb(
        ((v >> 16) & 0xFF) as f32 / 255.0,
        ((v >> 8) & 0xFF) as f32 / 255.0,
        (v & 0xFF) as f32 / 255.0,
    )
}

pub const fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color::from_rgba(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, a)
}

pub fn frosted_card(p: Palette) -> container::Style {
    container::Style {
        background: Some(Background::Color(p.card_bg)),
        border: Border {
            color: p.border,
            width: 1.0,
            radius: 12.0.into(),
        },
        ..Default::default()
    }
}

pub fn warning_card(p: Palette) -> container::Style {
    container::Style {
        background: Some(Background::Color(p.warning_bg)),
        border: Border {
            color: p.warning_border,
            width: 1.0,
            radius: 11.0.into(),
        },
        ..Default::default()
    }
}

pub fn micro_pill(p: Palette) -> container::Style {
    container::Style {
        background: Some(Background::Color(p.pill_bg)),
        border: Border {
            color: p.border,
            width: 1.0,
            radius: 999.0.into(),
        },
        ..Default::default()
    }
}

pub fn version_badge(p: Palette) -> container::Style {
    container::Style {
        background: Some(Background::Color(p.pill_bg)),
        border: Border {
            color: p.border,
            width: 1.0,
            radius: 6.0.into(),
        },
        ..Default::default()
    }
}

pub fn summary_pill(p: Palette) -> container::Style {
    container::Style {
        background: Some(Background::Color(p.card_bg)),
        border: Border {
            color: p.border,
            width: 1.0,
            radius: 9.0.into(),
        },
        ..Default::default()
    }
}

pub fn lang_group_container(p: Palette) -> container::Style {
    container::Style {
        background: Some(Background::Color(p.pill_bg)),
        border: Border {
            color: p.border,
            width: 1.0,
            radius: 8.0.into(),
        },
        ..Default::default()
    }
}

/// Tactile Sequoia Satin Terracotta Primary CTA (~4% vertical sheen, zero blur shadow).
pub fn primary_cta_button(p: Palette, status: button::Status) -> button::Style {
    let (top, bottom) = match status {
        button::Status::Hovered => (
            if p.is_dark {
                hex(0xE08358)
            } else {
                hex(0xC46238)
            },
            if p.is_dark {
                hex(0xD3744A)
            } else {
                hex(0xAD512A)
            },
        ),
        button::Status::Pressed => (
            if p.is_dark {
                hex(0xBF6139)
            } else {
                hex(0x9E4925)
            },
            if p.is_dark {
                hex(0xB25630)
            } else {
                hex(0x8F401F)
            },
        ),
        button::Status::Disabled => (p.pill_bg, p.pill_bg),
        button::Status::Active => (
            if p.is_dark {
                hex(0xD8784E)
            } else {
                hex(0xB55830)
            },
            if p.is_dark {
                hex(0xCC6D44)
            } else {
                hex(0xA34B26)
            },
        ),
    };

    let grad = gradient::Linear::new(Radians(std::f32::consts::PI))
        .add_stop(0.0, top)
        .add_stop(1.0, bottom);

    button::Style {
        background: Some(Background::Gradient(iced::Gradient::Linear(grad))),
        text_color: if matches!(status, button::Status::Disabled) {
            p.text_muted
        } else {
            p.accent_fg
        },
        border: Border {
            color: if matches!(status, button::Status::Disabled) {
                p.border
            } else {
                rgba(255, 255, 255, 0.20)
            },
            width: 1.0,
            radius: 10.0.into(),
        },
        ..Default::default()
    }
}

pub fn solid_accent_button(p: Palette, status: button::Status) -> button::Style {
    primary_cta_button(p, status)
}

pub fn danger_button(p: Palette, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered | button::Status::Pressed => p.danger_hover,
        button::Status::Disabled => p.pill_bg,
        button::Status::Active => p.danger_btn_bg,
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: if matches!(status, button::Status::Disabled) {
            p.text_muted
        } else {
            p.danger_fg
        },
        border: Border {
            color: rgba(255, 255, 255, 0.14),
            width: 1.0,
            radius: 9.0.into(),
        },
        ..Default::default()
    }
}

pub fn secondary_button(p: Palette, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered => p.card_elevated,
        button::Status::Pressed => p.pill_bg,
        _ => p.card_bg,
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: p.text_primary,
        border: Border {
            color: if matches!(status, button::Status::Hovered) {
                p.border_strong
            } else {
                p.border
            },
            width: 1.0,
            radius: 9.0.into(),
        },
        ..Default::default()
    }
}

pub fn ghost_button(p: Palette, status: button::Status) -> button::Style {
    button::Style {
        background: Some(Background::Color(match status {
            button::Status::Hovered => p.pill_bg,
            _ => Color::TRANSPARENT,
        })),
        text_color: match status {
            button::Status::Hovered => p.text_primary,
            _ => p.text_secondary,
        },
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 7.0.into(),
        },
        ..Default::default()
    }
}

pub fn lang_pill_button(p: Palette, active: bool, status: button::Status) -> button::Style {
    button::Style {
        background: Some(Background::Color(if active {
            p.accent_soft
        } else if matches!(status, button::Status::Hovered) {
            p.pill_bg
        } else {
            Color::TRANSPARENT
        })),
        text_color: if active {
            if p.is_dark { p.accent } else { p.text_primary }
        } else {
            p.text_muted
        },
        border: Border {
            color: if active {
                p.accent_border
            } else {
                Color::TRANSPARENT
            },
            width: if active { 1.0 } else { 0.0 },
            radius: 6.0.into(),
        },
        ..Default::default()
    }
}

pub fn close_button(p: Palette, status: button::Status) -> button::Style {
    let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
    button::Style {
        background: Some(Background::Color(if hovered {
            hex(0xDC2626)
        } else {
            Color::TRANSPARENT
        })),
        text_color: if hovered {
            Color::WHITE
        } else {
            p.text_secondary
        },
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 7.0.into(),
        },
        ..Default::default()
    }
}

pub fn path_input_style(p: Palette, status: text_input::Status) -> text_input::Style {
    let border_color = match status {
        text_input::Status::Focused { .. } => p.accent_border,
        text_input::Status::Hovered => p.border_strong,
        _ => p.border,
    };
    text_input::Style {
        background: Background::Color(p.input_bg),
        border: Border {
            color: border_color,
            width: 1.0,
            radius: 8.0.into(),
        },
        icon: p.text_muted,
        placeholder: p.text_muted,
        value: p.text_primary,
        selection: p.accent_soft,
    }
}

pub fn setup_checkbox(p: Palette, status: checkbox::Status) -> checkbox::Style {
    let is_checked = matches!(
        status,
        checkbox::Status::Active { is_checked: true }
            | checkbox::Status::Hovered { is_checked: true }
            | checkbox::Status::Disabled { is_checked: true }
    );
    checkbox::Style {
        background: Background::Color(if is_checked { p.accent } else { p.input_bg }),
        icon_color: p.accent_fg,
        border: Border {
            color: if is_checked {
                p.accent
            } else {
                p.border_strong
            },
            width: 1.2,
            radius: 5.0.into(),
        },
        text_color: Some(p.text_primary),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn linearize(c: f32) -> f32 {
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    }

    fn rel_lum(c: Color) -> f32 {
        0.2126 * linearize(c.r) + 0.7152 * linearize(c.g) + 0.0722 * linearize(c.b)
    }

    fn contrast_ratio(fg: Color, bg: Color) -> f32 {
        let (hi, lo) = {
            let l1 = rel_lum(fg);
            let l2 = rel_lum(bg);
            if l1 >= l2 { (l1, l2) } else { (l2, l1) }
        };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn setup_themes_meet_wcag_aa_contrast_and_omit_tiny_skia_blur_shadows() {
        let statuses = [
            button::Status::Active,
            button::Status::Hovered,
            button::Status::Pressed,
            button::Status::Disabled,
        ];

        for theme in [SetupTheme::SequoiaDark, SetupTheme::WarmPorcelain] {
            let p = theme.palette();

            assert!(
                contrast_ratio(p.text_primary, p.base_bg) >= 7.0
                    && contrast_ratio(p.text_primary, p.card_bg) >= 7.0,
                "{theme:?} text_primary below 7.0:1"
            );
            assert!(
                contrast_ratio(p.text_secondary, p.base_bg) >= 4.5
                    && contrast_ratio(p.text_secondary, p.card_bg) >= 4.5,
                "{theme:?} text_secondary below 4.5:1"
            );
            assert!(
                contrast_ratio(p.text_muted, p.base_bg) >= 4.5
                    && contrast_ratio(p.text_muted, p.card_bg) >= 4.5,
                "{theme:?} text_muted below 4.5:1"
            );
            assert!(
                contrast_ratio(p.accent_fg, p.accent) >= 4.5,
                "{theme:?} accent_fg on accent below 4.5:1"
            );
            assert!(
                contrast_ratio(p.danger, p.base_bg) >= 4.5
                    && contrast_ratio(p.danger, p.card_bg) >= 4.5,
                "{theme:?} danger text below 4.5:1"
            );
            assert!(
                contrast_ratio(p.danger_fg, p.danger_btn_bg) >= 4.5,
                "{theme:?} danger_fg on danger_btn_bg below 4.5:1"
            );
            assert!(
                contrast_ratio(p.accent, p.card_bg) >= 4.5,
                "{theme:?} accent on card_bg below 4.5:1"
            );

            // Prevent regression of iced_tiny_skia blur_radius smear artifacts
            assert_eq!(frosted_card(p).shadow.blur_radius, 0.0);
            for st in statuses {
                assert_eq!(primary_cta_button(p, st).shadow.blur_radius, 0.0);
                assert_eq!(solid_accent_button(p, st).shadow.blur_radius, 0.0);
                assert_eq!(danger_button(p, st).shadow.blur_radius, 0.0);
            }
        }
    }
}
