//! Responsive Topbar with Horizontally Scrollable Tab Bar (no nested buttons!),
//! Primary Action Buttons, Ed25519 Update Badge, Theme Switcher, Settings, and VI/EN Toggle.

use crate::i18n::tr;
use crate::message::{Message, PaneSlot};
use crate::state::{MinPackApp, UpdateState};
use crate::theme::{
    bar_style, ghost_button, primary_button, seg_button, slim_scrollable, surface_style, with_alpha,
};
use crate::views::icons;
use crate::views::modals::theme_badge_row;
use iced::widget::{button, container, row, scrollable, space, text};
use iced::{Alignment, Element, Font, Length};
use minpack_core::CreateFormat;

pub fn view_topbar<'a>(app: &'a MinPackApp) -> Element<'a, Message> {
    let p = app.palette();
    let t = tr(app.lang);
    let busy = app.is_busy();
    let has_tab = app.active_tab().is_some();

    let brand = row![
        icons::logo_icon(22.0, p.accent),
        text("MinPack")
            .size(14.5)
            .font(Font {
                weight: iced::font::Weight::Bold,
                ..Font::DEFAULT
            })
            .color(p.text_primary),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    // Horizontally scrollable tabs — separate sibling close button (never button-inside-button!)
    let mut tabs_row = row![].spacing(4).align_y(Alignment::Center);
    for (idx, tab) in app.tabs.iter().enumerate() {
        let active = idx == app.active_tab;
        let short_title = if tab.title.chars().count() > 22 {
            format!("{}…", tab.title.chars().take(21).collect::<String>())
        } else {
            tab.title.clone()
        };
        let pill = container(
            row![
                button(
                    row![
                        icons::file_icon_for_category(
                            minpack_core::FileCategory::ArchivesAndIso,
                            12.0,
                            if active { p.accent } else { p.text_muted }
                        ),
                        text(short_title).size(11.5),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
                .padding([4, 8])
                .style(seg_button(p, active, 7.0))
                .on_press(Message::SwitchTab(idx)),
                button(text("×").size(12).color(p.text_muted))
                    .padding([3, 6])
                    .style(seg_button(p, false, 6.0))
                    .on_press(Message::CloseTab(idx)),
            ]
            .spacing(1)
            .align_y(Alignment::Center),
        )
        .padding([1, 2])
        .style(surface_style(
            if active { p.accent_soft } else { p.input_bg },
            if active {
                p.accent_border
            } else {
                p.border_subtle
            },
            8.0,
        ));
        tabs_row = tabs_row.push(pill);
    }

    let tabs_scroll = scrollable(tabs_row)
        .direction(scrollable::Direction::Horizontal(
            scrollable::Scrollbar::new().width(3).scroller_width(3),
        ))
        .width(Length::Fill)
        .style(slim_scrollable(p));

    let open_btn = button(
        row![
            icons::folder_icon(13.0, p.accent),
            text(t.open_archive).size(11.5)
        ]
        .spacing(5)
        .align_y(Alignment::Center),
    )
    .padding([6, 10])
    .style(ghost_button(p, 8.0))
    .on_press_maybe((!busy).then_some(Message::PickOpenArchive(PaneSlot::Primary)));

    let new_btn = button(
        row![
            icons::plus_icon(13.0, p.text_primary),
            text(t.create_archive).size(11.5)
        ]
        .spacing(5)
        .align_y(Alignment::Center),
    )
    .padding([6, 10])
    .style(ghost_button(p, 8.0))
    .on_press_maybe((!busy).then_some(Message::OpenCreateModal(CreateFormat::ZipZstd)));

    let extract_btn = button(
        row![
            icons::extract_icon(13.5, p.accent_fg),
            text(t.smart_extract).size(11.5).font(Font {
                weight: iced::font::Weight::Semibold,
                ..Font::DEFAULT
            }),
        ]
        .spacing(5)
        .align_y(Alignment::Center),
    )
    .padding([6, 12])
    .style(primary_button(p, 8.0))
    .on_press_maybe((has_tab && !busy).then_some(Message::PickSmartExtractAll));

    let ext_opt_btn = button(text("⋯").size(12))
        .padding([6, 8])
        .style(ghost_button(p, 8.0))
        .on_press_maybe(
            (has_tab && !busy).then_some(Message::OpenExtractOptionsModal {
                selected_only: false,
            }),
        );

    let verify_btn = button(icons::shield_icon(14.0, p.success))
        .padding([6, 8])
        .style(ghost_button(p, 8.0))
        .on_press_maybe((has_tab && !busy).then_some(Message::VerifyIntegrity));

    let update_pill: Option<Element<'a, Message>> = match &app.update_state {
        UpdateState::Available { offer, .. } => Some(
            button(
                row![
                    icons::sparkles_icon(12.0, p.success),
                    text(format!("v{}", offer.manifest.version))
                        .size(11)
                        .font(Font::MONOSPACE)
                        .color(p.success),
                ]
                .spacing(4)
                .align_y(Alignment::Center),
            )
            .padding([5, 9])
            .style(move |_, _| iced::widget::button::Style {
                background: Some(iced::Background::Color(p.success_soft)),
                text_color: p.success,
                border: iced::Border {
                    color: with_alpha(p.success, 0.48),
                    width: 1.0,
                    radius: 999.0.into(),
                },
                ..Default::default()
            })
            .on_press(Message::OpenUpdateModal)
            .into(),
        ),
        UpdateState::Downloading { done, total, .. } => {
            let pct = if *total > 0 {
                (*done as f64 / *total as f64 * 100.0).round() as u32
            } else {
                0
            };
            Some(
                button(
                    text(format!("↓ {pct}%"))
                        .size(11)
                        .font(Font::MONOSPACE)
                        .color(p.accent),
                )
                .padding([5, 9])
                .style(ghost_button(p, 999.0))
                .on_press(Message::OpenUpdateModal)
                .into(),
            )
        }
        _ => None,
    };

    let palette_btn = button(text("Ctrl+K").size(10.5).font(Font::MONOSPACE))
        .padding([5, 8])
        .style(ghost_button(p, 7.0))
        .on_press(Message::ToggleCommandPalette);

    let settings_btn = button(icons::settings_icon(14.0, p.text_secondary))
        .padding([6, 8])
        .style(ghost_button(p, 8.0))
        .on_press(Message::OpenSettingsModal);

    let lang_btn = button(text(app.lang.code()).size(11).font(Font::MONOSPACE))
        .padding([5, 8])
        .style(ghost_button(p, 7.0))
        .on_press(Message::ToggleLanguage);

    let mut right_actions = row![open_btn, new_btn, extract_btn, ext_opt_btn, verify_btn]
        .spacing(5)
        .align_y(Alignment::Center);
    if let Some(up) = update_pill {
        right_actions = right_actions.push(up);
    }
    right_actions = right_actions
        .push(theme_badge_row(app))
        .push(palette_btn)
        .push(settings_btn)
        .push(lang_btn);

    let bar = row![
        brand,
        tabs_scroll,
        space::horizontal().width(4),
        right_actions
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    container(bar)
        .padding([8, 14])
        .width(Length::Fill)
        .style(bar_style(p.topbar_bg, p.border_subtle))
        .into()
}
