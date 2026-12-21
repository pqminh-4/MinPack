//! MinDesign v3.2 Option 3 — Pro Workstation Welcome Stage:
//! Spatial Frosted Hero Drop Zone, Quick Compression Profile Cards,
//! Clickable Recent Archives, and Debug-Only Sample Generator.

use crate::i18n::{Language, tr};
use crate::message::{Message, PaneSlot};
use crate::state::MinPackApp;
use crate::theme::{
    dock_icon_orb_style, ghost_button, slim_scrollable, with_alpha, workstation_cta_button,
    workstation_pane_style, workstation_row_button, workstation_subcard_style,
};
use crate::views::icons;
use iced::widget::{button, column, container, row, scrollable, space, text};
use iced::{Alignment, Color, Element, Length, Padding};
use minpack_core::CreateFormat;
use minstudio_ui::fonts::{
    DISPLAY_BOLD, DISPLAY_SEMIBOLD, MONO_BOLD, MONO_MEDIUM, UI_MEDIUM, UI_SEMIBOLD,
};
use minstudio_ui::theme::badge_pill_style;
use std::path::PathBuf;

pub fn view_welcome<'a>(app: &'a MinPackApp) -> Element<'a, Message> {
    let p = app.palette();
    let st = app.studio_theme();
    let t = tr(app.lang);
    let is_vi = matches!(app.lang, Language::Vi);

    let hero_emblem = container(icons::logo_icon(30.0, Color::WHITE))
        .width(Length::Fixed(54.0))
        .height(Length::Fixed(54.0))
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .style(dock_icon_orb_style(st, st.accent_from, true));

    #[allow(unused_mut)]
    let mut cta_row = row![
        button(
            row![
                icons::folder_icon(14.5, Color::WHITE),
                text(t.open_archive).font(UI_SEMIBOLD).size(12.5),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .padding(Padding::from([10, 20]))
        .style(workstation_cta_button(st, 999.0))
        .on_press(Message::PickOpenArchive(PaneSlot::Primary)),
        button(
            row![
                icons::plus_icon(13.5, st.accent_text),
                text(t.create_archive).font(UI_SEMIBOLD).size(12.0),
            ]
            .spacing(7)
            .align_y(Alignment::Center),
        )
        .padding(Padding::from([10, 16]))
        .style(ghost_button(p, 999.0))
        .on_press(Message::OpenCreateModal(CreateFormat::ZipZstd)),
        button(
            row![
                icons::lock_icon(13.5, st.warn),
                text(t.create_vault).font(UI_SEMIBOLD).size(12.0),
            ]
            .spacing(7)
            .align_y(Alignment::Center),
        )
        .padding(Padding::from([10, 16]))
        .style(ghost_button(p, 999.0))
        .on_press(Message::OpenCreateModal(CreateFormat::MpkVault)),
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    #[cfg(debug_assertions)]
    {
        cta_row = cta_row.push(
            button(text(t.demo_sample_btn).font(MONO_MEDIUM).size(10.8))
                .padding(Padding::from([10, 14]))
                .style(ghost_button(p, 999.0))
                .on_press(Message::GenerateDemoArchive),
        );
    }

    // Quick Compression Profile Cards (3-column spatial strip)
    let profile_card = |title: &'static str,
                        codec: &'static str,
                        desc: &'static str,
                        accent: Color,
                        format: CreateFormat,
                        level: i32| {
        button(
            column![
                row![
                    text(title)
                        .font(DISPLAY_SEMIBOLD)
                        .size(12.5)
                        .color(st.text_primary),
                    space::horizontal(),
                    container(text(codec).font(MONO_BOLD).size(9.2).color(accent))
                        .padding(Padding::from([2, 7]))
                        .style(badge_pill_style(
                            with_alpha(accent, if st.is_dark { 0.16 } else { 0.12 }),
                            with_alpha(accent, 0.42),
                            accent,
                        )),
                ]
                .align_y(Alignment::Center),
                text(desc)
                    .font(UI_MEDIUM)
                    .size(10.5)
                    .color(st.text_secondary),
            ]
            .spacing(5),
        )
        .width(Length::Fill)
        .padding(12)
        .style(workstation_row_button(st, false, false, false, 13.0))
        .on_press(Message::OpenQuickCompressProfile { format, level })
    };

    let profiles_strip = row![
        profile_card(
            t.ws_profile_zstd,
            "ZSTD · L3",
            if is_vi {
                "Nén ZIP+Zstandard siêu tốc đa nhân"
            } else {
                "High-speed multi-core ZIP+Zstd"
            },
            st.accent_text,
            CreateFormat::ZipZstd,
            3,
        ),
        profile_card(
            t.ws_profile_lzma,
            "7Z · L9",
            if is_vi {
                "Nén Solid 7-Zip tỷ lệ tiết kiệm tối đa"
            } else {
                "Solid 7-Zip maximum compression"
            },
            st.accent_lobe3,
            CreateFormat::SevenZ,
            9,
        ),
        profile_card(
            t.ws_profile_vault,
            "AEAD · v2",
            if is_vi {
                "Két sắt Argon2id + AES-256-GCM 1 MiB"
            } else {
                "Argon2id + AES-256-GCM 1 MiB vault"
            },
            st.warn_text,
            CreateFormat::MpkVault,
            6,
        ),
    ]
    .spacing(10);

    let mut hero_col = column![
        hero_emblem,
        text(t.drop_zone_title)
            .font(DISPLAY_BOLD)
            .size(20.0)
            .color(st.text_primary),
        text(t.drop_zone_sub)
            .font(UI_MEDIUM)
            .size(12.0)
            .color(st.text_secondary),
        container(
            text(t.drop_zone_formats)
                .size(10.5)
                .font(MONO_MEDIUM)
                .color(st.accent_text),
        )
        .padding(Padding::from([5, 12]))
        .style(badge_pill_style(
            st.accent_soft,
            st.accent_border,
            st.accent_text
        )),
        space::vertical().height(4),
        cta_row,
        space::vertical().height(6),
        profiles_strip,
    ]
    .spacing(10)
    .align_x(Alignment::Center);

    // Recent Archives panel (persisted in settings.json!)
    if !app.settings.recent_archives.is_empty() {
        let mut rec_list = column![].spacing(4);
        for rec in app.settings.recent_archives.iter().take(6) {
            let path = PathBuf::from(rec);
            let name = path
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| rec.clone());
            let dir_hint = path
                .parent()
                .map(|d| d.display().to_string())
                .unwrap_or_default();
            rec_list = rec_list.push(
                button(
                    row![
                        icons::file_icon_for_category(
                            minpack_core::FileCategory::ArchivesAndIso,
                            14.0,
                            st.accent_text
                        ),
                        text(name)
                            .font(UI_SEMIBOLD)
                            .size(11.8)
                            .color(st.text_primary),
                        space::horizontal(),
                        text(dir_hint)
                            .size(10.0)
                            .font(MONO_MEDIUM)
                            .color(st.text_muted),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                )
                .width(Length::Fill)
                .padding(Padding::from([7, 10]))
                .style(workstation_row_button(st, false, false, false, 10.0))
                .on_press(Message::OpenArchivePath(
                    path,
                    PaneSlot::Primary,
                    None,
                    None,
                )),
            );
        }

        let recent_box = container(
            column![
                row![
                    text(t.recent_archives_title)
                        .size(9.8)
                        .font(MONO_BOLD)
                        .color(st.text_muted),
                    space::horizontal(),
                    button(
                        text(t.clear_recent_btn)
                            .font(UI_MEDIUM)
                            .size(10.0)
                            .color(st.text_muted)
                    )
                    .padding(Padding::from([2, 8]))
                    .style(ghost_button(p, 999.0))
                    .on_press(Message::ClearRecentArchives),
                ]
                .align_y(Alignment::Center),
                scrollable(rec_list)
                    .height(Length::Shrink)
                    .style(slim_scrollable(p)),
            ]
            .spacing(6),
        )
        .width(Length::Fill)
        .padding(11)
        .style(workstation_subcard_style(st, 13.0));

        hero_col = hero_col.push(space::vertical().height(4)).push(recent_box);
    }

    container(
        scrollable(
            container(hero_col)
                .max_width(780.0)
                .width(Length::Fill)
                .padding(24)
                .style(workstation_pane_style(st, 20.0)),
        )
        .style(slim_scrollable(p)),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .align_x(Alignment::Center)
    .align_y(Alignment::Center)
    .into()
}
