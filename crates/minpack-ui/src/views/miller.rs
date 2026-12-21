//! Layout 01 — Pro Workstation Miller Columns (Smart Category Filter Bar + COL 1 ROOT + COL 2 ACTIVE DIR).
//! Paired automatically with the Right Telemetry & Crypto Inspector + Zero-Disk RAM Preview
//! via `minstudio_ui::workstation_split_frame`.

use crate::canvas::category_color;
use crate::i18n::tr;
use crate::message::{Message, PaneSlot};
use crate::state::MinPackApp;
use crate::theme::{
    format_bytes, seg_button, slim_scrollable, surface_style, workstation_pane_style,
    workstation_row_button, workstation_subcard_style,
};
use crate::views::icons;
use iced::widget::{button, column, container, row, scrollable, space, text};
use iced::{Alignment, Element, Length, Padding};
use minpack_core::FileCategory;
use minstudio_ui::fonts::{MONO_BOLD, MONO_MEDIUM, UI_MEDIUM, UI_SEMIBOLD};

pub fn view_miller<'a>(app: &'a MinPackApp) -> Element<'a, Message> {
    let p = app.palette();
    let st = app.studio_theme();
    let t = tr(app.lang);
    let Some(tab) = app.active_tab() else {
        return space::vertical().height(0).into();
    };

    // Compact horizontal Smart Category Filter Strip
    let filters: &[(Option<FileCategory>, &'static str)] = &[
        (None, t.filter_all),
        (Some(FileCategory::DocumentsAndPdf), t.filter_docs),
        (Some(FileCategory::ImagesAndVector), t.filter_images),
        (Some(FileCategory::SourceCode), t.filter_code),
        (Some(FileCategory::Vault), t.filter_vault),
        (Some(FileCategory::ArchivesAndIso), t.filter_archives),
        (Some(FileCategory::Other), t.filter_other),
    ];

    let mut filter_row = row![
        text(t.smart_filters)
            .font(MONO_BOLD)
            .size(9.2)
            .color(st.text_muted),
    ]
    .spacing(5)
    .align_y(Alignment::Center);

    for (cat, lbl) in filters {
        let active = app.category_filter == *cat;
        let dot_col = cat.map(|c| category_color(c, p)).unwrap_or(st.accent_from);
        filter_row = filter_row.push(
            button(
                row![
                    container(space::horizontal())
                        .width(6)
                        .height(6)
                        .style(surface_style(dot_col, iced::Color::TRANSPARENT, 99.0)),
                    text(*lbl).font(UI_MEDIUM).size(10.5),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .padding(Padding::from([4, 9]))
            .style(seg_button(p, active, 999.0))
            .on_press(Message::SetCategoryFilter(*cat)),
        );
    }

    let filter_bar = container(
        scrollable(filter_row)
            .direction(scrollable::Direction::Horizontal(
                scrollable::Scrollbar::new().width(2).scroller_width(2),
            ))
            .style(slim_scrollable(p)),
    )
    .padding(Padding::from([5, 10]))
    .width(Length::Fill)
    .style(workstation_subcard_style(st, 12.0));

    // COL 1 · ROOT
    let root_items = tab.archive.vfs.list_dir("", app.hide_junk);
    let mut root_col = column![
        row![
            text(format!("COL 1 · {}", t.archive_root))
                .font(MONO_BOLD)
                .size(9.5)
                .color(st.text_muted),
            space::horizontal(),
            text(format!("{}", root_items.len()))
                .font(MONO_MEDIUM)
                .size(9.5)
                .color(st.text_muted),
        ]
        .align_y(Alignment::Center),
    ]
    .spacing(5);

    for item in root_items {
        let is_active_root = tab.miller_root_dir.as_deref() == Some(item.path.as_str())
            || tab.current_dir == item.path;
        let selected = tab.selection.is_selected(&item.path);
        let msg = if item.is_dir {
            Message::SelectMillerRootDir(item.path.clone())
        } else {
            Message::SelectEntry(PaneSlot::Primary, item.path.clone())
        };
        let icon: Element<'a, Message> = if item.is_dir {
            icons::folder_icon(14.0, st.warn).into()
        } else {
            let cat = FileCategory::classify(&item.extension, item.encrypted);
            icons::file_icon_for_category(cat, 14.0, category_color(cat, p)).into()
        };
        let display_name = if item.is_dir {
            format!("{}/", item.name)
        } else {
            item.name.clone()
        };
        root_col = root_col.push(
            button(
                row![
                    icon,
                    text(display_name)
                        .font(if is_active_root || selected {
                            UI_SEMIBOLD
                        } else {
                            UI_MEDIUM
                        })
                        .size(11.8),
                    space::horizontal(),
                    if item.is_dir {
                        Element::from(
                            row![
                                text(format_bytes(item.size))
                                    .size(9.8)
                                    .font(MONO_MEDIUM)
                                    .color(st.text_muted),
                                icons::chevron_icon(11.0, st.text_muted),
                            ]
                            .spacing(5)
                            .align_y(Alignment::Center),
                        )
                    } else {
                        Element::from(
                            text(format_bytes(item.size))
                                .size(9.8)
                                .font(MONO_MEDIUM)
                                .color(st.text_muted),
                        )
                    },
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding(Padding::from([8, 10]))
            .style(workstation_row_button(
                st,
                selected,
                !item.is_dir,
                is_active_root,
                11.0,
            ))
            .on_press(msg),
        );
    }

    let miller_left = container(scrollable(root_col).style(slim_scrollable(p)))
        .width(Length::FillPortion(4))
        .height(Length::Fill)
        .padding(12)
        .style(workstation_pane_style(st, 16.0));

    // COL 2 · ACTIVE DIRECTORY / FILTERED RESULTS (uses O(1) cached sorted list!)
    let items = app.cached_items();
    let dir_title = if !app.search_query.trim().is_empty() {
        format!("COL 2 · \"{}\"", app.search_query.trim())
    } else if tab.current_dir.is_empty() {
        format!("COL 2 · /{}/", tab.title)
    } else {
        format!("COL 2 · /{}/", tab.current_dir.to_uppercase())
    };

    let mut mid_col = column![
        row![
            text(dir_title)
                .font(MONO_BOLD)
                .size(9.5)
                .color(st.text_muted),
            space::horizontal(),
            text(format!("{} {}", items.len(), t.files_unit))
                .size(9.8)
                .font(MONO_MEDIUM)
                .color(st.accent_text),
        ]
        .align_y(Alignment::Center),
    ]
    .spacing(5);

    if !tab.current_dir.is_empty() && app.search_query.is_empty() && app.category_filter.is_none() {
        mid_col = mid_col.push(
            button(
                row![
                    icons::folder_icon(14.0, st.warn),
                    text("..").font(MONO_MEDIUM).size(11.5),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding(Padding::from([7, 10]))
            .style(workstation_row_button(st, false, false, false, 11.0))
            .on_press(Message::NavigateParent(PaneSlot::Primary)),
        );
    }

    for item in items.iter().take(400) {
        let selected = tab.selection.is_selected(&item.path);
        let msg = if item.is_dir && !app.modifiers.command() && !app.modifiers.shift() {
            Message::SelectMillerSubDir(item.path.clone())
        } else {
            Message::SelectEntry(PaneSlot::Primary, item.path.clone())
        };
        let icon: Element<'a, Message> = if item.is_dir {
            icons::folder_icon(14.0, st.warn).into()
        } else {
            let cat = FileCategory::classify(&item.extension, item.encrypted);
            icons::file_icon_for_category(cat, 14.0, category_color(cat, p)).into()
        };
        mid_col = mid_col.push(
            button(
                row![
                    icon,
                    text(&item.name)
                        .font(if selected { UI_SEMIBOLD } else { UI_MEDIUM })
                        .size(11.8),
                    space::horizontal(),
                    text(if item.is_dir {
                        "DIR".to_string()
                    } else {
                        format_bytes(item.size)
                    })
                    .size(10.0)
                    .font(MONO_MEDIUM)
                    .color(if selected && !item.is_dir {
                        st.warn_text
                    } else {
                        st.text_muted
                    }),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding(Padding::from([8, 10]))
            .style(workstation_row_button(
                st,
                selected,
                !item.is_dir,
                false,
                11.0,
            ))
            .on_press(msg),
        );
    }

    let miller_mid = container(scrollable(mid_col).style(slim_scrollable(p)))
        .width(Length::FillPortion(6))
        .height(Length::Fill)
        .padding(12)
        .style(workstation_pane_style(st, 16.0));

    column![
        filter_bar,
        row![miller_left, miller_mid]
            .spacing(12)
            .height(Length::Fill),
    ]
    .spacing(10)
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}
