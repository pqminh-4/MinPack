//! Dual Design System for MinPack Setup:
//! - COSMIC Aurora Dark (Default — synced with MinPack.exe Demo 01)
//! - Swiss Porcelain Light (Crisp Braun / Windows 11 Light toggle)

use iced::gradient;
use iced::widget::{button, checkbox, container, text_input};
use iced::{Background, Border, Color, Radians, Shadow, Theme, Vector};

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
                    rgba(11, 15, 24, 0.78)
                } else {
                    hex(0x0B0F18)
                },
                card_bg: if translucent {
                    rgba(20, 28, 43, 0.74)
                } else {
                    hex(0x141C2B)
                },
                card_elevated: if translucent {
                    rgba(26, 36, 56, 0.80)
                } else {
                    hex(0x1A2438)
                },
                pill_bg: rgba(255, 255, 255, 0.065),
                input_bg: rgba(9, 13, 21, 0.84),
                warning_bg: rgba(251, 113, 133, 0.09),
                warning_border: rgba(251, 113, 133, 0.30),
                border: rgba(255, 255, 255, 0.11),
                border_strong: rgba(255, 255, 255, 0.18),
                text_primary: hex(0xECF2FA),
                text_secondary: hex(0xB4C2D6),
                text_muted: hex(0x7A8BA3),
                accent: hex(0x56D4E0),
                accent_alt: hex(0x2E7CF6),
                accent_soft: rgba(86, 212, 224, 0.17),
                accent_border: rgba(86, 212, 224, 0.42),
                accent_fg: hex(0x04131A),
                success: hex(0x3DD68C),
                danger: hex(0xF43F5E),
                danger_hover: hex(0xE11D48),
                danger_fg: hex(0xFFFFFF),
                track_bg: rgba(255, 255, 255, 0.09),
                is_dark: true,
            },
            Self::SwissPorcelain => Palette {
                base_bg: if translucent {
                    rgba(244, 246, 250, 0.88)
                } else {
                    hex(0xF4F6FA)
                },
                card_bg: if translucent {
                    rgba(255, 255, 255, 0.90)
                } else {
                    hex(0xFFFFFF)
                },
                card_elevated: hex(0xFFFFFF),
                pill_bg: rgba(15, 19, 26, 0.055),
                input_bg: hex(0xF2F5FA),
                warning_bg: hex(0xFFF4EE),
                warning_border: hex(0xF5C2AE),
                border: hex(0xDCE2EE),
                border_strong: hex(0xC5CFE0),
                text_primary: hex(0x0F131A),
                text_secondary: hex(0x3A4558),
                text_muted: hex(0x6C788E),
                accent: hex(0x0E90A8),
                accent_alt: hex(0x2563EB),
                accent_soft: rgba(14, 144, 168, 0.13),
                accent_border: rgba(14, 144, 168, 0.40),
                accent_fg: hex(0xFFFFFF),
                success: hex(0x0F8A56),
                danger: hex(0xD9380E),
                danger_hover: hex(0xBA2D08),
                danger_fg: hex(0xFFFFFF),
                track_bg: hex(0xE2E8F2),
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
        shadow: Shadow {
            color: if p.is_dark {
                rgba(0, 0, 0, 0.25)
            } else {
                rgba(15, 23, 42, 0.06)
            },
            offset: Vector::new(0.0, 4.0),
            blur_radius: 12.0,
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

pub fn primary_cta_button(p: Palette, status: button::Status) -> button::Style {
    let (start, end) = match status {
        button::Status::Hovered => (
            if p.is_dark {
                hex(0x6BE3EE)
            } else {
                hex(0x14A2BC)
            },
            if p.is_dark {
                hex(0x408BFF)
            } else {
                hex(0x3B76F6)
            },
        ),
        button::Status::Pressed => (
            if p.is_dark {
                hex(0x47BAC6)
            } else {
                hex(0x0B7A90)
            },
            if p.is_dark {
                hex(0x2164D6)
            } else {
                hex(0x1D4ED8)
            },
        ),
        button::Status::Disabled => (p.pill_bg, p.pill_bg),
        button::Status::Active => (p.accent, p.accent_alt),
    };

    let grad = gradient::Linear::new(Radians(std::f32::consts::FRAC_PI_2))
        .add_stop(0.0, start)
        .add_stop(1.0, end);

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
                rgba(255, 255, 255, 0.22)
            },
            width: 1.0,
            radius: 10.0.into(),
        },
        shadow: Shadow {
            color: if matches!(status, button::Status::Disabled) {
                Color::TRANSPARENT
            } else {
                rgba(86, 212, 224, if p.is_dark { 0.26 } else { 0.20 })
            },
            offset: Vector::new(0.0, 4.0),
            blur_radius: 16.0,
        },
        ..Default::default()
    }
}

pub fn solid_accent_button(p: Palette, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered => {
            if p.is_dark {
                hex(0x6CE2ED)
            } else {
                hex(0x12A0B8)
            }
        }
        button::Status::Pressed => {
            if p.is_dark {
                hex(0x44BAC6)
            } else {
                hex(0x0A788E)
            }
        }
        _ => p.accent,
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: p.accent_fg,
        border: Border {
            color: rgba(255, 255, 255, 0.18),
            width: 1.0,
            radius: 9.0.into(),
        },
        shadow: Shadow {
            color: rgba(86, 212, 224, 0.22),
            offset: Vector::new(0.0, 3.0),
            blur_radius: 12.0,
        },
        ..Default::default()
    }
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
        shadow: Shadow {
            color: rgba(217, 56, 14, 0.24),
            offset: Vector::new(0.0, 3.0),
            blur_radius: 12.0,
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
            hex(0xE11D48)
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
