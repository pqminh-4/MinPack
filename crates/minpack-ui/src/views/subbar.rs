//! Responsive Subbar: Breadcrumb + Nested-Archive RAM Back Chip, Direct Edit Toolbar
//! (+Add / Rename / Delete / Drag Out), In-RAM Encoding Switcher, Search Box, and Layout Switcher.

use crate::i18n::tr;
use crate::message::{Message, PaneSlot};
use crate::state::{MinPackApp, SEARCH_INPUT_ID, widget_id};
use crate::theme::{
    LayoutMode, bar_style, danger_button, ghost_button, search_input_style, seg_button,
    surface_style,
};
use crate::views::icons;
use iced::widget::{button, container, row, scrollable, space, text, text_input};
use iced::{Alignment, Element, Font, Length};
use minpack_core::EncodingChoice;

pub fn view_subbar<'a>(app: &'a MinPackApp) -> Element<'a, Message> {
    let p = app.palette();
    let t = tr(app.lang);
    let Some(tab) = app.active_tab() else {
        return space::vertical().height(0).into();
    };
    let busy = app.is_busy();
    let editable = tab.is_editable();
    let has_sel = tab.selection.count() > 0;

    // Breadcrumb trail (horizontally scrollable so deep paths never push controls off-screen at 1040px)
    let mut crumbs = row![].spacing(3).align_y(Alignment::Center);
    if !tab.nested_stack.is_empty() {
        crumbs = crumbs.push(
            button(text(t.nested_back_parent).size(11).color(p.warning))
                .padding([4, 8])
                .style(ghost_button(p, 7.0))
                .on_press(Message::PopNestedArchive),
        );
    }

    crumbs = crumbs.push(
        button(text(&tab.title).size(11.5).font(Font {
            weight: iced::font::Weight::Semibold,
            ..Font::DEFAULT
        }))
        .padding([4, 8])
        .style(seg_button(p, tab.current_dir.is_empty(), 7.0))
        .on_press(Message::NavigateDir(PaneSlot::Primary, String::new())),
    );

    if !tab.current_dir.is_empty() {
        let mut accum = String::new();
        for seg in tab.current_dir.split('/').filter(|s| !s.is_empty()) {
            if !accum.is_empty() {
                accum.push('/');
            }
            accum.push_str(seg);
            let target = accum.clone();
            crumbs = crumbs.push(icons::chevron_icon(11.0, p.text_muted));
            crumbs = crumbs.push(
                button(text(seg.to_string()).size(11.5))
                    .padding([4, 7])
                    .style(seg_button(p, target == tab.current_dir, 7.0))
                    .on_press(Message::NavigateDir(PaneSlot::Primary, target)),
            );
        }
    }

    let crumb_scroll = scrollable(crumbs)
        .direction(scrollable::Direction::Horizontal(
            scrollable::Scrollbar::new().width(2).scroller_width(2),
        ))
        .width(Length::FillPortion(3));

    // Direct Edit + Drag-Out cluster
    let mut edit_row = row![].spacing(4).align_y(Alignment::Center);
    if editable {
        edit_row = edit_row
            .push(
                button(text(t.add_to_archive).size(11))
                    .padding([4, 8])
                    .style(ghost_button(p, 7.0))
                    .on_press_maybe((!busy).then_some(Message::EditAddFiles)),
            )
            .push(
                button(icons::folder_icon(12.5, p.accent))
                    .padding([4, 7])
                    .style(ghost_button(p, 7.0))
                    .on_press_maybe((!busy).then_some(Message::EditAddFolder)),
            );
        if has_sel {
            edit_row = edit_row
                .push(
                    button(
                        row![
                            icons::edit_icon(12.0, p.accent),
                            text(t.rename_entry).size(10.5)
                        ]
                        .spacing(4)
                        .align_y(Alignment::Center),
                    )
                    .padding([4, 7])
                    .style(ghost_button(p, 7.0))
                    .on_press_maybe((!busy).then_some(Message::OpenRenameModal)),
                )
                .push(
                    button(
                        row![
                            icons::trash_icon(12.0, p.danger),
                            text(t.delete_entry).size(10.5)
                        ]
                        .spacing(4)
                        .align_y(Alignment::Center),
                    )
                    .padding([4, 7])
                    .style(danger_button(p, 7.0))
                    .on_press_maybe((!busy).then_some(Message::EditDeleteSelected)),
                );
        }
    }
    if has_sel {
        edit_row = edit_row.push(
            button(
                row![
                    icons::drag_icon(12.0, p.accent),
                    text(t.drag_out_explorer).size(10.5),
                ]
                .spacing(4)
                .align_y(Alignment::Center),
            )
            .padding([4, 8])
            .style(ghost_button(p, 7.0))
            .on_press_maybe((!busy).then_some(Message::StartDragOutSelected)),
        );
    }

    // Quick In-RAM Encoding buttons (Auto / UTF-8 / CP1258 / Shift-JIS / TCVN3)
    let cur_enc = tab.archive.encoding_choice;
    let enc_presets = [
        (EncodingChoice::Auto, "Auto"),
        (EncodingChoice::Utf8, "UTF-8"),
        (EncodingChoice::Cp1258, "CP1258"),
        (EncodingChoice::ShiftJis, "SJIS"),
        (EncodingChoice::Tcvn3, "TCVN3"),
    ];
    let mut enc_row = row![].spacing(2);
    for (enc, lbl) in enc_presets {
        enc_row = enc_row.push(
            button(text(lbl).size(10).font(Font::MONOSPACE))
                .padding([3, 6])
                .style(seg_button(p, cur_enc == enc, 6.0))
                .on_press_maybe((!busy).then_some(Message::SetEncoding(enc))),
        );
    }
    let enc_pill =
        container(enc_row)
            .padding(2)
            .style(surface_style(p.input_bg, p.border_subtle, 7.0));

    let search = text_input(t.search_placeholder, &app.search_query)
        .id(widget_id(SEARCH_INPUT_ID))
        .on_input(Message::SearchChanged)
        .padding([5, 10])
        .size(11.5)
        .style(search_input_style(p, 8.0))
        .width(Length::Fixed(185.0));

    let modes = [
        (LayoutMode::MillerColumns, t.mode_miller),
        (LayoutMode::TreemapList, t.mode_treemap),
        (LayoutMode::SwissEditorial, t.mode_editorial),
        (LayoutMode::DualPane, t.mode_dual),
    ];
    let mut mode_row = row![].spacing(2);
    for (m, lbl) in modes {
        mode_row = mode_row.push(
            button(text(lbl).size(10.5))
                .padding([4, 8])
                .style(seg_button(p, app.layout == m, 7.0))
                .on_press(Message::SelectLayout(m)),
        );
    }
    let mode_pill =
        container(mode_row)
            .padding(2)
            .style(surface_style(p.input_bg, p.border_subtle, 8.0));

    let bar = row![crumb_scroll, edit_row, enc_pill, search, mode_pill]
        .spacing(8)
        .align_y(Alignment::Center);

    container(bar)
        .padding([6, 14])
        .width(Length::Fill)
        .style(bar_style(p.subbar_bg, p.border_subtle))
        .into()
}
