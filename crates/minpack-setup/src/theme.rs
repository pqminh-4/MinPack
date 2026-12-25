//! Dual Design System for MinPack Setup (macOS Sequoia / Arc Tactile Craft):
//! - Sequoia Terracotta Dark (Warm Terracotta Amber + Bronze Slate)
//! - Warm Porcelain Light (Warm Alabaster + Deep Terracotta)
//!
//! Note: blur_radius shadows omitted to avoid iced_tiny_skia blur artifacts.

use iced::gradient;
use iced::widget::{button, checkbox, container, text_input};
use iced::{Background, Border, Color, Radians, Shadow, Theme};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SetupTheme {
    #[default]
    CosmicAurora,
    SwissPorcelain,
}

impl SetupTheme {
    pub fn is_dark(self) -> bool {
        matches!(self, Self::CosmicAurora)
    }

    pub fn toggle(self) -> Self {
        match self {
            Self::CosmicAurora => Self::SwissPorcelain,
            Self::SwissPorcelain => Self::CosmicAurora,
        }
    }

    pub fn iced_theme(self) -> Theme {
        if self.is_dark() {
            Theme::Dark
        } else {
            Theme::Light
        }
    }

    pub fn palette(self, translucent: bool) -> Palette {
        match self {
            Self::CosmicAurora => Palette {
                base_bg: if translucent {
                    rgba(18, 17, 19, 0.84)
                } else {
                    hex(0x121113)
                },
                card_bg: if translucent {
                    rgba(29, 27, 32, 0.84)
                } else {
                    hex(0x1D1B20)
                },
                card_elevated: if translucent {
                    rgba(37, 34, 40, 0.90)
                } else {
                    hex(0x252228)
                },
                pill_bg: rgba(255, 255, 255, 0.06),
                input_bg: rgba(16, 15, 18, 0.88),
                warning_bg: rgba(236, 106, 122, 0.10),
                warning_border: rgba(236, 106, 122, 0.30),
                border: rgba(255, 255, 255, 0.10),
                border_strong: rgba(255, 255, 255, 0.17),
                text_primary: hex(0xF4F2EE),
                text_secondary: hex(0xB5AFA8),
                text_muted: hex(0x827C76),
                accent: hex(0xE0864B),
                accent_alt: hex(0x7C92B0),
                accent_soft: rgba(224, 134, 75, 0.16),
                accent_border: rgba(224, 134, 75, 0.40),
                accent_fg: hex(0x1D0E05),
                success: hex(0x42C98A),
                danger: hex(0xEC6A7A),
                danger_hover: hex(0xD94C5E),
                danger_fg: hex(0xFFFFFF),
                track_bg: rgba(255, 255, 255, 0.09),
                is_dark: true,
            },
            Self::SwissPorcelain => Palette {
                base_bg: if translucent {
                    rgba(246, 244, 239, 0.90)
                } else {
                    hex(0xF6F4EF)
                },
                card_bg: if translucent {
                    rgba(255, 255, 255, 0.90)
                } else {
                    hex(0xFFFFFF)
                },
                card_elevated: hex(0xFFFFFF),
                pill_bg: rgba(24, 22, 20, 0.055),
                input_bg: hex(0xEFECE6),
                warning_bg: hex(0xFFF3EE),
                warning_border: hex(0xEBB9A5),
                border: rgba(24, 22, 20, 0.11),
                border_strong: rgba(24, 22, 20, 0.18),
                text_primary: hex(0x181716),
                text_secondary: hex(0x4F4B47),
                text_muted: hex(0x7D7770),
                accent: hex(0xC2571A),
                accent_alt: hex(0x365578),
                accent_soft: rgba(194, 87, 26, 0.10),
                accent_border: rgba(194, 87, 26, 0.34),
                accent_fg: hex(0xFFFFFF),
                success: hex(0x157A4B),
                danger: hex(0xBE2929),
                danger_hover: hex(0x9E2020),
                danger_fg: hex(0xFFFFFF),
                track_bg: hex(0xE5E1D8),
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
        shadow: Shadow::default(),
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

/// Tactile macOS Sequoia Satin Terracotta Primary CTA (~4% vertical sheen, zero neon glow).
pub fn primary_cta_button(p: Palette, status: button::Status) -> button::Style {
    let (top, bottom) = match status {
        button::Status::Hovered => (
            if p.is_dark { hex(0xEB955B) } else { hex(0xD46221) },
            if p.is_dark { hex(0xD87A3F) } else { hex(0xB64F15) },
        ),
        button::Status::Pressed => (
            if p.is_dark { hex(0xCB7036) } else { hex(0xA64711) },
            if p.is_dark { hex(0xBC642D) } else { hex(0x963E0D) },
        ),
        button::Status::Disabled => (p.pill_bg, p.pill_bg),
        button::Status::Active => (
            if p.is_dark { hex(0xE68D52) } else { hex(0xCC5C1D) },
            if p.is_dark { hex(0xD1763B) } else { hex(0xB24C14) },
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
        shadow: Shadow::default(),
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
        button::Status::Active => p.danger,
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
        shadow: Shadow::default(),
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
