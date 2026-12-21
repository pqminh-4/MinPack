//! MinDesign v3.2 Option 3 — Pro Workstation Theme & Styling Primitives for MinPack.
//!
//! Signature Palette: **Hyperion Gold-Violet** (`#A855F7 -> #F59E0B -> #818CF8`) atop
//! VisionOS Frosted Glass (`VisionGlass` default) with full support for all 5 `ThemeMode`s
//! (`VisionGlass`, `VisionGlassLight`, `ObsidianAurora`, `LuminousPearl`, `OpticalLite`)
//! and all 4 legacy `ThemePreset` accents (`CosmicAurora`, `ObsidianPrism`, `SwissPorcelain`, `HyperionVault`).

use iced::gradient::Linear;
use iced::widget::{button, container, scrollable, text_editor, text_input};
use iced::{Background, Border, Color, Gradient, Radians, Shadow, Theme, Vector};
use minstudio_ui::StudioTheme;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemePreset {
    #[default]
    CosmicAurora,
    ObsidianPrism,
    SwissPorcelain,
    HyperionVault,
}

impl ThemePreset {
    pub const ALL: [Self; 4] = [
        Self::CosmicAurora,
        Self::ObsidianPrism,
        Self::SwissPorcelain,
        Self::HyperionVault,
    ];

    pub fn next(self) -> Self {
        match self {
            Self::CosmicAurora => Self::ObsidianPrism,
            Self::ObsidianPrism => Self::SwissPorcelain,
            Self::SwissPorcelain => Self::HyperionVault,
            Self::HyperionVault => Self::CosmicAurora,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::CosmicAurora => "Hyperion Workstation",
            Self::ObsidianPrism => "Obsidian Prism",
            Self::SwissPorcelain => "Swiss Porcelain",
            Self::HyperionVault => "Hyperion Vault",
        }
    }

    pub fn to_key(self) -> &'static str {
        match self {
            Self::CosmicAurora => "CosmicAurora",
            Self::ObsidianPrism => "ObsidianPrism",
            Self::SwissPorcelain => "SwissPorcelain",
            Self::HyperionVault => "HyperionVault",
        }
    }

    pub fn from_key(key: &str) -> Self {
        match key {
            "ObsidianPrism" => Self::ObsidianPrism,
            "SwissPorcelain" => Self::SwissPorcelain,
            "HyperionVault" => Self::HyperionVault,
            _ => Self::CosmicAurora,
        }
    }

    pub fn default_layout(self) -> LayoutMode {
        match self {
            Self::CosmicAurora => LayoutMode::MillerColumns,
            Self::ObsidianPrism => LayoutMode::TreemapList,
            Self::SwissPorcelain => LayoutMode::SwissEditorial,
            Self::HyperionVault => LayoutMode::DualPane,
        }
    }

    pub fn is_dark(self) -> bool {
        !matches!(self, Self::SwissPorcelain)
    }

    pub fn highlighter_theme(self) -> iced::highlighter::Theme {
        if self.is_dark() {
            iced::highlighter::Theme::Base16Ocean
        } else {
            iced::highlighter::Theme::InspiredGitHub
        }
    }

    /// Resolves the unified MinDesign v3.2 [`StudioTheme`] for MinPack.
    /// Default & Prism presets showcase MinPack's signature **Hyperion Gold-Violet**
    /// (`#A855F7 -> #F59E0B -> #818CF8`), while `HyperionVault` accentuates Obsidian Gold.
    pub fn studio_theme_with_glass(
        self,
        mode: minstudio_ui::ThemeMode,
        backdrop: minstudio_ui::BackdropStatus,
        glass: minstudio_ui::GlassSettings,
    ) -> StudioTheme {
        let mood = match self {
            Self::CosmicAurora => None, // Signature Hyperion Gold-Violet (#A855F7 -> #F59E0B -> #818CF8)
            Self::ObsidianPrism => None, // Signature Hyperion Gold-Violet
            Self::SwissPorcelain => None,
            Self::HyperionVault => Some(minstudio_ui::MoodId::ObsidianGold),
        };
        StudioTheme::with_glass(minstudio_ui::AppId::MinPack, mode, mood, backdrop, glass)
    }

    /// Derives a cohesive Option 3 Pro Workstation [`Palette`] directly from [`StudioTheme`]
    /// so every canvas chart, virtual table, and modal respects all 5 `ThemeMode`s and live `GlassSettings`.
    pub fn palette_from_studio(self, st: StudioTheme) -> Palette {
        let is_dark = st.is_dark;
        let is_lite = st.is_lite;
        let frost = st.glass.backdrop_frost.clamp(0.0, 1.0);
        let dense_frost = st.glass.menu_expanded_frost.clamp(0.72, 0.96);

        let (accent, accent_alt, purple, blue) = if is_dark {
            match self {
                Self::CosmicAurora => (
                    st.accent_from,
                    st.accent_lobe3,
                    hex(0xA855F7),
                    hex(0x38BDF8),
                ),
                Self::ObsidianPrism => (hex(0x818CF8), hex(0xA855F7), hex(0xC084FC), hex(0x38BDF8)),
                Self::HyperionVault => (hex(0xF59E0B), hex(0xA855F7), hex(0x818CF8), hex(0x38BDF8)),
                Self::SwissPorcelain => (
                    st.accent_from,
                    st.accent_lobe3,
                    hex(0xA855F7),
                    hex(0x38BDF8),
                ),
            }
        } else {
            match self {
                Self::SwissPorcelain => {
                    (hex(0x7E22CE), hex(0x4F46E5), hex(0x7C3AED), hex(0x0284C7))
                }
                Self::HyperionVault => (hex(0xB45309), hex(0x7E22CE), hex(0x6D28D9), hex(0x0284C7)),
                _ => (
                    st.accent_text,
                    st.accent_lobe3,
                    hex(0x7C3AED),
                    hex(0x0284C7),
                ),
            }
        };

        let pane_alpha = if is_lite {
            1.0
        } else if st.is_translucent && st.backdrop_active {
            if is_dark {
                (0.56 + frost * 0.28).clamp(0.50, 0.88)
            } else {
                (0.72 + frost * 0.20).clamp(0.68, 0.94)
            }
        } else if is_dark {
            0.84
        } else {
            0.88
        };

        let card_surface = if is_dark {
            Color::from_rgba(0.063, 0.086, 0.157, (pane_alpha + 0.06).min(0.95))
        } else {
            Color::from_rgba(1.0, 1.0, 1.0, (pane_alpha + 0.06).min(0.97))
        };

        let elevated_surface = if is_dark {
            Color::from_rgba(0.067, 0.094, 0.173, dense_frost)
        } else {
            Color::from_rgba(0.988, 0.994, 1.0, dense_frost)
        };

        let input_surface = if is_dark {
            Color::from_rgba(0.031, 0.047, 0.094, if is_lite { 1.0 } else { 0.72 })
        } else {
            Color::from_rgba(0.918, 0.945, 0.988, if is_lite { 1.0 } else { 0.78 })
        };

        Palette {
            window_bg: if st.is_translucent && st.backdrop_active {
                Color::TRANSPARENT
            } else {
                st.canvas
            },
            surface_elevated: elevated_surface,
            card_bg: card_surface,
            input_bg: input_surface,
            border: st.border_strong,
            border_subtle: st.border_hairline,
            text_primary: st.text_primary,
            text_secondary: st.text_secondary,
            text_muted: st.text_muted,
            accent,
            accent_alt,
            accent_soft: with_alpha(accent, if is_dark { 0.20 } else { 0.13 }),
            accent_border: with_alpha(accent, if is_dark { 0.56 } else { 0.42 }),
            success: st.ok,
            success_soft: st.ok_bg,
            warning: st.warn,
            danger: st.danger,
            danger_soft: st.danger_bg,
            purple,
            blue,
            row_hover: st.surface_subtle,
            is_dark,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LayoutMode {
    #[default]
    MillerColumns,
    TreemapList,
    SwissEditorial,
    DualPane,
}

impl LayoutMode {
    pub fn to_key(self) -> &'static str {
        match self {
            Self::MillerColumns => "MillerColumns",
            Self::TreemapList => "TreemapList",
            Self::SwissEditorial => "SwissEditorial",
            Self::DualPane => "DualPane",
        }
    }

    pub fn from_key(key: &str) -> Self {
        match key {
            "TreemapList" => Self::TreemapList,
            "SwissEditorial" => Self::SwissEditorial,
            "DualPane" => Self::DualPane,
            _ => Self::MillerColumns,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub window_bg: Color,
    pub surface_elevated: Color,
    pub card_bg: Color,
    pub input_bg: Color,
    pub border: Color,
    pub border_subtle: Color,
    pub text_primary: Color,
    pub text_secondary: Color,
    pub text_muted: Color,
    pub accent: Color,
    pub accent_alt: Color,
    pub accent_soft: Color,
    pub accent_border: Color,
    pub success: Color,
    pub success_soft: Color,
    pub warning: Color,
    pub danger: Color,
    pub danger_soft: Color,
    pub purple: Color,
    pub blue: Color,
    pub row_hover: Color,
    pub is_dark: bool,
}

pub const fn hex(rgb: u32) -> Color {
    Color::from_rgb(
        ((rgb >> 16) & 0xFF) as f32 / 255.0,
        ((rgb >> 8) & 0xFF) as f32 / 255.0,
        (rgb & 0xFF) as f32 / 255.0,
    )
}

pub const fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color::from_rgba(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, a)
}

pub fn with_alpha(c: Color, a: f32) -> Color {
    Color { a, ..c }
}

// ============================================================================
// MinDesign v3.2 Option 3 — Pro Workstation Surface & Control Styles
// ============================================================================

/// High-contrast frosted glass multi-pane frame for the Center Stage (Miller columns, Treemap, Editorial, Dual-Pane).
pub fn workstation_pane_style(st: StudioTheme, radius: f32) -> impl Fn(&Theme) -> container::Style {
    move |_| {
        let frost = st.glass.backdrop_frost.clamp(0.0, 1.0);
        let bg = if st.is_lite {
            Background::Color(st.surface_card)
        } else if st.is_dark {
            let top_a = (0.52 + frost * 0.24).clamp(0.46, 0.84);
            let mid_a = (0.64 + frost * 0.22).clamp(0.58, 0.90);
            let bot_a = (0.74 + frost * 0.18).clamp(0.68, 0.94);
            Background::Gradient(Gradient::Linear(
                Linear::new(Radians(2.60))
                    .add_stop(0.0, Color::from_rgba(0.082, 0.110, 0.204, top_a))
                    .add_stop(0.42, Color::from_rgba(0.047, 0.067, 0.129, mid_a))
                    .add_stop(1.0, Color::from_rgba(0.031, 0.047, 0.094, bot_a)),
            ))
        } else {
            let top_a = (0.80 + frost * 0.14).clamp(0.76, 0.96);
            let bot_a = (0.68 + frost * 0.20).clamp(0.64, 0.92);
            Background::Gradient(Gradient::Linear(
                Linear::new(Radians(2.60))
                    .add_stop(0.0, Color::from_rgba(1.0, 1.0, 1.0, top_a))
                    .add_stop(1.0, Color::from_rgba(0.945, 0.968, 1.0, bot_a)),
            ))
        };

        container::Style {
            text_color: Some(st.text_primary),
            background: Some(bg),
            border: Border {
                color: if st.is_lite {
                    st.border_strong
                } else if st.is_dark {
                    Color::from_rgba(0.72, 0.64, 1.0, 0.22)
                } else {
                    st.border_strong
                },
                width: 1.0,
                radius: radius.into(),
            },
            shadow: if st.is_lite {
                Shadow::default()
            } else {
                Shadow {
                    color: Color::from_rgba(0.0, 0.0, 0.0, if st.is_dark { 0.44 } else { 0.10 }),
                    offset: Vector::new(0.0, 12.0),
                    blur_radius: 28.0,
                }
            },
            snap: true,
        }
    }
}

/// Dense inner card inside the Right Telemetry Inspector or Left Workstation Dock.
pub fn workstation_subcard_style(
    st: StudioTheme,
    radius: f32,
) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        text_color: Some(st.text_primary),
        background: Some(Background::Color(if st.is_lite {
            st.surface_inset
        } else if st.is_dark {
            Color::from_rgba(0.031, 0.047, 0.098, 0.68)
        } else {
            Color::from_rgba(0.925, 0.952, 0.992, 0.72)
        })),
        border: Border {
            color: st.border_hairline,
            width: 1.0,
            radius: radius.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Hyperion Gold-Violet (`#A855F7 -> #F59E0B`) luminous gradient pill CTA button.
pub fn workstation_cta_button(
    st: StudioTheme,
    radius: f32,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let disabled = matches!(status, button::Status::Disabled);
        let hovered = matches!(status, button::Status::Hovered);
        let pressed = matches!(status, button::Status::Pressed);

        let bg = if disabled {
            Background::Color(with_alpha(st.accent_from, 0.30))
        } else if hovered {
            let grad = Linear::new(Radians(1.57))
                .add_stop(0.0, Color::from_rgb(0.71, 0.42, 0.99))
                .add_stop(1.0, Color::from_rgb(0.99, 0.70, 0.16));
            Background::Gradient(Gradient::Linear(grad))
        } else if pressed {
            Background::Color(st.accent_from)
        } else {
            let grad = Linear::new(Radians(1.57))
                .add_stop(0.0, st.accent_from)
                .add_stop(1.0, st.accent_to);
            Background::Gradient(Gradient::Linear(grad))
        };

        button::Style {
            background: Some(bg),
            text_color: if disabled {
                st.text_muted
            } else {
                Color::from_rgb(0.985, 0.988, 1.0)
            },
            border: Border {
                color: if disabled {
                    st.border_hairline
                } else {
                    Color::from_rgba(1.0, 1.0, 1.0, if st.is_dark { 0.42 } else { 0.55 })
                },
                width: 1.0,
                radius: radius.into(),
            },
            shadow: if disabled || pressed || st.is_lite {
                Shadow::default()
            } else {
                Shadow {
                    color: with_alpha(st.accent_from, if hovered { 0.55 } else { 0.36 }),
                    offset: Vector::new(0.0, 6.0),
                    blur_radius: if hovered { 22.0 } else { 16.0 },
                }
            },
            snap: true,
        }
    }
}

/// Pro Workstation row button:
/// - Active directory (`parent_active` or selected dir) -> luminous Hyperion Violet border/fill
/// - Selected file (`selected && amber_file_highlight`) -> luminous Hyperion Amber-Gold border/fill
pub fn workstation_row_button(
    st: StudioTheme,
    selected: bool,
    amber_file_highlight: bool,
    parent_active: bool,
    radius: f32,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let hovered = matches!(status, button::Status::Hovered);
        let pressed = matches!(status, button::Status::Pressed);

        let (bg, border_col, fg, bw) = if selected && amber_file_highlight {
            (
                with_alpha(st.accent_to, if st.is_dark { 0.18 } else { 0.16 }),
                with_alpha(st.accent_to, if st.is_dark { 0.78 } else { 0.65 }),
                st.text_primary,
                1.2,
            )
        } else if selected || parent_active {
            (
                with_alpha(st.accent_from, if st.is_dark { 0.22 } else { 0.14 }),
                with_alpha(st.accent_from, if st.is_dark { 0.75 } else { 0.55 }),
                st.text_primary,
                1.2,
            )
        } else if pressed {
            (st.accent_soft, st.accent_border, st.text_primary, 1.0)
        } else if hovered {
            (st.surface_subtle, st.border_hairline, st.text_primary, 1.0)
        } else {
            (
                if st.is_dark {
                    Color::from_rgba(1.0, 1.0, 1.0, 0.022)
                } else {
                    Color::from_rgba(0.05, 0.10, 0.22, 0.025)
                },
                Color::from_rgba(
                    if st.is_dark { 1.0 } else { 0.05 },
                    if st.is_dark { 1.0 } else { 0.10 },
                    if st.is_dark { 1.0 } else { 0.25 },
                    if st.is_dark { 0.06 } else { 0.07 },
                ),
                st.text_secondary,
                1.0,
            )
        };

        button::Style {
            background: Some(Background::Color(bg)),
            text_color: fg,
            border: Border {
                color: border_col,
                width: bw,
                radius: radius.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// Active icon orb inside Pinned Left Dock (Hyperion Violet -> Amber gradient when active).
pub fn dock_icon_orb_style(
    st: StudioTheme,
    accent: Color,
    active: bool,
) -> impl Fn(&Theme) -> container::Style {
    move |_| {
        let bg = if active {
            st.signature_gradient()
        } else {
            Background::Color(with_alpha(accent, if st.is_dark { 0.16 } else { 0.13 }))
        };
        container::Style {
            text_color: Some(if active { Color::WHITE } else { accent }),
            background: Some(bg),
            border: Border {
                color: if active {
                    Color::from_rgba(1.0, 1.0, 1.0, 0.45)
                } else {
                    with_alpha(accent, 0.34)
                },
                width: 1.0,
                radius: 10.0.into(),
            },
            shadow: if active && !st.is_lite {
                Shadow {
                    color: with_alpha(st.accent_from, 0.40),
                    offset: Vector::new(0.0, 4.0),
                    blur_radius: 12.0,
                }
            } else {
                Shadow::default()
            },
            snap: true,
        }
    }
}

// ============================================================================
// Standard Shared Widget Styles (Palette-Compatible Across All 5 ThemeModes)
// ============================================================================

pub fn surface_style(
    bg: Color,
    border_color: Color,
    radius: f32,
) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(bg)),
        border: Border {
            color: border_color,
            width: 1.0,
            radius: radius.into(),
        },
        ..Default::default()
    }
}

pub fn modal_card_style(p: Palette) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        text_color: Some(p.text_primary),
        background: Some(Background::Color(p.surface_elevated)),
        border: Border {
            color: p.accent_border,
            width: 1.25,
            radius: 20.0.into(),
        },
        shadow: Shadow {
            color: rgba(0, 0, 0, if p.is_dark { 0.68 } else { 0.24 }),
            offset: Vector::new(0.0, 20.0),
            blur_radius: 48.0,
        },
        snap: true,
    }
}

pub fn primary_button(p: Palette, radius: f32) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let disabled = matches!(status, button::Status::Disabled);
        let bg = if disabled {
            Background::Color(with_alpha(p.accent, 0.34))
        } else if matches!(status, button::Status::Hovered) {
            let grad = Linear::new(Radians(1.57))
                .add_stop(0.0, p.accent)
                .add_stop(1.0, p.warning);
            Background::Gradient(Gradient::Linear(grad))
        } else if matches!(status, button::Status::Pressed) {
            Background::Color(with_alpha(p.accent, 0.85))
        } else {
            let grad = Linear::new(Radians(1.57))
                .add_stop(0.0, p.accent)
                .add_stop(1.0, p.warning);
            Background::Gradient(Gradient::Linear(grad))
        };
        button::Style {
            background: Some(bg),
            text_color: if disabled {
                p.text_muted
            } else {
                Color::from_rgb(0.985, 0.988, 1.0)
            },
            border: Border {
                color: with_alpha(Color::WHITE, if p.is_dark { 0.36 } else { 0.40 }),
                width: 1.0,
                radius: radius.into(),
            },
            shadow: if disabled {
                Shadow::default()
            } else {
                Shadow {
                    color: with_alpha(p.accent, 0.34),
                    offset: Vector::new(0.0, 5.0),
                    blur_radius: 16.0,
                }
            },
            snap: true,
        }
    }
}

pub fn danger_button(p: Palette, radius: f32) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let bg = match status {
            button::Status::Hovered => with_alpha(p.danger, 0.28),
            button::Status::Pressed => with_alpha(p.danger, 0.38),
            _ => p.danger_soft,
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: p.danger,
            border: Border {
                color: with_alpha(p.danger, 0.45),
                width: 1.0,
                radius: radius.into(),
            },
            ..Default::default()
        }
    }
}

pub fn ghost_button(p: Palette, radius: f32) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let bg = match status {
            button::Status::Hovered => p.surface_elevated,
            button::Status::Pressed => p.accent_soft,
            button::Status::Disabled => with_alpha(p.card_bg, 0.40),
            _ => p.row_hover,
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: match status {
                button::Status::Disabled => p.text_muted,
                _ => p.text_primary,
            },
            border: Border {
                color: match status {
                    button::Status::Hovered => p.accent_border,
                    _ => p.border_subtle,
                },
                width: 1.0,
                radius: radius.into(),
            },
            ..Default::default()
        }
    }
}

pub fn seg_button(
    p: Palette,
    active: bool,
    radius: f32,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let (bg, fg, border_col) = if active {
            (
                p.accent_soft,
                if p.is_dark { p.text_primary } else { p.accent },
                p.accent_border,
            )
        } else {
            (
                match status {
                    button::Status::Hovered => p.row_hover,
                    _ => Color::TRANSPARENT,
                },
                p.text_secondary,
                Color::TRANSPARENT,
            )
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: fg,
            border: Border {
                color: border_col,
                width: if active { 1.0 } else { 0.0 },
                radius: radius.into(),
            },
            ..Default::default()
        }
    }
}

pub fn row_button(
    p: Palette,
    selected: bool,
    parent_active: bool,
    radius: f32,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let (bg, border_col, fg) = if selected {
            (
                with_alpha(p.warning, if p.is_dark { 0.17 } else { 0.14 }),
                with_alpha(p.warning, if p.is_dark { 0.68 } else { 0.55 }),
                p.text_primary,
            )
        } else if parent_active {
            (p.accent_soft, p.accent_border, p.text_primary)
        } else {
            let hover_bg = match status {
                button::Status::Hovered => p.row_hover,
                button::Status::Pressed => p.accent_soft,
                _ => Color::TRANSPARENT,
            };
            (hover_bg, Color::TRANSPARENT, p.text_secondary)
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: fg,
            border: Border {
                color: border_col,
                width: if selected || parent_active { 1.1 } else { 0.0 },
                radius: radius.into(),
            },
            ..Default::default()
        }
    }
}

pub fn search_input_style(
    p: Palette,
    radius: f32,
) -> impl Fn(&Theme, text_input::Status) -> text_input::Style {
    move |_, status| text_input::Style {
        background: Background::Color(p.input_bg),
        border: Border {
            color: match status {
                text_input::Status::Focused { .. } => p.accent,
                text_input::Status::Hovered => p.accent_border,
                _ => p.border_subtle,
            },
            width: 1.0,
            radius: radius.into(),
        },
        icon: p.text_muted,
        placeholder: p.text_muted,
        value: p.text_primary,
        selection: p.accent_soft,
    }
}

pub fn code_editor_style(p: Palette) -> impl Fn(&Theme, text_editor::Status) -> text_editor::Style {
    move |_, _| text_editor::Style {
        background: Background::Color(p.input_bg),
        border: Border {
            color: p.border_subtle,
            width: 1.0,
            radius: 10.0.into(),
        },
        placeholder: p.text_muted,
        value: p.text_primary,
        selection: p.accent_soft,
    }
}

pub fn slim_scrollable(p: Palette) -> impl Fn(&Theme, scrollable::Status) -> scrollable::Style {
    move |theme, status| {
        let mut s = scrollable::default(theme, status);
        s.vertical_rail.background = Some(Background::Color(Color::TRANSPARENT));
        s.vertical_rail.border = Border::default();
        s.vertical_rail.scroller.background = Background::Color(with_alpha(p.text_muted, 0.30));
        s.vertical_rail.scroller.border = Border {
            radius: 4.0.into(),
            ..Default::default()
        };
        s.horizontal_rail.background = Some(Background::Color(Color::TRANSPARENT));
        s.horizontal_rail.scroller.background = Background::Color(with_alpha(p.text_muted, 0.30));
        s
    }
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

pub fn format_ratio(raw: u64, packed: u64) -> String {
    if raw == 0 || packed >= raw {
        return "0%".to_string();
    }
    let pct = ((1.0 - (packed as f64 / raw as f64)) * 100.0).round() as i32;
    format!("−{pct}%")
}

pub fn format_short_time(ts: Option<i64>) -> String {
    let Some(secs) = ts else {
        return "—".to_string();
    };
    chrono::DateTime::<chrono::Utc>::from_timestamp(secs, 0)
        .map(|dt| dt.format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_else(|| "—".to_string())
}
