//! Layout 01 — Pro Workstation 3-Column Miller Browser:
//! Smart Category Filter Bar + COL 1 (Parent / Root) + COL 2 (Active Dir / Search) + COL 3 (Selected Subdir / Quick Inspect).
//! Paired automatically with the Right Telemetry & Crypto Inspector via `minstudio_ui::workstation_split_frame`.

use crate::canvas::category_color;
use crate::i18n::tr;
use crate::message::{Message, PaneSlot};
use crate::state::{ContextMenuTarget, MinPackApp, PreviewState};
use crate::theme::{
    format_bytes, format_ratio, format_short_time, ghost_button, seg_button, slim_scrollable,
    surface_style, workstation_pane_style, workstation_row_button, workstation_subcard_style,
};
use crate::views::icons;
use iced::widget::{button, column, container, mouse_area, row, scrollable, space, text};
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

    // COL 1 · PARENT / ROOT (tracks parent folder when nested deep!)
    let parent_dir = match tab.current_dir.rfind('/') {
        Some(idx) => &tab.current_dir[..idx],
        None => "",
    };
    let col1_items = tab.archive.vfs.list_dir(parent_dir, app.hide_junk);
    let col1_header = if parent_dir.is_empty() {
        format!("COL 1 · {}", t.archive_root)
    } else {
        format!("COL 1 · /{parent_dir}/")
    };
    let mut root_col = column![
        row![
            text(col1_header)
                .font(MONO_BOLD)
                .size(9.5)
                .color(st.text_muted),
            space::horizontal(),
            text(format!("{}", col1_items.len()))
                .font(MONO_MEDIUM)
                .size(9.5)
                .color(st.text_muted),
        ]
        .align_y(Alignment::Center),
    ]
    .spacing(5);

    for item in col1_items.into_iter().take(400) {
        let is_active_root = tab.current_dir == item.path
            || (parent_dir.is_empty()
                && tab.miller_root_dir.as_deref() == Some(item.path.as_str()));
        let selected = tab.selection.is_selected(&item.path);
        let msg = if item.is_dir {
            if parent_dir.is_empty() {
                Message::SelectMillerRootDir(item.path.clone())
            } else {
                Message::SelectMillerSubDir(item.path.clone())
            }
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
        let row_btn = button(
            row![
                icon,
                text(display_name)
                    .font(if is_active_root || selected {
                        UI_SEMIBOLD
                    } else {
                        UI_MEDIUM
                    })
                    .size(11.4),
                space::horizontal(),
                if item.is_dir {
                    Element::from(
                        row![
                            text(format_bytes(item.size))
                                .size(9.5)
                                .font(MONO_MEDIUM)
                                .color(st.text_muted),
                            icons::chevron_icon(10.5, st.text_muted),
                        ]
                        .spacing(4)
                        .align_y(Alignment::Center),
                    )
                } else {
                    Element::from(
                        text(format_bytes(item.size))
                            .size(9.5)
                            .font(MONO_MEDIUM)
                            .color(st.text_muted),
                    )
                },
            ]
            .spacing(7)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding(Padding::from([7, 9]))
        .style(workstation_row_button(
            st,
            selected,
            !item.is_dir,
            is_active_root,
            10.0,
        ))
        .on_press(msg);

        root_col = root_col.push(mouse_area(row_btn).on_right_press(Message::OpenContextMenu(
            ContextMenuTarget::Entry {
                slot: PaneSlot::Primary,
                path: item.path.clone(),
                is_dir: item.is_dir,
            },
        )));
    }

    let miller_left = container(scrollable(root_col).style(slim_scrollable(p)))
        .width(Length::FillPortion(3))
        .height(Length::Fill)
        .padding(11)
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
            .style(workstation_row_button(st, false, false, false, 10.0))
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
        let row_btn = button(
            row![
                icon,
                text(&item.name)
                    .font(if selected { UI_SEMIBOLD } else { UI_MEDIUM })
                    .size(11.5),
                space::horizontal(),
                text(if item.is_dir {
                    "DIR".to_string()
                } else {
                    format_bytes(item.size)
                })
                .size(9.8)
                .font(MONO_MEDIUM)
                .color(if selected && !item.is_dir {
                    st.warn_text
                } else {
                    st.text_muted
                }),
            ]
            .spacing(7)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding(Padding::from([7, 9]))
        .style(workstation_row_button(
            st,
            selected,
            !item.is_dir,
            false,
            10.0,
        ))
        .on_press(msg);

        mid_col = mid_col.push(mouse_area(row_btn).on_right_press(Message::OpenContextMenu(
            ContextMenuTarget::Entry {
                slot: PaneSlot::Primary,
                path: item.path.clone(),
                is_dir: item.is_dir,
            },
        )));
    }

    if items.len() > 400 {
        mid_col = mid_col.push(
            container(
                text(t.miller_truncated_note)
                    .font(UI_MEDIUM)
                    .size(10.0)
                    .color(st.warn_text),
            )
            .padding(Padding::from([6, 8]))
            .width(Length::Fill)
            .style(surface_style(st.warn_bg, st.border_hairline, 8.0)),
        );
    }

    let miller_mid = container(scrollable(mid_col).style(slim_scrollable(p)))
        .width(Length::FillPortion(4))
        .height(Length::Fill)
        .padding(11)
        .style(workstation_pane_style(st, 16.0));

    // COL 3 · SELECTED SUBDIR CHILDREN OR QUICK FILE INSPECT CARD
    let sel_item = tab
        .selection
        .primary
        .as_deref()
        .and_then(|path| tab.archive.vfs.get_by_path(path));

    let col3_content: Element<'a, Message> = match sel_item {
        Some(item) if item.is_dir => {
            let sub_children = tab.archive.vfs.list_dir(&item.path, app.hide_junk);
            let mut sub_col = column![
                row![
                    text(format!("COL 3 · /{}/", item.name))
                        .font(MONO_BOLD)
                        .size(9.5)
                        .color(st.accent_text),
                    space::horizontal(),
                    text(format!("{}", sub_children.len()))
                        .font(MONO_MEDIUM)
                        .size(9.5)
                        .color(st.text_muted),
                ]
                .align_y(Alignment::Center),
            ]
            .spacing(5);
            for child in sub_children.into_iter().take(400) {
                let c_icon: Element<'a, Message> = if child.is_dir {
                    icons::folder_icon(13.5, st.warn).into()
                } else {
                    let cat = FileCategory::classify(&child.extension, child.encrypted);
                    icons::file_icon_for_category(cat, 13.5, category_color(cat, p)).into()
                };
                let c_msg = if child.is_dir {
                    Message::SelectMillerSubDir(child.path.clone())
                } else {
                    Message::SelectEntry(PaneSlot::Primary, child.path.clone())
                };
                sub_col = sub_col.push(
                    button(
                        row![
                            c_icon,
                            text(child.name).font(UI_MEDIUM).size(11.2),
                            space::horizontal(),
                            text(if child.is_dir {
                                "DIR".to_string()
                            } else {
                                format_bytes(child.size)
                            })
                            .size(9.5)
                            .font(MONO_MEDIUM)
                            .color(st.text_muted),
                        ]
                        .spacing(7)
                        .align_y(Alignment::Center),
                    )
                    .width(Length::Fill)
                    .padding(Padding::from([6, 8]))
                    .style(workstation_row_button(st, false, !child.is_dir, false, 9.0))
                    .on_press(c_msg),
                );
            }
            scrollable(sub_col).style(slim_scrollable(p)).into()
        }
        Some(item) => {
            let cat = FileCategory::classify(&item.extension, item.encrypted);
            let is_image_preview = matches!(app.preview, PreviewState::Image { .. });
            let mut card = column![
                text(t.miller_col3_preview)
                    .font(MONO_BOLD)
                    .size(9.5)
                    .color(st.text_muted),
                row![
                    icons::file_icon_for_category(cat, 22.0, category_color(cat, p)),
                    column![
                        text(&item.name)
                            .font(UI_SEMIBOLD)
                            .size(12.2)
                            .color(st.text_primary),
                        text(&item.path)
                            .font(MONO_MEDIUM)
                            .size(9.3)
                            .color(st.text_muted),
                    ]
                    .spacing(2),
                ]
                .spacing(9)
                .align_y(Alignment::Center),
                container(
                    column![
                        row![
                            text(t.col_raw_size)
                                .font(MONO_MEDIUM)
                                .size(9.5)
                                .color(st.text_muted),
                            space::horizontal(),
                            text(format_bytes(item.size))
                                .font(MONO_BOLD)
                                .size(10.5)
                                .color(st.text_primary),
                        ],
                        row![
                            text(t.col_packed_size)
                                .font(MONO_MEDIUM)
                                .size(9.5)
                                .color(st.text_muted),
                            space::horizontal(),
                            text(format!(
                                "{} ({})",
                                format_bytes(item.compressed_size),
                                format_ratio(item.size, item.compressed_size)
                            ))
                            .font(MONO_MEDIUM)
                            .size(10.2)
                            .color(st.ok_text),
                        ],
                        row![
                            text(t.col_modified)
                                .font(MONO_MEDIUM)
                                .size(9.5)
                                .color(st.text_muted),
                            space::horizontal(),
                            text(format_short_time(item.modified_ts))
                                .font(MONO_MEDIUM)
                                .size(9.8)
                                .color(st.text_secondary),
                        ],
                        row![
                            text(t.col_status)
                                .font(MONO_MEDIUM)
                                .size(9.5)
                                .color(st.text_muted),
                            space::horizontal(),
                            text(if item.method.is_empty() {
                                tab.archive.driver.format().display_name().to_string()
                            } else {
                                item.method.clone()
                            })
                            .font(MONO_MEDIUM)
                            .size(9.8)
                            .color(if item.encrypted {
                                st.warn_text
                            } else {
                                st.accent_text
                            }),
                        ],
                    ]
                    .spacing(6),
                )
                .padding(10)
                .width(Length::Fill)
                .style(workstation_subcard_style(st, 11.0)),
            ]
            .spacing(10);

            let mut actions = row![
                button(text(t.properties_btn).font(UI_MEDIUM).size(10.5))
                    .padding(Padding::from([5, 10]))
                    .style(ghost_button(p, 999.0))
                    .on_press(Message::OpenPropertiesForEntry {
                        slot: PaneSlot::Primary,
                        path: item.path.clone(),
                    }),
                button(text(t.copy_path_btn).font(UI_MEDIUM).size(10.5))
                    .padding(Padding::from([5, 10]))
                    .style(ghost_button(p, 999.0))
                    .on_press(Message::CopyTextToClipboard(item.path.clone())),
            ]
            .spacing(6);

            if is_image_preview {
                actions = actions.push(
                    button(text(t.open_lightbox_btn).font(UI_MEDIUM).size(10.5))
                        .padding(Padding::from([5, 10]))
                        .style(ghost_button(p, 999.0))
                        .on_press(Message::OpenImageLightbox),
                );
            }
            card = card.push(actions);
            scrollable(card).style(slim_scrollable(p)).into()
        }
        None => {
            let s = &tab.archive.vfs.summary;
            column![
                text(t.miller_col3_preview)
                    .font(MONO_BOLD)
                    .size(9.5)
                    .color(st.text_muted),
                space::vertical().height(10),
                container(
                    column![
                        text(&tab.title)
                            .font(UI_SEMIBOLD)
                            .size(12.2)
                            .color(st.text_primary),
                        text(format!(
                            "{} {} • {}",
                            s.total_files,
                            t.files_unit,
                            format_bytes(s.total_uncompressed)
                        ))
                        .font(MONO_MEDIUM)
                        .size(10.2)
                        .color(st.text_secondary),
                        text(tab.archive.encoding_report.applied_encoding.clone())
                            .font(MONO_MEDIUM)
                            .size(9.8)
                            .color(st.ok_text),
                        space::vertical().height(6),
                        button(text(t.properties_btn).font(UI_MEDIUM).size(10.5))
                            .padding(Padding::from([5, 10]))
                            .style(ghost_button(p, 999.0))
                            .on_press(Message::OpenPropertiesForArchive),
                    ]
                    .spacing(5),
                )
                .padding(11)
                .width(Length::Fill)
                .style(workstation_subcard_style(st, 12.0)),
            ]
            .spacing(6)
            .into()
        }
    };

    let miller_right = container(col3_content)
        .width(Length::FillPortion(3))
        .height(Length::Fill)
        .padding(11)
        .style(workstation_pane_style(st, 16.0));

    column![
        filter_bar,
        row![miller_left, miller_mid, miller_right]
            .spacing(10)
            .height(Length::Fill),
    ]
    .spacing(10)
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}
