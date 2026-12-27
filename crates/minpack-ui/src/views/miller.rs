//! Layout 01 — Sequoia Terracotta (Miller Columns + Interactive Sunburst + Real Win32 CPU Telemetry).

use crate::canvas::category_color;
use crate::canvas::sunburst::SunburstChart;
use crate::canvas::telemetry::CpuThreadsCanvas;
use crate::i18n::tr;
use crate::message::{Message, PaneSlot};
use crate::state::MinPackApp;
use crate::theme::{
    elevated_card_style, format_bytes, row_button, seg_button, slim_scrollable, surface_style,
};
use crate::views::icons;
use crate::views::preview_pane::{view_inspector_actions, view_mojibake_card, view_preview_body};
use iced::widget::{button, canvas, column, container, row, scrollable, space, text};
use iced::{Alignment, Element, Font, Length};
use minpack_core::FileCategory;

pub fn view_miller<'a>(app: &'a MinPackApp) -> Element<'a, Message> {
    let p = app.palette();
    let t = tr(app.lang);
    let Some(tab) = app.active_tab() else {
        return space::vertical().height(0).into();
    };

    // Column 1: Left Telemetry & Smart Filters Sidebar
    let avg_cpu = if app.core_loads.is_empty() {
        0.0
    } else {
        (app.core_loads.iter().sum::<f32>() / app.core_loads.len() as f32) * 100.0
    };
    let fmt_name = tab.archive.driver.format().display_name();

    let sunburst_card = container(
        column![
            text(t.compression_canvas_title)
                .size(9.5)
                .font(Font {
                    weight: iced::font::Weight::Bold,
                    ..Font::DEFAULT
                })
                .color(p.text_muted),
            canvas(SunburstChart {
                stats: tab.archive.vfs.category_breakdown(app.hide_junk),
                savings_percent: tab.archive.vfs.summary.ratio_percent,
                saved_label: t.saved_label,
                active_filter: app.category_filter,
                palette: p,
            })
            .width(Length::Fill)
            .height(Length::Fixed(148.0)),
            row![
                text(format_bytes(tab.archive.vfs.summary.total_uncompressed))
                    .size(10.5)
                    .font(Font::MONOSPACE)
                    .color(p.text_secondary),
                space::horizontal(),
                text("→").size(10.5).color(p.text_muted),
                space::horizontal(),
                text(format_bytes(tab.archive.archive_size))
                    .size(10.5)
                    .font(Font::MONOSPACE)
                    .color(p.accent),
            ],
        ]
        .spacing(6),
    )
    .padding(12)
    .width(Length::Fill)
    .style(elevated_card_style(p, 12.0));

    let filters: &[(Option<FileCategory>, &'static str)] = &[
        (None, t.filter_all),
        (Some(FileCategory::DocumentsAndPdf), t.filter_docs),
        (Some(FileCategory::ImagesAndVector), t.filter_images),
        (Some(FileCategory::SourceCode), t.filter_code),
        (Some(FileCategory::Vault), t.filter_vault),
        (Some(FileCategory::ArchivesAndIso), t.filter_archives),
        (Some(FileCategory::Other), t.filter_other),
    ];
    let mut filter_col = column![
        text(t.smart_filters)
            .size(9.5)
            .font(Font {
                weight: iced::font::Weight::Bold,
                ..Font::DEFAULT
            })
            .color(p.text_muted),
    ]
    .spacing(3);
    for (cat, lbl) in filters {
        let active = app.category_filter == *cat;
        let dot_col = cat.map(|c| category_color(c, p)).unwrap_or(p.accent);
        filter_col = filter_col.push(
            button(
                row![
                    container(space::horizontal())
                        .width(7)
                        .height(7)
                        .style(surface_style(dot_col, iced::Color::TRANSPARENT, 99.0)),
                    text(*lbl).size(11.5),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding([5, 8])
            .style(seg_button(p, active, 7.0))
            .on_press(Message::SetCategoryFilter(*cat)),
        );
    }

    let cpu_card = container(
        column![
            row![
                text(t.cpu_threads_title)
                    .size(9.5)
                    .font(Font {
                        weight: iced::font::Weight::Bold,
                        ..Font::DEFAULT
                    })
                    .color(p.text_muted),
                space::horizontal(),
                text(format!("{avg_cpu:.0}%"))
                    .size(10.5)
                    .font(Font::MONOSPACE)
                    .color(if avg_cpu > 50.0 { p.warning } else { p.success }),
            ],
            canvas(CpuThreadsCanvas {
                loads: app.core_loads.clone(),
                active: app.busy_label.is_some(),
                palette: p,
            })
            .width(Length::Fill)
            .height(Length::Fixed(52.0)),
            row![
                text(fmt_name)
                    .size(10)
                    .font(Font::MONOSPACE)
                    .color(p.accent),
                space::horizontal(),
                text(format!("{}T", app.core_loads.len()))
                    .size(10)
                    .font(Font::MONOSPACE)
                    .color(p.text_muted),
            ],
        ]
        .spacing(5),
    )
    .padding(11)
    .width(Length::Fill)
    .style(elevated_card_style(p, 12.0));

    let sidebar = container(
        scrollable(
            column![
                sunburst_card,
                container(filter_col)
                    .padding(10)
                    .width(Length::Fill)
                    .style(surface_style(p.card_bg, p.border_subtle, 12.0)),
                cpu_card,
            ]
            .spacing(10),
        )
        .style(slim_scrollable(p)),
    )
    .width(Length::Fixed(226.0))
    .height(Length::Fill)
    .padding(10)
    .style(surface_style(p.sidebar_bg, p.border_subtle, 0.0));

    // Column 2: Root Folders Column
    let root_items = tab.archive.vfs.list_dir("", app.hide_junk);
    let mut root_col = column![
        text(t.archive_root)
            .size(10)
            .font(Font {
                weight: iced::font::Weight::Bold,
                ..Font::DEFAULT
            })
            .color(p.text_muted),
    ]
    .spacing(3);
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
            icons::folder_icon(14.0, p.warning).into()
        } else {
            let cat = FileCategory::classify(&item.extension, item.encrypted);
            icons::file_icon_for_category(cat, 14.0, category_color(cat, p)).into()
        };
        root_col = root_col.push(
            button(
                row![
                    icon,
                    text(item.name).size(11.5),
                    space::horizontal(),
                    if item.is_dir {
                        Element::from(icons::chevron_icon(11.0, p.text_muted))
                    } else {
                        Element::from(
                            text(format_bytes(item.size))
                                .size(10)
                                .font(Font::MONOSPACE)
                                .color(p.text_muted),
                        )
                    },
                ]
                .spacing(7)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding([6, 8])
            .style(row_button(p, selected, is_active_root, 7.0))
            .on_press(msg),
        );
    }

    let miller_left = container(scrollable(root_col).style(slim_scrollable(p)))
        .width(Length::Fixed(220.0))
        .height(Length::Fill)
        .padding(10)
        .style(surface_style(p.surface, p.border_subtle, 12.0));

    // Column 3: Active Folder / Filtered Contents (uses cached sorted list!)
    let items = app.cached_items();
    let dir_title = if !app.search_query.trim().is_empty() {
        format!("Search: \"{}\"", app.search_query.trim())
    } else if tab.current_dir.is_empty() {
        tab.title.clone()
    } else {
        tab.current_dir.clone()
    };
    let mut mid_col = column![
        row![
            text(dir_title)
                .size(11)
                .font(Font {
                    weight: iced::font::Weight::Bold,
                    ..Font::DEFAULT
                })
                .color(p.text_primary),
            space::horizontal(),
            text(format!("{} {}", items.len(), t.files_unit))
                .size(10.5)
                .font(Font::MONOSPACE)
                .color(p.text_muted),
        ]
        .align_y(Alignment::Center),
    ]
    .spacing(3);

    if !tab.current_dir.is_empty() && app.search_query.is_empty() && app.category_filter.is_none() {
        mid_col = mid_col.push(
            button(
                row![icons::folder_icon(14.0, p.warning), text("..").size(12)]
                    .spacing(7)
                    .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding([5, 8])
            .style(row_button(p, false, false, 7.0))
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
            icons::folder_icon(14.0, p.warning).into()
        } else {
            let cat = FileCategory::classify(&item.extension, item.encrypted);
            icons::file_icon_for_category(cat, 14.0, category_color(cat, p)).into()
        };
        mid_col = mid_col.push(
            button(
                row![
                    icon,
                    text(&item.name).size(12),
                    space::horizontal(),
                    text(if item.is_dir {
                        "DIR".to_string()
                    } else {
                        format_bytes(item.size)
                    })
                    .size(10.5)
                    .font(Font::MONOSPACE)
                    .color(p.text_muted),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding([6, 9])
            .style(row_button(p, selected, false, 7.0))
            .on_press(msg),
        );
    }

    let miller_mid = container(scrollable(mid_col).style(slim_scrollable(p)))
        .width(Length::FillPortion(4))
        .height(Length::Fill)
        .padding(10)
        .style(surface_style(p.surface, p.border_subtle, 12.0));

    // Column 4: RAM Preview Inspector + Mojibake Diff + Actions
    let inspector = container(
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
    .width(Length::FillPortion(4))
    .height(Length::Fill)
    .padding(12)
    .style(elevated_card_style(p, 12.0));

    row![
        sidebar,
        container(
            row![miller_left, miller_mid, inspector]
                .spacing(10)
                .height(Length::Fill),
        )
        .padding(10)
        .width(Length::Fill)
        .height(Length::Fill),
    ]
    .height(Length::Fill)
    .into()
}
