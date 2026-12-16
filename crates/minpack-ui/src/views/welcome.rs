//! Welcome Screen with Animated WGSL Backdrop, Quick Archive/Vault Actions,
//! Clickable Recent Archives, and Debug-Only Sample Generator (hidden in release builds!).

use crate::i18n::tr;
use crate::message::{Message, PaneSlot};
use crate::shader::prism_bg::PrismBackdrop;
use crate::state::MinPackApp;
use crate::theme::{
    elevated_card_style, ghost_button, primary_button, row_button, slim_scrollable, surface_style,
    with_alpha,
};
use crate::views::icons;
use iced::widget::{button, column, container, row, scrollable, shader, space, stack, text};
use iced::{Alignment, Element, Font, Length};
use minpack_core::CreateFormat;
use std::path::PathBuf;

pub fn view_welcome<'a>(app: &'a MinPackApp) -> Element<'a, Message> {
    let p = app.palette();
    let t = tr(app.lang);

    let bg_shader = shader(PrismBackdrop::new(app.shader_time, app.theme))
        .width(Length::Fill)
        .height(Length::Fill);

    #[allow(unused_mut)]
    let mut cta_row = row![
        button(
            row![
                icons::folder_icon(15.0, p.accent_fg),
                text(t.open_archive).size(13).font(Font {
                    weight: iced::font::Weight::Bold,
                    ..Font::DEFAULT
                }),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .padding([10, 20])
        .style(primary_button(p, 10.0))
        .on_press(Message::PickOpenArchive(PaneSlot::Primary)),
        button(
            row![
                icons::plus_icon(14.0, p.accent),
                text(t.create_archive).size(12.5)
            ]
            .spacing(7)
            .align_y(Alignment::Center),
        )
        .padding([10, 16])
        .style(ghost_button(p, 10.0))
        .on_press(Message::OpenCreateModal(CreateFormat::ZipZstd)),
        button(
            row![
                icons::lock_icon(14.0, p.warning),
                text(t.create_vault).size(12.5)
            ]
            .spacing(7)
            .align_y(Alignment::Center),
        )
        .padding([10, 16])
        .style(ghost_button(p, 10.0))
        .on_press(Message::OpenCreateModal(CreateFormat::MpkVault)),
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    #[cfg(debug_assertions)]
    {
        cta_row = cta_row.push(
            button(text(t.demo_sample_btn).size(11.5))
                .padding([10, 14])
                .style(ghost_button(p, 10.0))
                .on_press(Message::GenerateDemoArchive),
        );
    }

    let mut card_col = column![
        icons::logo_icon(54.0, p.accent),
        text(t.drop_zone_title)
            .size(21)
            .font(Font {
                weight: iced::font::Weight::Bold,
                ..Font::DEFAULT
            })
            .color(p.text_primary),
        text(t.drop_zone_sub).size(12.5).color(p.text_secondary),
        container(
            text(t.drop_zone_formats)
                .size(11)
                .font(Font::MONOSPACE)
                .color(p.accent),
        )
        .padding([6, 12])
        .style(surface_style(p.accent_soft, p.accent_border, 999.0)),
        space::vertical().height(6),
        cta_row,
    ]
    .spacing(11)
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
                            p.accent
                        ),
                        text(name)
                            .size(12)
                            .font(Font {
                                weight: iced::font::Weight::Semibold,
                                ..Font::DEFAULT
                            })
                            .color(p.text_primary),
                        space::horizontal(),
                        text(dir_hint)
                            .size(10.5)
                            .font(Font::MONOSPACE)
                            .color(p.text_muted),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                )
                .width(Length::Fill)
                .padding([6, 10])
                .style(row_button(p, false, false, 8.0))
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
                        .size(10.5)
                        .font(Font {
                            weight: iced::font::Weight::Bold,
                            ..Font::DEFAULT
                        })
                        .color(p.text_muted),
                    space::horizontal(),
                    button(text(t.clear_recent_btn).size(10.5).color(p.text_muted))
                        .padding([2, 6])
                        .style(ghost_button(p, 6.0))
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
        .padding(12)
        .style(surface_style(
            with_alpha(p.input_bg, 0.85),
            p.border_subtle,
            11.0,
        ));

        card_col = card_col.push(space::vertical().height(8)).push(recent_box);
    }

    let hero = container(card_col)
        .width(Length::Fixed(720.0))
        .padding(28)
        .style(elevated_card_style(p, 18.0));

    let centered = container(hero)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center);

    stack![bg_shader, centered]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}
