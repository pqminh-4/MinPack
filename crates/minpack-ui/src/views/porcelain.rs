//! Layout 03 — Swiss Porcelain (Editorial Light + Interactive Composition Bar
//! + Real RAM Thumbnail Filmstrip + Full Sortable Virtualized Table + Preview).

use crate::canvas::telemetry::CompositionBar;
use crate::i18n::tr;
use crate::message::{Message, PaneSlot};
use crate::state::MinPackApp;
use crate::theme::{elevated_card_style, format_bytes, row_button, slim_scrollable, surface_style};
use crate::views::file_list::view_sortable_file_list;
use crate::views::preview_pane::{view_inspector_actions, view_mojibake_card, view_preview_body};
use iced::widget::{button, canvas, column, container, image, row, scrollable, space, text};
use iced::{Alignment, ContentFit, Element, Font, Length};
use minpack_core::{PreviewKind, classify_preview};

pub fn view_porcelain<'a>(app: &'a MinPackApp) -> Element<'a, Message> {
    let p = app.palette();
    let t = tr(app.lang);
    let Some(tab) = app.active_tab() else {
        return space::vertical().height(0).into();
    };
    let s = &tab.archive.vfs.summary;

    let kpi = |label: &'static str, val: String, accent_col: iced::Color| {
        container(
            column![
                text(label)
                    .size(9.5)
                    .font(Font {
                        weight: iced::font::Weight::Bold,
                        ..Font::DEFAULT
                    })
                    .color(p.text_muted),
                text(val)
                    .size(16)
                    .font(Font {
                        weight: iced::font::Weight::Bold,
                        ..Font::DEFAULT
                    })
                    .color(accent_col),
            ]
            .spacing(2),
        )
        .padding([8, 14])
        .width(Length::Fill)
        .style(surface_style(p.card_bg, p.border_subtle, 10.0))
    };

    let kpi_strip = row![
        kpi(
            t.original_size,
            format_bytes(s.total_uncompressed),
            p.text_primary
        ),
        kpi(
            t.compressed_size,
            format_bytes(tab.archive.archive_size),
            p.accent_alt
        ),
        kpi(
            t.savings_rate,
            format!("{:.1}%", s.ratio_percent.max(0.0)),
            p.success
        ),
        kpi(
            t.mojibake_title,
            tab.archive.encoding_report.applied_encoding.clone(),
            p.accent
        ),
    ]
    .spacing(10);

    let comp_strip = container(
        canvas(CompositionBar {
            stats: tab.archive.vfs.category_breakdown(app.hide_junk),
            active_filter: app.category_filter,
            palette: p,
        })
        .width(Length::Fill)
        .height(Length::Fixed(10.0)),
    )
    .padding(3)
    .width(Length::Fill)
    .style(surface_style(p.input_bg, p.border_subtle, 999.0));

    // Real RAM Thumbnail Filmstrip for image/SVG/PDF entries in current folder
    let media_entries: Vec<_> = tab
        .archive
        .vfs
        .list_dir(&tab.current_dir, app.hide_junk)
        .into_iter()
        .filter(|n| {
            !n.is_dir
                && matches!(
                    classify_preview(&n.name, &[]).0,
                    PreviewKind::Image | PreviewKind::Pdf
                )
        })
        .take(8)
        .collect();

    let mut top_col = column![kpi_strip, comp_strip].spacing(8);

    if !media_entries.is_empty() {
        let mut strip = row![].spacing(8).align_y(Alignment::Center);
        for item in media_entries {
            let selected = tab.selection.is_selected(&item.path);
            let key = (tab.path.clone(), item.path.clone());
            let thumb_widget: Element<'a, Message> = if let Some(handle) = app.thumbnails.get(&key)
            {
                image(handle.clone())
                    .width(Length::Fixed(78.0))
                    .height(Length::Fixed(52.0))
                    .content_fit(ContentFit::Cover)
                    .into()
            } else {
                container(
                    text("RAM…")
                        .size(9.5)
                        .font(Font::MONOSPACE)
                        .color(p.text_muted),
                )
                .width(Length::Fixed(78.0))
                .height(Length::Fixed(52.0))
                .align_x(Alignment::Center)
                .align_y(Alignment::Center)
                .style(surface_style(p.input_bg, p.border_subtle, 6.0))
                .into()
            };

            let short_name = if item.name.chars().count() > 12 {
                format!("{}…", item.name.chars().take(11).collect::<String>())
            } else {
                item.name.clone()
            };
            strip = strip.push(
                button(
                    column![
                        thumb_widget,
                        text(short_name).size(9.5).color(p.text_secondary),
                    ]
                    .spacing(3)
                    .align_x(Alignment::Center),
                )
                .padding(5)
                .style(row_button(p, selected, false, 8.0))
                .on_press(Message::SelectEntry(PaneSlot::Primary, item.path.clone())),
            );
        }
        let filmstrip = container(
            column![
                text(t.filmstrip_title)
                    .size(9.5)
                    .font(Font {
                        weight: iced::font::Weight::Bold,
                        ..Font::DEFAULT
                    })
                    .color(p.text_muted),
                scrollable(strip).direction(scrollable::Direction::Horizontal(
                    scrollable::Scrollbar::new().width(3).scroller_width(3),
                )),
            ]
            .spacing(5),
        )
        .padding([8, 10])
        .width(Length::Fill)
        .style(surface_style(p.card_bg, p.border_subtle, 11.0));
        top_col = top_col.push(filmstrip);
    }

    let table_card = container(view_sortable_file_list(app, false))
        .padding(10)
        .width(Length::FillPortion(6))
        .height(Length::Fill)
        .style(elevated_card_style(p, 12.0));

    let preview_card = container(
        column![
            scrollable(
                column![view_preview_body(app, false), view_mojibake_card(app)].spacing(10),
            )
            .height(Length::Fill)
            .style(slim_scrollable(p)),
            view_inspector_actions(app),
        ]
        .spacing(10),
    )
    .padding(12)
    .width(Length::FillPortion(4))
    .height(Length::Fill)
    .style(elevated_card_style(p, 12.0));

    container(
        column![
            top_col,
            row![table_card, preview_card]
                .spacing(12)
                .height(Length::Fill),
        ]
        .spacing(10)
        .height(Length::Fill),
    )
    .padding(12)
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}
