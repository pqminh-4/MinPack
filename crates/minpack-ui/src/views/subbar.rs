//! MinDesign v3.2 Option 3 — Spatial Action Capsules Subbar:
//! Breadcrumb + Nested-Archive RAM Back Chip, Direct Edit Toolbar (+Add / Rename / Delete / Drag Out),
//! In-RAM Encoding Switcher (Auto / UTF-8 / CP1258 / SJIS / TCVN3), Instant Search Filter,
//! and 4-Way Layout Hot-Switch Pill (`Miller`, `Treemap`, `Editorial`, `Dual-Pane`).

use crate::i18n::tr;
use crate::message::{Message, PaneSlot};
use crate::state::{MinPackApp, SEARCH_INPUT_ID, widget_id};
use crate::theme::{
    LayoutMode, danger_button, ghost_button, search_input_style, seg_button, surface_style,
    workstation_subcard_style,
};
use crate::views::icons;
use iced::widget::{button, container, row, scrollable, space, text, text_input};
use iced::{Alignment, Element, Length, Padding};
use minpack_core::EncodingChoice;
use minstudio_ui::fonts::{MONO_MEDIUM, UI_MEDIUM, UI_SEMIBOLD};
use minstudio_ui::theme::{header_pill_style, topbar_style};

pub fn view_subbar<'a>(app: &'a MinPackApp) -> Element<'a, Message> {
    let p = app.palette();
    let st = app.studio_theme();
    let t = tr(app.lang);
    let Some(tab) = app.active_tab() else {
        return space::vertical().height(0).into();
    };
    let busy = app.is_busy();
    let editable = tab.is_editable();
    let has_sel = tab.selection.count() > 0;

    // Capsule 1: Breadcrumb trail + Direct Edit & Drag-Out cluster
    let mut crumbs = row![].spacing(3).align_y(Alignment::Center);
    if !tab.nested_stack.is_empty() {
        crumbs = crumbs.push(
            button(
                text(t.nested_back_parent)
                    .font(UI_SEMIBOLD)
                    .size(10.5)
                    .color(st.warn_text),
            )
            .padding(Padding::from([3, 8]))
            .style(ghost_button(p, 999.0))
            .on_press(Message::PopNestedArchive),
        );
    }

    crumbs = crumbs.push(
        button(text(&tab.title).font(UI_SEMIBOLD).size(11.0))
            .padding(Padding::from([3, 8]))
            .style(seg_button(p, tab.current_dir.is_empty(), 999.0))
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
            crumbs = crumbs.push(icons::chevron_icon(10.5, st.text_muted));
            crumbs = crumbs.push(
                button(text(seg.to_string()).font(UI_MEDIUM).size(11.0))
                    .padding(Padding::from([3, 7]))
                    .style(seg_button(p, target == tab.current_dir, 999.0))
                    .on_press(Message::NavigateDir(PaneSlot::Primary, target)),
            );
        }
    }

    let crumb_scroll = scrollable(crumbs)
        .direction(scrollable::Direction::Horizontal(
            scrollable::Scrollbar::new().width(2).scroller_width(2),
        ))
        .width(Length::Fill);

    let mut edit_row = row![].spacing(4).align_y(Alignment::Center);
    if editable {
        edit_row = edit_row
            .push(
                button(text(t.add_to_archive).font(UI_MEDIUM).size(10.5))
                    .padding(Padding::from([3, 8]))
                    .style(ghost_button(p, 999.0))
                    .on_press_maybe((!busy).then_some(Message::EditAddFiles)),
            )
            .push(
                button(icons::folder_icon(12.0, st.accent_text))
                    .padding(Padding::from([3, 7]))
                    .style(ghost_button(p, 999.0))
                    .on_press_maybe((!busy).then_some(Message::EditAddFolder)),
            );
        if has_sel {
            edit_row = edit_row
                .push(
                    button(
                        row![
                            icons::edit_icon(11.5, st.accent_text),
                            text(t.rename_entry).font(UI_MEDIUM).size(10.0)
                        ]
                        .spacing(4)
                        .align_y(Alignment::Center),
                    )
                    .padding(Padding::from([3, 7]))
                    .style(ghost_button(p, 999.0))
                    .on_press_maybe((!busy).then_some(Message::OpenRenameModal)),
                )
                .push(
                    button(
                        row![
                            icons::trash_icon(11.5, st.danger),
                            text(t.delete_entry).font(UI_MEDIUM).size(10.0)
                        ]
                        .spacing(4)
                        .align_y(Alignment::Center),
                    )
                    .padding(Padding::from([3, 7]))
                    .style(danger_button(p, 999.0))
                    .on_press_maybe((!busy).then_some(Message::EditDeleteSelected)),
                );
        }
    }
    if has_sel {
        edit_row = edit_row.push(
            button(
                row![
                    icons::drag_icon(11.5, st.accent_text),
                    text(t.drag_out_explorer).font(UI_MEDIUM).size(10.0),
                ]
                .spacing(4)
                .align_y(Alignment::Center),
            )
            .padding(Padding::from([3, 8]))
            .style(ghost_button(p, 999.0))
            .on_press_maybe((!busy).then_some(Message::StartDragOutSelected)),
        );
    }

    let crumb_capsule = container(
        row![crumb_scroll, edit_row]
            .spacing(6)
            .align_y(Alignment::Center),
    )
    .padding(Padding::from([4, 9]))
    .width(Length::FillPortion(5))
    .style(workstation_subcard_style(st, 999.0));

    // Capsule 2: Quick In-RAM Encoding Switcher + Instant Search Box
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
            button(text(lbl).size(9.5).font(MONO_MEDIUM))
                .padding(Padding::from([3, 6]))
                .style(seg_button(p, cur_enc == enc, 999.0))
                .on_press_maybe((!busy).then_some(Message::SetEncoding(enc))),
        );
    }
    let enc_pill =
        container(enc_row)
            .padding(2)
            .style(surface_style(p.input_bg, st.border_hairline, 999.0));

    let search = text_input(t.search_placeholder, &app.search_query)
        .id(widget_id(SEARCH_INPUT_ID))
        .on_input(Message::SearchChanged)
        .padding(Padding::from([5, 11]))
        .size(11.2)
        .style(search_input_style(p, 999.0))
        .width(Length::Fixed(180.0));

    // Capsule 3: 4-Way Layout Hot-Switch Pill
    let modes = [
        (LayoutMode::MillerColumns, t.mode_miller),
        (LayoutMode::TreemapList, t.mode_treemap),
        (LayoutMode::SwissEditorial, t.mode_editorial),
        (LayoutMode::DualPane, t.mode_dual),
    ];
    let mut mode_row = row![].spacing(2);
    for (m, lbl) in modes {
        mode_row = mode_row.push(
            button(text(lbl).font(UI_SEMIBOLD).size(10.2))
                .padding(Padding::from([4, 9]))
                .style(seg_button(p, app.layout == m, 999.0))
                .on_press(Message::SelectLayout(m)),
        );
    }
    let mode_pill = container(mode_row)
        .padding(Padding::from([3, 4]))
        .style(header_pill_style(st));

    let bar = row![crumb_capsule, enc_pill, search, mode_pill]
        .spacing(8)
        .align_y(Alignment::Center);

    container(bar)
        .padding(Padding {
            top: 2.0,
            right: 14.0,
            bottom: 6.0,
            left: 14.0,
        })
        .width(Length::Fill)
        .style(topbar_style(st))
        .into()
}
