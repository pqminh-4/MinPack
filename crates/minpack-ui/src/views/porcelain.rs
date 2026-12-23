//! Layout 03 — Swiss Editorial List (Tabular KPI Strip + Interactive Composition Bar,
//! Real RAM Thumbnail Filmstrip, and Full Sortable Virtualized File Table).
//!
//! Paired with the Right Telemetry & Crypto Inspector via `minstudio_ui::workstation_split_frame`.

use crate::canvas::telemetry::CompositionBar;
use crate::i18n::tr;
use crate::message::{Message, PaneSlot};
use crate::state::{MinPackApp, ThumbEntry};
use crate::theme::{
    format_bytes, row_button, surface_style, workstation_pane_style, workstation_subcard_style,
};
use crate::views::file_list::view_sortable_file_list;
use iced::widget::{button, canvas, column, container, image, row, scrollable, space, text};
use iced::{Alignment, ContentFit, Element, Length, Padding};
use minpack_core::{PreviewKind, classify_preview};
use minstudio_ui::fonts::{MONO_BOLD, MONO_MEDIUM, UI_MEDIUM};

pub fn view_porcelain<'a>(app: &'a MinPackApp) -> Element<'a, Message> {
    let p = app.palette();
    let st = app.studio_theme();
    let t = tr(app.lang);
    let Some(tab) = app.active_tab() else {
        return space::vertical().height(0).into();
    };
    let s = &tab.archive.vfs.summary;

    let kpi = |label: &'static str, val: String, accent_col: iced::Color| {
        container(
            column![
                text(label).size(9.0).font(MONO_BOLD).color(st.text_muted),
                text(val).size(15.5).font(MONO_BOLD).color(accent_col),
            ]
            .spacing(2),
        )
        .padding(Padding::from([8, 12]))
        .width(Length::Fill)
        .style(workstation_subcard_style(st, 12.0))
    };

    let kpi_strip = row![
        kpi(
            t.original_size,
            format_bytes(s.total_uncompressed),
            st.text_primary
        ),
        kpi(
            t.compressed_size,
            format_bytes(tab.archive.archive_size),
            st.accent_text
        ),
        kpi(
            t.savings_rate,
            format!("{:.1}%", s.ratio_percent.max(0.0)),
            st.ok_text
        ),
        kpi(
            t.mojibake_title,
            tab.archive.encoding_report.applied_encoding.clone(),
            st.warn_text
        ),
    ]
    .spacing(10);

    let comp_strip = container(
        canvas(CompositionBar {
            stats: tab.analytics.categories(app.hide_junk).to_vec(),
            active_filter: app.category_filter,
            palette: p,
        })
        .width(Length::Fill)
        .height(Length::Fixed(10.0)),
    )
    .padding(3)
    .width(Length::Fill)
    .style(surface_style(p.input_bg, st.border_hairline, 999.0));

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
        .take(10)
        .collect();

    let mut top_col = column![kpi_strip, comp_strip].spacing(8);

    if !media_entries.is_empty() {
        let mut strip = row![].spacing(8).align_y(Alignment::Center);
        for item in media_entries {
            let selected = tab.selection.is_selected(&item.path);
            let key = (tab.path.clone(), item.path.clone());
            let thumb_widget: Element<'a, Message> = match app.thumbnails.get(&key) {
                Some(ThumbEntry::Ready(handle)) => image(handle.clone())
                    .width(Length::Fixed(78.0))
                    .height(Length::Fixed(52.0))
                    .content_fit(ContentFit::Cover)
                    .into(),
                Some(ThumbEntry::Failed) => container(
                    text(t.thumb_unavailable)
                        .size(9.5)
                        .font(MONO_MEDIUM)
                        .color(st.text_muted),
                )
                .width(Length::Fixed(78.0))
                .height(Length::Fixed(52.0))
                .align_x(Alignment::Center)
                .align_y(Alignment::Center)
                .style(surface_style(p.input_bg, st.border_hairline, 6.0))
                .into(),
                None => container(
                    text("RAM…")
                        .size(9.5)
                        .font(MONO_MEDIUM)
                        .color(st.text_muted),
                )
                .width(Length::Fixed(78.0))
                .height(Length::Fixed(52.0))
                .align_x(Alignment::Center)
                .align_y(Alignment::Center)
                .style(surface_style(p.input_bg, st.border_hairline, 6.0))
                .into(),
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
                        text(short_name)
                            .font(UI_MEDIUM)
                            .size(9.5)
                            .color(st.text_secondary),
                    ]
                    .spacing(3)
                    .align_x(Alignment::Center),
                )
                .padding(5)
                .style(row_button(p, selected, false, 9.0))
                .on_press(Message::SelectEntry(PaneSlot::Primary, item.path.clone())),
            );
        }
        let filmstrip = container(
            column![
                text(t.filmstrip_title)
                    .size(9.2)
                    .font(MONO_BOLD)
                    .color(st.text_muted),
                scrollable(strip).direction(scrollable::Direction::Horizontal(
                    scrollable::Scrollbar::new().width(3).scroller_width(3),
                )),
            ]
            .spacing(5),
        )
        .padding(Padding::from([8, 10]))
        .width(Length::Fill)
        .style(workstation_pane_style(st, 14.0));
        top_col = top_col.push(filmstrip);
    }

    let table_card = container(view_sortable_file_list(app, false))
        .padding(11)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(workstation_pane_style(st, 16.0));

    column![top_col, table_card]
        .spacing(10)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}
