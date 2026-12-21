//! Shared Sortable & Virtualized File List Widget (handles 500,000+ entries smoothly!).
//! - Clickable column headers: Name, Size, Packed, Ratio, Modified, Status (natural sort + ↑/↓)
//! - Virtual viewport windowing: renders ONLY visible rows + 15-row buffer with exact spacer height
//! - Multi-select Hyperion Amber-Gold highlight + folder click-to-open + `JetBrains Mono` tabular figures

use crate::canvas::category_color;
use crate::i18n::tr;
use crate::message::{Message, PaneSlot};
use crate::state::{MinPackApp, SortColumn};
use crate::theme::{
    format_bytes, format_ratio, format_short_time, seg_button, slim_scrollable, surface_style,
    workstation_row_button,
};
use crate::views::icons;
use iced::widget::{button, column, container, row, scrollable, space, text};
use iced::{Alignment, Element, Length, Padding};
use minstudio_ui::fonts::{MONO_BOLD, MONO_MEDIUM, UI_MEDIUM, UI_SEMIBOLD};

const ROW_STRIDE_PX: f32 = 34.0;
const VIRTUAL_BUFFER_ROWS: usize = 15;

pub fn view_sortable_file_list<'a>(
    app: &'a MinPackApp,
    compact_cols: bool,
) -> Element<'a, Message> {
    let p = app.palette();
    let st = app.studio_theme();
    let t = tr(app.lang);
    let Some(tab) = app.active_tab() else {
        return space::vertical().height(0).into();
    };

    let col_hdr = |label: &'static str, col: SortColumn, width: Length| -> Element<'a, Message> {
        let active = app.sort_col == col;
        let text_str = if active {
            format!("{label} {}", app.sort_dir.arrow())
        } else {
            label.to_string()
        };
        button(text(text_str).size(9.5).font(MONO_BOLD).color(if active {
            st.accent_text
        } else {
            st.text_muted
        }))
        .width(width)
        .padding(Padding::from([4, 6]))
        .style(seg_button(p, active, 6.0))
        .on_press(Message::ToggleSortColumn(col))
        .into()
    };

    let mut header = row![
        col_hdr(t.col_name, SortColumn::Name, Length::FillPortion(5)),
        col_hdr(t.col_raw_size, SortColumn::Size, Length::Fixed(80.0)),
        col_hdr(t.col_packed_size, SortColumn::Packed, Length::Fixed(80.0)),
        col_hdr(t.col_ratio, SortColumn::Ratio, Length::Fixed(62.0)),
    ]
    .spacing(4)
    .align_y(Alignment::Center);

    if !compact_cols {
        header = header
            .push(col_hdr(
                t.col_modified,
                SortColumn::Modified,
                Length::Fixed(116.0),
            ))
            .push(col_hdr(
                t.col_status,
                SortColumn::Status,
                Length::Fixed(84.0),
            ));
    }

    let items = app.cached_items();
    let total = items.len();

    // Virtual window calculation: materialize ONLY visible rows + buffer!
    let first_vis = ((app.file_list_scroll_y / ROW_STRIDE_PX).floor() as usize)
        .saturating_sub(VIRTUAL_BUFFER_ROWS)
        .min(total);
    let visible_count = ((app.file_list_viewport_h / ROW_STRIDE_PX).ceil() as usize
        + VIRTUAL_BUFFER_ROWS * 2)
        .max(40);
    let end_vis = (first_vis + visible_count).min(total);

    let top_spacer = (first_vis as f32) * ROW_STRIDE_PX;
    let bottom_spacer = (total.saturating_sub(end_vis) as f32) * ROW_STRIDE_PX;

    let mut list_col = column![].spacing(2);
    if !tab.current_dir.is_empty() && app.search_query.is_empty() && app.category_filter.is_none() {
        list_col = list_col.push(
            button(
                row![
                    icons::folder_icon(14.0, st.warn),
                    text("..")
                        .size(11.5)
                        .font(MONO_MEDIUM)
                        .color(st.text_secondary),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding(Padding::from([6, 8]))
            .style(workstation_row_button(st, false, false, false, 9.0))
            .on_press(Message::NavigateParent(PaneSlot::Primary)),
        );
    }

    if top_spacer > 0.0 {
        list_col = list_col.push(space::vertical().height(top_spacer));
    }

    for item in &items[first_vis..end_vis] {
        let selected = tab.selection.is_selected(&item.path);
        let icon: Element<'a, Message> = if item.is_dir {
            icons::folder_icon(15.0, st.warn).into()
        } else {
            let cat = minpack_core::FileCategory::classify(&item.extension, item.encrypted);
            icons::file_icon_for_category(cat, 15.0, category_color(cat, p)).into()
        };

        let mut row_content = row![
            row![
                icon,
                text(&item.name)
                    .font(if selected { UI_SEMIBOLD } else { UI_MEDIUM })
                    .size(11.8)
                    .color(if selected {
                        st.text_primary
                    } else {
                        st.text_secondary
                    }),
            ]
            .spacing(8)
            .align_y(Alignment::Center)
            .width(Length::FillPortion(5)),
            text(if item.is_dir {
                "—".to_string()
            } else {
                format_bytes(item.size)
            })
            .size(10.5)
            .font(MONO_MEDIUM)
            .color(st.text_secondary)
            .width(Length::Fixed(80.0)),
            text(if item.is_dir {
                "—".to_string()
            } else {
                format_bytes(item.compressed_size)
            })
            .size(10.5)
            .font(MONO_MEDIUM)
            .color(st.text_muted)
            .width(Length::Fixed(80.0)),
            text(if item.is_dir {
                "—".to_string()
            } else {
                format_ratio(item.size, item.compressed_size)
            })
            .size(10.5)
            .font(MONO_MEDIUM)
            .color(st.ok_text)
            .width(Length::Fixed(62.0)),
        ]
        .spacing(4)
        .align_y(Alignment::Center);

        if !compact_cols {
            let status_txt = if item.encrypted {
                format!("🔒 {}", item.method)
            } else if item.method.is_empty() {
                "—".to_string()
            } else {
                item.method.clone()
            };
            row_content = row_content
                .push(
                    text(format_short_time(item.modified_ts))
                        .size(10.0)
                        .font(MONO_MEDIUM)
                        .color(st.text_muted)
                        .width(Length::Fixed(116.0)),
                )
                .push(
                    text(status_txt)
                        .size(10.0)
                        .font(MONO_MEDIUM)
                        .color(if item.encrypted {
                            st.warn_text
                        } else {
                            st.text_muted
                        })
                        .width(Length::Fixed(84.0)),
                );
        }

        let msg = if item.is_dir && !app.modifiers.command() && !app.modifiers.shift() {
            Message::NavigateDir(PaneSlot::Primary, item.path.clone())
        } else {
            Message::SelectEntry(PaneSlot::Primary, item.path.clone())
        };

        list_col = list_col.push(
            button(row_content)
                .width(Length::Fill)
                .height(Length::Fixed(ROW_STRIDE_PX - 2.0))
                .padding(Padding::from([5, 8]))
                .style(workstation_row_button(
                    st,
                    selected,
                    !item.is_dir,
                    false,
                    9.0,
                ))
                .on_press(msg),
        );
    }

    if bottom_spacer > 0.0 {
        list_col = list_col.push(space::vertical().height(bottom_spacer));
    }

    column![
        container(header)
            .padding(Padding::from([5, 8]))
            .width(Length::Fill)
            .style(surface_style(p.input_bg, st.border_hairline, 9.0)),
        scrollable(list_col)
            .height(Length::Fill)
            .on_scroll(Message::FileListScrolled)
            .style(slim_scrollable(p)),
    ]
    .spacing(5)
    .height(Length::Fill)
    .into()
}
