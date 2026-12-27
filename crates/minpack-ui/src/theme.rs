//! Design system & 4 Native Iced 0.14 Theme Presets (*Tactile Archive Studio — Sequoia Craft*):
//! 1. Sequoia   (Warm Terracotta `#CC6D44` + Bronze Slate `#6E7A8C` on Dark Charcoal `#141312`)
//! 2. Slate     (Bronze Slate Graphite + Warm Terracotta Secondary)
//! 3. Porcelain (Warm Porcelain Light `#F6F4F1` + Deep Terracotta `#B55830`)
//! 4. Bronze    (Vault Bronze Charcoal + Satin Bronze Gold + Dual-Pane Commander)

use iced::gradient::Linear;
use iced::widget::{button, container, scrollable, text_editor, text_input};
use iced::{Background, Border, Color, Gradient, Radians, Shadow, Theme, Vector};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemePreset {
    #[default]
    Sequoia,
    Slate,
    Porcelain,
    Bronze,
}

impl ThemePreset {
    pub const ALL: [Self; 4] = [Self::Sequoia, Self::Slate, Self::Porcelain, Self::Bronze];

    pub fn next(self) -> Self {
        match self {
            Self::Sequoia => Self::Slate,
            Self::Slate => Self::Porcelain,
            Self::Porcelain => Self::Bronze,
            Self::Bronze => Self::Sequoia,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Sequoia => "Sequoia Terracotta",
            Self::Slate => "Bronze Slate",
            Self::Porcelain => "Warm Porcelain",
            Self::Bronze => "Vault Bronze",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Sequoia => "Sequoia",
            Self::Slate => "Slate",
            Self::Porcelain => "Porcelain",
            Self::Bronze => "Bronze",
        }
    }

    pub fn to_key(self) -> &'static str {
        match self {
            Self::Sequoia => "Sequoia",
            Self::Slate => "Slate",
            Self::Porcelain => "Porcelain",
            Self::Bronze => "Bronze",
        }
    }

    pub fn from_key(key: &str) -> Self {
        match key {
            "Slate" | "ObsidianPrism" => Self::Slate,
            "Porcelain" | "SwissPorcelain" => Self::Porcelain,
            "Bronze" | "HyperionVault" => Self::Bronze,
            "Sequoia" | "CosmicAurora" => Self::Sequoia,
            _ => Self::Sequoia,
        }
    }

    pub fn default_layout(self) -> LayoutMode {
        match self {
            Self::Sequoia => LayoutMode::MillerColumns,
            Self::Slate => LayoutMode::TreemapList,
            Self::Porcelain => LayoutMode::SwissEditorial,
            Self::Bronze => LayoutMode::DualPane,
        }
    }

    pub fn is_dark(self) -> bool {
        !matches!(self, Self::Porcelain)
    }

    pub fn highlighter_theme(self) -> iced::highlighter::Theme {
        if self.is_dark() {
            iced::highlighter::Theme::Base16Ocean
        } else {
            iced::highlighter::Theme::InspiredGitHub
        }
    }

    pub fn palette(self) -> Palette {
        self.palette_with_backdrop(false)
    }

    /// When `translucent` is true (Windows 11 Mica / Win10 Acrylic confirmed active),
    /// window background layers use refined alpha so desktop Mica shows through cleanly.
    pub fn palette_with_backdrop(self, translucent: bool) -> Palette {
        let mut p = match self {
            // 1. Sequoia Terracotta (Default Dark — Warm Terracotta #CC6D44 + Bronze Slate #6E7A8C on #141312)
            Self::Sequoia => Palette {
                window_bg: hex(0x141312),
                topbar_bg: hex(0x1B1917),
                subbar_bg: hex(0x171614),
                sidebar_bg: hex(0x171514),
                surface: rgba(30, 28, 26, 0.88),
                surface_elevated: hex(0x262320),
                card_bg: rgba(32, 30, 28, 0.86),
                input_bg: rgba(18, 17, 16, 0.86),
                border: rgba(255, 250, 245, 0.10),
                border_subtle: rgba(255, 250, 245, 0.065),
                text_primary: hex(0xF5F2EE),
                text_secondary: hex(0xB9B2AA),
                text_muted: hex(0x8D857D),
                accent: hex(0xCC6D44),     // Warm Terracotta
                accent_alt: hex(0x6E7A8C), // Bronze Slate
                accent_soft: rgba(204, 109, 68, 0.16),
                accent_border: rgba(204, 109, 68, 0.44),
                accent_fg: hex(0x141312),
                success: hex(0x42C98A),
                success_soft: rgba(66, 201, 138, 0.13),
                warning: hex(0xE8B24A),
                warning_soft: rgba(232, 178, 74, 0.14),
                danger: hex(0xEC6A7A),
                danger_soft: rgba(236, 106, 122, 0.14),
                purple: hex(0xA492F2),
                blue: hex(0x6E7A8C),
                row_hover: rgba(255, 250, 245, 0.05),
                statusbar_bg: hex(0x11100F),
                is_dark: true,
            },
            // 2. Bronze Slate (Cool Graphite Slate + Warm Terracotta Secondary)
            Self::Slate => Palette {
                window_bg: hex(0x131518),
                topbar_bg: hex(0x191C21),
                subbar_bg: hex(0x16181D),
                sidebar_bg: hex(0x15171C),
                surface: rgba(26, 29, 36, 0.88),
                surface_elevated: hex(0x222630),
                card_bg: rgba(29, 32, 40, 0.86),
                input_bg: rgba(16, 18, 22, 0.86),
                border: rgba(240, 244, 252, 0.10),
                border_subtle: rgba(240, 244, 252, 0.065),
                text_primary: hex(0xF1F3F7),
                text_secondary: hex(0xABB3C2),
                text_muted: hex(0x838C9E),
                accent: hex(0x8899B4),     // Satin Slate
                accent_alt: hex(0xCC6D44), // Warm Terracotta
                accent_soft: rgba(136, 153, 180, 0.16),
                accent_border: rgba(136, 153, 180, 0.42),
                accent_fg: hex(0x101318),
                success: hex(0x42C98A),
                success_soft: rgba(66, 201, 138, 0.13),
                warning: hex(0xE8B24A),
                warning_soft: rgba(232, 178, 74, 0.14),
                danger: hex(0xEC6A7A),
                danger_soft: rgba(236, 106, 122, 0.14),
                purple: hex(0xB497F5),
                blue: hex(0x6E7A8C),
                row_hover: rgba(240, 244, 252, 0.05),
                statusbar_bg: hex(0x101215),
                is_dark: true,
            },
            // 3. Warm Porcelain (Light — #F6F4F1 + Deep Terracotta #B55830 + Bronze Slate)
            Self::Porcelain => Palette {
                window_bg: hex(0xF6F4F1),
                topbar_bg: hex(0xFAF8F5),
                subbar_bg: hex(0xF1EEE9),
                sidebar_bg: hex(0xF0EDE8),
                surface: rgba(255, 255, 255, 0.90),
                surface_elevated: hex(0xFFFFFF),
                card_bg: rgba(255, 255, 255, 0.88),
                input_bg: hex(0xEDE9E3),
                border: rgba(28, 24, 21, 0.11),
                border_subtle: rgba(28, 24, 21, 0.07),
                text_primary: hex(0x1A1816),
                text_secondary: hex(0x524D48),
                text_muted: hex(0x726C65),
                accent: hex(0xB55830),     // Deep Warm Terracotta
                accent_alt: hex(0x556275), // Deep Bronze Slate (from #6E7A8C)
                accent_soft: rgba(181, 88, 48, 0.11),
                accent_border: rgba(181, 88, 48, 0.34),
                accent_fg: hex(0xFFFFFF),
                success: hex(0x157A4B),
                success_soft: rgba(21, 122, 75, 0.10),
                warning: hex(0x9E5506),
                warning_soft: rgba(158, 85, 6, 0.11),
                danger: hex(0xBE2929),
                danger_soft: rgba(190, 41, 41, 0.10),
                purple: hex(0x6D3CD4),
                blue: hex(0x556275),
                row_hover: rgba(28, 24, 21, 0.045),
                statusbar_bg: hex(0xFAF8F5),
                is_dark: false,
            },
            // 4. Vault Bronze (Deep Charcoal Bronze + Satin Vault Gold & Bronze Slate)
            Self::Bronze => Palette {
                window_bg: hex(0x141311),
                topbar_bg: hex(0x1B1915),
                subbar_bg: hex(0x171512),
                sidebar_bg: hex(0x161411),
                surface: rgba(30, 27, 23, 0.88),
                surface_elevated: hex(0x26221D),
                card_bg: rgba(32, 29, 25, 0.86),
                input_bg: rgba(18, 16, 14, 0.86),
                border: rgba(255, 250, 242, 0.10),
                border_subtle: rgba(255, 250, 242, 0.065),
                text_primary: hex(0xF5F2EC),
                text_secondary: hex(0xB9B2A7),
                text_muted: hex(0x8E867B),
                accent: hex(0xD8A852),
                accent_alt: hex(0x6E7A8C),
                accent_soft: rgba(216, 168, 82, 0.16),
                accent_border: rgba(216, 168, 82, 0.42),
                accent_fg: hex(0x181308),
                success: hex(0x42C98A),
                success_soft: rgba(66, 201, 138, 0.13),
                warning: hex(0xE8B24A),
                warning_soft: rgba(232, 178, 74, 0.14),
                danger: hex(0xEC6A7A),
                danger_soft: rgba(236, 106, 122, 0.14),
                purple: hex(0x9587E8),
                blue: hex(0x6E7A8C),
                row_hover: rgba(255, 250, 242, 0.05),
                statusbar_bg: hex(0x11100E),
                is_dark: true,
            },
        };

        if translucent {
            let win_a = if p.is_dark { 0.76 } else { 0.80 };
            let bar_a = if p.is_dark { 0.82 } else { 0.88 };
            p.window_bg = with_alpha(p.window_bg, win_a);
            p.topbar_bg = with_alpha(p.topbar_bg, bar_a);
            p.subbar_bg = with_alpha(p.subbar_bg, win_a);
            p.sidebar_bg = with_alpha(p.sidebar_bg, win_a);
            p.statusbar_bg = with_alpha(p.statusbar_bg, bar_a);
        }
        p
    }

    pub fn iced_theme(self) -> Theme {
        let p = self.palette();
        Theme::custom(
            self.name().to_string(),
            iced::theme::Palette {
                background: p.window_bg,
                text: p.text_primary,
                primary: p.accent,
                success: p.success,
                warning: p.warning,
                danger: p.danger,
            },
        )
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
    pub topbar_bg: Color,
    pub subbar_bg: Color,
    pub sidebar_bg: Color,
    pub surface: Color,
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
    pub accent_fg: Color,
    pub success: Color,
    pub success_soft: Color,
    pub warning: Color,
    pub warning_soft: Color,
    pub danger: Color,
    pub danger_soft: Color,
    pub purple: Color,
    pub blue: Color,
    pub row_hover: Color,
    pub statusbar_bg: Color,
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

pub fn bar_style(bg: Color, border_color: Color) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(bg)),
        border: Border {
            color: border_color,
            width: 1.0,
            radius: 0.0.into(),
        },
        ..Default::default()
    }
}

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

pub fn elevated_card_style(p: Palette, radius: f32) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(p.card_bg)),
        border: Border {
            color: p.border,
            width: 1.0,
            radius: radius.into(),
        },
        shadow: Shadow {
            color: if p.is_dark {
                rgba(0, 0, 0, 0.34)
            } else {
                rgba(15, 23, 42, 0.07)
            },
            offset: Vector::new(0.0, 4.0),
            blur_radius: 14.0,
        },
        ..Default::default()
    }
}

pub fn modal_card_style(p: Palette) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(p.surface_elevated)),
        border: Border {
            color: p.accent_border,
            width: 1.2,
            radius: 15.0.into(),
        },
        shadow: Shadow {
            color: rgba(0, 0, 0, 0.65),
            offset: Vector::new(0.0, 18.0),
            blur_radius: 44.0,
        },
        ..Default::default()
    }
}

pub fn primary_button(p: Palette, radius: f32) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let lift = |c: Color, delta: f32| {
            Color::from_rgba(
                (c.r + delta).clamp(0.0, 1.0),
                (c.g + delta).clamp(0.0, 1.0),
                (c.b + delta).clamp(0.0, 1.0),
                c.a,
            )
        };
        let (top, bottom) = match status {
            button::Status::Hovered => (lift(p.accent, 0.06), lift(p.accent, 0.01)),
            button::Status::Pressed => (lift(p.accent, -0.04), lift(p.accent, -0.08)),
            button::Status::Disabled => (with_alpha(p.accent, 0.38), with_alpha(p.accent, 0.38)),
            _ => {
                if p.is_dark {
                    (lift(p.accent, 0.04), p.accent)
                } else {
                    (p.accent, lift(p.accent, -0.05))
                }
            }
        };
        let satin = Background::Gradient(Gradient::Linear(
            Linear::new(Radians(std::f32::consts::PI))
                .add_stop(0.0, top)
                .add_stop(1.0, bottom),
        ));
        button::Style {
            background: Some(satin),
            text_color: p.accent_fg,
            border: Border {
                color: with_alpha(Color::WHITE, if p.is_dark { 0.22 } else { 0.16 }),
                width: 1.0,
                radius: radius.into(),
            },
            shadow: Shadow {
                color: rgba(0, 0, 0, if p.is_dark { 0.28 } else { 0.12 }),
                offset: Vector::new(0.0, 2.0),
                blur_radius: 6.0,
            },
            ..Default::default()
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
            button::Status::Disabled => with_alpha(p.card_bg, 0.45),
            _ => p.card_bg,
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
                    _ => p.border,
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
                if p.is_dark { p.accent_soft } else { p.surface },
                if p.is_dark { p.accent } else { p.text_primary },
                if p.is_dark { p.accent_border } else { p.border },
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
                p.accent_soft,
                p.accent_border,
                if p.is_dark {
                    Color::WHITE
                } else {
                    p.text_primary
                },
            )
        } else if parent_active {
            (p.row_hover, p.border_subtle, p.text_primary)
        } else {
            let hover_bg = match status {
                button::Status::Hovered => p.row_hover,
                button::Status::Pressed => with_alpha(p.accent, 0.10),
                _ => Color::TRANSPARENT,
            };
            (hover_bg, Color::TRANSPARENT, p.text_secondary)
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: fg,
            border: Border {
                color: border_col,
                width: if selected || parent_active { 1.0 } else { 0.0 },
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
                _ => p.border,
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
        s.vertical_rail.scroller.background = Background::Color(with_alpha(p.text_muted, 0.28));
        s.vertical_rail.scroller.border = Border {
            radius: 4.0.into(),
            ..Default::default()
        };
        s.horizontal_rail.background = Some(Background::Color(Color::TRANSPARENT));
        s.horizontal_rail.scroller.background = Background::Color(with_alpha(p.text_muted, 0.28));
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

#[cfg(test)]
mod tests {
    use super::*;

    fn linearize(channel: f32) -> f32 {
        if channel <= 0.04045 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    }

    fn relative_luminance(c: Color) -> f32 {
        0.2126 * linearize(c.r) + 0.7152 * linearize(c.g) + 0.0722 * linearize(c.b)
    }

    fn blend_over(fg: Color, bg: Color) -> Color {
        let a = fg.a.clamp(0.0, 1.0);
        Color::from_rgb(
            fg.r * a + bg.r * (1.0 - a),
            fg.g * a + bg.g * (1.0 - a),
            fg.b * a + bg.b * (1.0 - a),
        )
    }

    fn contrast_ratio(fg: Color, bg: Color) -> f32 {
        let l1 = relative_luminance(fg);
        let l2 = relative_luminance(bg);
        let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn all_four_theme_palettes_meet_wcag_aa_contrast() {
        for preset in ThemePreset::ALL {
            let p = preset.palette();
            let card = blend_over(p.card_bg, p.window_bg);
            let surface = blend_over(p.surface, p.window_bg);
            let input = blend_over(p.input_bg, p.window_bg);

            // Primary body text must exceed WCAG AAA (>= 7.0:1) on every surface
            for (label, bg) in [
                ("window_bg", p.window_bg),
                ("topbar_bg", p.topbar_bg),
                ("subbar_bg", p.subbar_bg),
                ("sidebar_bg", p.sidebar_bg),
                ("statusbar_bg", p.statusbar_bg),
                ("surface_elevated", p.surface_elevated),
                ("surface", surface),
                ("card_bg", card),
                ("input_bg", input),
            ] {
                let cr = contrast_ratio(p.text_primary, bg);
                assert!(
                    cr >= 7.0,
                    "{:?} text_primary on {label} contrast {cr:.2}:1 < 7.0:1",
                    preset
                );
            }

            // Secondary & muted text must satisfy WCAG AA normal text (>= 4.5:1)
            for (label, bg) in [
                ("window_bg", p.window_bg),
                ("topbar_bg", p.topbar_bg),
                ("card_bg", card),
                ("surface", surface),
            ] {
                let sec_cr = contrast_ratio(p.text_secondary, bg);
                assert!(
                    sec_cr >= 4.5,
                    "{:?} text_secondary on {label} contrast {sec_cr:.2}:1 < 4.5:1",
                    preset
                );
                let muted_cr = contrast_ratio(p.text_muted, bg);
                assert!(
                    muted_cr >= 4.5,
                    "{:?} text_muted on {label} contrast {muted_cr:.2}:1 < 4.5:1",
                    preset
                );
            }

            // Primary CTA label ink on accent fill must meet WCAG AA (>= 4.5:1)
            let cta_cr = contrast_ratio(p.accent_fg, p.accent);
            assert!(
                cta_cr >= 4.5,
                "{:?} accent_fg on accent contrast {cta_cr:.2}:1 < 4.5:1",
                preset
            );

            // Brand accent & semantic badges must meet WCAG AA on cards (>= 4.5:1) and >= 3.0:1 UI on window_bg
            let accent_card_cr = contrast_ratio(p.accent, card);
            assert!(
                accent_card_cr >= 4.5,
                "{:?} accent on card_bg contrast {accent_card_cr:.2}:1 < 4.5:1",
                preset
            );
            let accent_win_cr = contrast_ratio(p.accent, p.window_bg);
            assert!(
                accent_win_cr >= 3.0,
                "{:?} accent on window_bg UI contrast {accent_win_cr:.2}:1 < 3.0:1",
                preset
            );
            for (sem_name, sem_col) in [
                ("success", p.success),
                ("warning", p.warning),
                ("danger", p.danger),
            ] {
                let cr_card = contrast_ratio(sem_col, card);
                let cr_win = contrast_ratio(sem_col, p.window_bg);
                assert!(
                    cr_card >= 4.5 && cr_win >= 4.5,
                    "{:?} {sem_name} contrast (card={cr_card:.2}:1, win={cr_win:.2}:1) < 4.5:1",
                    preset
                );
            }
        }
    }
}
