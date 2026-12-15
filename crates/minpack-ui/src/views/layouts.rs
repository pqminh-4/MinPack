//! All 4 Native Iced 0.14 Visual Layouts + Shared Topbar, Subbar, Welcome Shader Screen & Statusbar:
//! - Layout 1 (Default): COSMIC Aurora  (Miller Columns + Sunburst Canvas + 16-Core Rust CPU Bars)
//! - Layout 2:           Obsidian Prism (Icon Rail + WGSL Shader + Space Treemap + Live MB/s Waveform)
//! - Layout 3:           Swiss Porcelain (Top Composition Telemetry Strip + 2-Pane Crisp Light Studio)
//! - Layout 4:           Hyperion Vault (Dual-Pane Commander + Center Action Spine + 32 AEAD Chunks)

use crate::app::{ArchiveTab, MinPackApp, UpdateState};
use crate::canvas::category_color;
use crate::canvas::sunburst::SunburstChart;
use crate::canvas::telemetry::{AeadChunkStrip, CompositionBar, CpuThreadsCanvas, ThroughputWave};
use crate::canvas::treemap::SpaceTreemapCanvas;
use crate::i18n::tr;
use crate::message::{Message, PaneSlot};
use crate::shader::prism_bg::PrismBackdrop;
use crate::theme::{
    LayoutMode, Palette, ThemePreset, bar_style, elevated_card_style, format_bytes, format_ratio,
    ghost_button, primary_button, row_button, search_input_style, seg_button, slim_scrollable,
    surface_style, with_alpha,
};
use crate::views::icons;
use crate::views::modals::{theme_badge_row, view_modal_overlay};
use crate::views::preview_pane::{
    view_inspector_actions, view_mojibake_card, view_preview_body,
};
use iced::widget::{
    button, canvas, column, container, pick_list, row, scrollable, shader, space, stack, text,
    text_input,
};
use iced::{Alignment, Color, Element, Font, Length};
use minpack_core::{CreateFormat, EncodingChoice, FileCategory, VfsItem};

pub fn view_root<'a>(app: &'a MinPackApp) -> Element<'a, Message> {
    let p = app.theme.palette();

    let main_workspace: Element<'a, Message> = if app.tabs.is_empty() {
        view_welcome_screen(app)
    } else {
        match app.layout {
            LayoutMode::MillerColumns => view_miller_cosmic(app),
            LayoutMode::TreemapList => view_prism_treemap(app),
            LayoutMode::SwissEditorial => view_swiss_porcelain(app),
            LayoutMode::DualPane => view_hyperion_dual(app),
        }
    };

    let mut shell = column![view_topbar(app)];
    if !app.tabs.is_empty() {
        shell = shell.push(view_subbar(app));
    }
    shell = shell
        .push(container(main_workspace).width(Length::Fill).height(Length::Fill))
        .push(view_statusbar(app));

    let base = container(shell)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(surface_style(p.window_bg, Color::TRANSPARENT, 0.0));

    if let Some(overlay) = view_modal_overlay(app) {
        stack![base, overlay].into()
    } else {
        base.into()
    }
}

fn view_topbar<'a>(app: &'a MinPackApp) -> Element<'a, Message> {
    let p = app.theme.palette();
    let t = tr(app.lang);
    let pill_r = if app.theme == ThemePreset::CosmicAurora {
        999.0
    } else {
        8.0
    };

    let brand = row![
        icons::logo_icon(22.0, p.accent),
        text("MinPack")
            .size(14.5)
            .font(Font {
                weight: iced::font::Weight::Bold,
                ..Font::DEFAULT
            })
            .color(p.text_primary),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    // Multi-archive tab strip
    let mut tabs_row = row![].spacing(4).align_y(Alignment::Center);
    for (i, tab) in app.tabs.iter().enumerate() {
        let active = i == app.active_tab;
        let tab_btn = button(
            row![
                icons::file_icon_for_category(
                    if tab.archive.driver.format() == minpack_core::ArchiveFormat::MpkVault {
                        FileCategory::Vault
                    } else {
                        FileCategory::ArchivesAndIso
                    },
                    13.0,
                    if active { p.accent } else { p.text_muted }
                ),
                text(&tab.title)
                    .size(11.5)
                    .color(if active { p.text_primary } else { p.text_secondary }),
                button(text("×").size(11).color(p.text_muted))
                    .padding([0, 4])
                    .style(row_button(p, false, false, 4.0))
                    .on_press(Message::CloseTab(i)),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([4, 9])
        .style(seg_button(p, active, 7.0))
        .on_press(Message::SwitchTab(i));

        tabs_row = tabs_row.push(tab_btn);
    }

    tabs_row = tabs_row.push(
        button(
            row![icons::plus_icon(12.0, p.text_secondary), text(t.open_archive).size(11)]
                .spacing(4)
                .align_y(Alignment::Center),
        )
        .padding([4, 9])
        .style(ghost_button(p, 7.0))
        .on_press(Message::PickOpenArchive(PaneSlot::Primary)),
    );

    let tabs_box = container(tabs_row)
        .padding(3)
        .style(surface_style(p.input_bg, p.border_subtle, 10.0));

    let search = text_input(t.search_placeholder, &app.search_query)
        .on_input(Message::SearchChanged)
        .padding([6, 12])
        .size(12)
        .width(Length::Fixed(215.0))
        .style(search_input_style(p, pill_r));

    let cmd_btn = button(
        row![
            icons::terminal_icon(12.0, p.accent),
            text("Ctrl+K").size(10.5).font(Font::MONOSPACE)
        ]
        .spacing(5)
        .align_y(Alignment::Center),
    )
    .padding([6, 9])
    .style(ghost_button(p, pill_r))
    .on_press(Message::ToggleCommandPalette);

    let vault_btn = button(
        row![
            icons::lock_icon(13.0, p.warning),
            text(t.create_vault).size(11.5)
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([6, 11])
    .style(ghost_button(p, pill_r))
    .on_press(Message::OpenCreateModal(CreateFormat::MpkVault));

    let extract_btn = button(
        row![
            icons::extract_icon(13.0, p.accent_fg),
            text(t.smart_extract)
                .size(11.5)
                .font(Font {
                    weight: iced::font::Weight::Bold,
                    ..Font::DEFAULT
                })
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([6, 13])
    .style(primary_button(p, pill_r))
    .on_press_maybe((!app.tabs.is_empty()).then_some(Message::PickSmartExtractAll));

    let lang_btn = button(
        text(app.lang.code())
            .size(10.5)
            .font(Font::MONOSPACE),
    )
    .padding([5, 8])
    .style(ghost_button(p, 7.0))
    .on_press(Message::ToggleLanguage);

    // Subtle glowing Auto-Update Pill (visible when an Ed25519-verified update is ready or downloading)
    let update_pill: Option<Element<'a, Message>> = match &app.update_state {
        UpdateState::Available { offer, .. } => Some(
            button(
                row![
                    icons::sparkles_icon(12.0, p.success),
                    text(format!("↑ v{}", offer.manifest.version))
                        .size(11)
                        .font(Font {
                            weight: iced::font::Weight::Bold,
                            ..Font::DEFAULT
                        })
                        .color(p.success),
                ]
                .spacing(5)
                .align_y(Alignment::Center),
            )
            .padding([5, 11])
            .style(ghost_button(p, 999.0))
            .on_press(Message::OpenUpdateModal)
            .into(),
        ),
        UpdateState::Downloading { done, total, .. } => {
            let pct = if *total > 0 {
                (*done as f64 / *total as f64 * 100.0).round() as u32
            } else {
                0
            };
            Some(
                button(
                    text(format!("↓ {pct}%"))
                        .size(11)
                        .font(Font::MONOSPACE)
                        .color(p.accent),
                )
                .padding([5, 11])
                .style(ghost_button(p, 999.0))
                .on_press(Message::OpenUpdateModal)
                .into(),
            )
        }
        _ => None,
    };

    let mut bar_content = row![brand, tabs_box, space::horizontal(), search]
        .spacing(8)
        .align_y(Alignment::Center);
    if let Some(pill) = update_pill {
        bar_content = bar_content.push(pill);
    }
    bar_content = bar_content
        .push(cmd_btn)
        .push(vault_btn)
        .push(extract_btn)
        .push(lang_btn);

    container(bar_content)
        .padding([8, 14])
        .width(Length::Fill)
        .style(bar_style(p.topbar_bg, p.border_subtle))
        .into()
}

fn view_subbar<'a>(app: &'a MinPackApp) -> Element<'a, Message> {
    let p = app.theme.palette();
    let t = tr(app.lang);

    let Some(tab) = app.active_tab() else {
        return space::vertical().height(0).into();
    };

    // Clickable breadcrumb trail
    let mut crumbs = row![
        button(text(&tab.title).size(11.5).color(p.text_secondary))
            .padding([3, 6])
            .style(row_button(p, false, false, 6.0))
            .on_press(Message::NavigateDir(PaneSlot::Primary, String::new())),
    ]
    .spacing(3)
    .align_y(Alignment::Center);

    if !tab.current_dir.is_empty() {
        let mut acc = String::new();
        for seg in tab.current_dir.split('/') {
            if !acc.is_empty() {
                acc.push('/');
            }
            acc.push_str(seg);
            let target = acc.clone();
            crumbs = crumbs
                .push(icons::chevron_icon(11.0, p.text_muted))
                .push(
                    button(
                        text(seg)
                            .size(11.5)
                            .font(Font {
                                weight: iced::font::Weight::Semibold,
                                ..Font::DEFAULT
                            })
                            .color(p.text_primary),
                    )
                    .padding([3, 6])
                    .style(row_button(p, false, false, 6.0))
                    .on_press(Message::NavigateDir(PaneSlot::Primary, target)),
                );
        }
    }

    // 4-mode Layout Segmented Switcher
    let layouts = [
        (LayoutMode::MillerColumns, t.mode_miller),
        (LayoutMode::TreemapList, t.mode_treemap),
        (LayoutMode::SwissEditorial, t.mode_editorial),
        (LayoutMode::DualPane, t.mode_dual),
    ];
    let mut layout_seg = row![].spacing(3);
    for (lm, lbl) in layouts {
        layout_seg = layout_seg.push(
            button(text(lbl).size(11))
                .padding([4, 9])
                .style(seg_button(p, app.layout == lm, 999.0))
                .on_press(Message::SelectLayout(lm)),
        );
    }
    let layout_box = container(layout_seg)
        .padding(2)
        .style(surface_style(p.input_bg, p.border_subtle, 999.0));

    // Encoding badge / override picker
    let report = &tab.archive.encoding_report;
    let enc_chip = container(
        row![
            icons::sparkles_icon(12.0, p.success),
            text(if report.was_repaired {
                format!(
                    "{} ({})",
                    t.mojibake_repaired_banner,
                    report.detected_encoding
                )
            } else {
                report.applied_encoding.clone()
            })
            .size(11)
            .color(p.success),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([4, 10])
    .style(surface_style(
        p.success_soft,
        with_alpha(p.success, 0.30),
        999.0,
    ));

    let enc_choices = vec![
        EncodingOption(EncodingChoice::Auto),
        EncodingOption(EncodingChoice::Utf8),
        EncodingOption(EncodingChoice::Cp1258),
        EncodingOption(EncodingChoice::ShiftJis),
        EncodingOption(EncodingChoice::Gb18030),
        EncodingOption(EncodingChoice::EucKr),
        EncodingOption(EncodingChoice::Windows1252),
        EncodingOption(EncodingChoice::Cp437),
        EncodingOption(EncodingChoice::Tcvn3),
    ];
    let enc_picker = pick_list(
        enc_choices,
        Some(EncodingOption(tab.archive.encoding_choice)),
        |opt| Message::SetEncoding(opt.0),
    )
    .text_size(11.0)
    .padding([4, 8]);

    container(
        row![
            crumbs,
            space::horizontal(),
            layout_box,
            theme_badge_row(app),
            enc_chip,
            enc_picker,
        ]
        .spacing(9)
        .align_y(Alignment::Center),
    )
    .padding([6, 14])
    .width(Length::Fill)
    .style(bar_style(p.subbar_bg, p.border_subtle))
    .into()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct EncodingOption(EncodingChoice);

impl std::fmt::Display for EncodingOption {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0.display_name())
    }
}

// ============================================================================
// WELCOME DROP-ZONE SCREEN (DirectX 12 WGSL Prism Shader Backdrop)
// ============================================================================
fn view_welcome_screen<'a>(app: &'a MinPackApp) -> Element<'a, Message> {
    let p = app.theme.palette();
    let t = tr(app.lang);

    let bg_shader = shader(PrismBackdrop::new(app.shader_time, app.theme))
        .width(Length::Fill)
        .height(Length::Fill);

    let hero = container(
        column![
            icons::logo_icon(54.0, p.accent),
            text(t.drop_zone_title)
                .size(21)
                .font(Font {
                    weight: iced::font::Weight::Bold,
                    ..Font::DEFAULT
                })
                .color(p.text_primary),
            text(t.drop_zone_sub).size(13).color(p.text_secondary),
            container(
                text(t.drop_zone_formats)
                    .size(11.5)
                    .font(Font::MONOSPACE)
                    .color(p.accent),
            )
            .padding([6, 14])
            .style(surface_style(p.accent_soft, p.accent_border, 999.0)),
            row![
                button(
                    row![
                        icons::folder_icon(15.0, p.accent_fg),
                        text(t.open_archive)
                            .size(13)
                            .font(Font {
                                weight: iced::font::Weight::Bold,
                                ..Font::DEFAULT
                            })
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center)
                )
                .padding([10, 20])
                .style(primary_button(p, 999.0))
                .on_press(Message::PickOpenArchive(PaneSlot::Primary)),
                button(
                    row![
                        icons::lock_icon(14.0, p.warning),
                        text(t.lock_vault_now).size(12.5)
                    ]
                    .spacing(7)
                    .align_y(Alignment::Center)
                )
                .padding([10, 18])
                .style(ghost_button(p, 999.0))
                .on_press(Message::OpenCreateModal(CreateFormat::MpkVault)),
                button(
                    row![
                        icons::sparkles_icon(14.0, p.success),
                        text(t.demo_sample_btn).size(12.5).color(p.success)
                    ]
                    .spacing(7)
                    .align_y(Alignment::Center)
                )
                .padding([10, 18])
                .style(ghost_button(p, 999.0))
                .on_press(Message::GenerateDemoArchive),
            ]
            .spacing(10),
            row![
                text(format!("{}:", t.theme_label)).size(11.5).color(p.text_muted),
                theme_badge_row(app),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        ]
        .spacing(15)
        .align_x(Alignment::Center),
    )
    .padding([34, 44])
    .style(elevated_card_style(p, 20.0));

    let centered = container(hero)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center);

    stack![bg_shader, centered].into()
}

// ============================================================================
// LAYOUT 01 (DEFAULT) — COSMIC AURORA (Miller Columns + Sunburst + 16-Core Bars)
// ============================================================================
fn view_miller_cosmic<'a>(app: &'a MinPackApp) -> Element<'a, Message> {
    let p = app.theme.palette();
    let t = tr(app.lang);
    let Some(tab) = app.active_tab() else {
        return space::horizontal().into();
    };

    let root_items = tab.archive.vfs.list_dir("", app.hide_junk);
    let stats = tab.archive.vfs.category_breakdown(app.hide_junk);

    // ---- Column 1: Root Archive Tree + Smart Filters + RAM Indicator ----
    let mut c1_root = column![].spacing(2);
    for item in &root_items {
        let active = tab.miller_root_dir.as_deref() == Some(item.path.as_str())
            || tab.selected_entry.as_deref() == Some(item.path.as_str());
        let cat = FileCategory::classify(&item.extension, item.encrypted);
        let ico: Element<'a, Message> = if item.is_dir {
            icons::folder_icon(15.0, category_color(cat, p)).into()
        } else {
            icons::file_icon_for_category(cat, 15.0, category_color(cat, p)).into()
        };
        let msg = if item.is_dir {
            Message::SelectMillerRootDir(item.path.clone())
        } else {
            Message::SelectEntry(PaneSlot::Primary, item.path.clone())
        };
        c1_root = c1_root.push(
            button(
                row![
                    ico,
                    text(item.name.clone()).size(12).width(Length::Fill),
                    if item.is_dir {
                        Element::from(icons::chevron_icon(11.0, p.text_muted))
                    } else {
                        Element::from(
                            text(format_bytes(item.size))
                                .size(10)
                                .font(Font::MONOSPACE)
                                .color(p.text_muted),
                        )
                    }
                ]
                .spacing(7)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding([7, 9])
            .style(row_button(p, false, active, 9.0))
            .on_press(msg),
        );
    }

    let mut c1_filters = column![].spacing(2);
    c1_filters = c1_filters.push(smart_filter_row(
        p,
        t.filter_all,
        tab.archive.vfs.summary.total_files,
        p.accent,
        app.category_filter.is_none(),
        None,
    ));
    for s in &stats {
        c1_filters = c1_filters.push(smart_filter_row(
            p,
            category_label(s.category, t),
            s.file_count,
            category_color(s.category, p),
            app.category_filter == Some(s.category),
            Some(s.category),
        ));
    }

    let col1 = container(
        column![
            row![
                text(t.archive_root)
                    .size(10)
                    .font(Font {
                        weight: iced::font::Weight::Bold,
                        ..Font::DEFAULT
                    })
                    .color(p.text_muted),
                space::horizontal(),
                text(format!("{} {}", root_items.len(), t.files_unit))
                    .size(10)
                    .font(Font::MONOSPACE)
                    .color(p.text_muted),
            ]
            .padding([10, 12]),
            scrollable(container(c1_root).padding([0, 8]))
                .height(Length::FillPortion(5))
                .style(slim_scrollable(p)),
            container(
                text(t.smart_filters)
                    .size(10)
                    .font(Font {
                        weight: iced::font::Weight::Bold,
                        ..Font::DEFAULT
                    })
                    .color(p.text_muted),
            )
            .padding([10, 12]),
            scrollable(container(c1_filters).padding([0, 8]))
                .height(Length::FillPortion(5))
                .style(slim_scrollable(p)),
            container(
                column![
                    row![
                        text("Iced wgpu Engine").size(10.5).color(p.text_muted),
                        space::horizontal(),
                        text("0% WebView2")
                            .size(10.5)
                            .font(Font::MONOSPACE)
                            .color(p.success),
                    ],
                    text(format!("{} • {}", tab.archive.driver.format().display_name(), app.theme.name()))
                        .size(10)
                        .color(p.text_muted),
                ]
                .spacing(4),
            )
            .padding([10, 12])
            .width(Length::Fill)
            .style(bar_style(p.input_bg, p.border_subtle)),
        ],
    )
    .width(Length::Fixed(212.0))
    .height(Length::Fill)
    .style(bar_style(p.sidebar_bg, p.border_subtle));

    // ---- Column 2: Subfolder Miller Column + 16-Core Rust CPU Bars ----
    let c2_dir = tab.miller_root_dir.as_deref().unwrap_or("");
    let c2_items = tab.archive.vfs.list_dir(c2_dir, app.hide_junk);
    let c2_title = if c2_dir.is_empty() {
        tab.title.clone()
    } else {
        c2_dir.rsplit('/').next().unwrap_or(c2_dir).to_string()
    };

    let mut c2_list = column![].spacing(2);
    for item in &c2_items {
        let selected = tab.current_dir == item.path
            || tab.selected_entry.as_deref() == Some(item.path.as_str());
        let cat = FileCategory::classify(&item.extension, item.encrypted);
        let ico: Element<'a, Message> = if item.is_dir {
            icons::folder_icon(15.0, p.accent).into()
        } else {
            icons::file_icon_for_category(cat, 15.0, category_color(cat, p)).into()
        };
        let msg = if item.is_dir {
            Message::SelectMillerSubDir(item.path.clone())
        } else {
            Message::SelectEntry(PaneSlot::Primary, item.path.clone())
        };
        c2_list = c2_list.push(
            button(
                row![
                    ico,
                    text(item.name.clone()).size(12).width(Length::Fill),
                    if item.is_dir {
                        Element::from(icons::chevron_icon(11.0, if selected { p.accent } else { p.text_muted }))
                    } else {
                        Element::from(
                            text(format_bytes(item.size))
                                .size(10.5)
                                .font(Font::MONOSPACE)
                                .color(p.text_muted),
                        )
                    }
                ]
                .spacing(7)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding([7, 9])
            .style(row_button(p, selected, false, 9.0))
            .on_press(msg),
        );
    }

    let cpu_card = container(
        column![
            row![
                text(format!("{} {}", app.thread_count, t.cpu_threads_title))
                    .size(10)
                    .font(Font {
                        weight: iced::font::Weight::Bold,
                        ..Font::DEFAULT
                    })
                    .color(p.text_muted),
                space::horizontal(),
                text(app.live_speed_label())
                    .size(10.5)
                    .font(Font::MONOSPACE)
                    .color(p.accent),
            ],
            canvas(CpuThreadsCanvas {
                loads: app.core_loads.clone(),
                active: app.busy_label.is_some(),
                palette: p,
            })
            .width(Length::Fill)
            .height(Length::Fixed(44.0)),
            row![
                text("Rayon MT • Zstd").size(9.5).font(Font::MONOSPACE).color(p.text_muted),
                space::horizontal(),
                text(t.safe_active).size(9.5).color(p.success),
            ],
        ]
        .spacing(6),
    )
    .padding(10)
    .width(Length::Fill)
    .style(surface_style(p.card_bg, p.border, 11.0));

    let col2 = container(
        column![
            row![
                text(c2_title)
                    .size(10.5)
                    .font(Font {
                        weight: iced::font::Weight::Bold,
                        ..Font::DEFAULT
                    })
                    .color(p.text_muted),
                space::horizontal(),
                text(format!("{}", c2_items.len()))
                    .size(10)
                    .font(Font::MONOSPACE)
                    .color(p.text_muted),
            ]
            .padding([10, 12]),
            scrollable(container(c2_list).padding([0, 8]))
                .height(Length::Fill)
                .style(slim_scrollable(p)),
            container(cpu_card).padding(10),
        ],
    )
    .width(Length::Fixed(242.0))
    .height(Length::Fill)
    .style(bar_style(p.subbar_bg, p.border_subtle));

    // ---- Column 3: Active Directory Detail File Stream ----
    let c3_items = app.visible_primary_items();
    let mut c3_list = column![].spacing(3);
    for item in &c3_items {
        c3_list = c3_list.push(view_rich_file_row(app, item, PaneSlot::Primary));
    }

    let col3 = container(
        column![
            row![
                text(format!(
                    "{} • {} {}",
                    if tab.current_dir.is_empty() {
                        &tab.title
                    } else {
                        &tab.current_dir
                    },
                    c3_items.len(),
                    t.files_unit
                ))
                .size(10.5)
                .font(Font {
                    weight: iced::font::Weight::Bold,
                    ..Font::DEFAULT
                })
                .color(p.text_muted),
                space::horizontal(),
                text(format!(
                    "{} → {}",
                    format_bytes(tab.archive.vfs.summary.total_uncompressed),
                    format_bytes(tab.archive.vfs.summary.total_compressed)
                ))
                .size(10.5)
                .font(Font::MONOSPACE)
                .color(p.text_secondary),
            ]
            .padding([10, 14]),
            scrollable(container(c3_list).padding([2, 10]))
                .height(Length::Fill)
                .style(slim_scrollable(p)),
        ],
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .style(bar_style(p.surface, p.border_subtle));

    // ---- Column 4: Right Inspector (Sunburst Canvas + RAM Preview + Mojibake + Actions) ----
    let mut legend_col = column![].spacing(5);
    for s in stats.iter().take(5) {
        let dot_col = category_color(s.category, p);
        legend_col = legend_col.push(
            row![
                container(space::horizontal())
                    .width(8)
                    .height(8)
                    .style(surface_style(dot_col, Color::TRANSPARENT, 3.0)),
                text(category_label(s.category, t))
                    .size(11)
                    .color(p.text_secondary)
                    .width(Length::Fill),
                text(format_bytes(s.uncompressed_bytes))
                    .size(10.5)
                    .font(Font::MONOSPACE)
                    .color(p.text_primary),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        );
    }

    let sunburst_card = container(
        column![
            row![
                text(t.compression_canvas_title)
                    .size(10)
                    .font(Font {
                        weight: iced::font::Weight::Bold,
                        ..Font::DEFAULT
                    })
                    .color(p.text_muted),
                space::horizontal(),
                text(tab.archive.driver.format().display_name())
                    .size(10)
                    .font(Font::MONOSPACE)
                    .color(p.accent),
            ],
            row![
                canvas(SunburstChart {
                    stats: stats.clone(),
                    savings_percent: tab.archive.vfs.summary.ratio_percent,
                    saved_label: t.saved_label,
                    palette: p,
                })
                .width(Length::Fixed(118.0))
                .height(Length::Fixed(118.0)),
                legend_col,
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        ]
        .spacing(8),
    )
    .padding(12)
    .width(Length::Fill)
    .style(elevated_card_style(p, 13.0));

    let preview_card = container(view_preview_body(app, true))
        .padding(12)
        .width(Length::Fill)
        .style(elevated_card_style(p, 13.0));

    let security_row = row![
        container(
            column![
                text(t.integrity_blake3).size(10).color(p.text_muted),
                text("BLAKE3 • Ready ✓")
                    .size(11.5)
                    .font(Font::MONOSPACE)
                    .color(p.success),
            ]
            .spacing(2)
        )
        .padding([7, 10])
        .width(Length::Fill)
        .style(surface_style(p.input_bg, p.border_subtle, 9.0)),
        container(
            column![
                text(t.zip_slip_guard).size(10).color(p.text_muted),
                text(t.safe_active).size(11.5).color(p.accent),
            ]
            .spacing(2)
        )
        .padding([7, 10])
        .width(Length::Fill)
        .style(surface_style(p.input_bg, p.border_subtle, 9.0)),
    ]
    .spacing(8);

    let inspector = container(
        column![
            scrollable(
                column![sunburst_card, preview_card, view_mojibake_card(app), security_row]
                    .spacing(10)
                    .padding([12, 13]),
            )
            .height(Length::Fill)
            .style(slim_scrollable(p)),
            container(view_inspector_actions(app)).padding([10, 13]),
        ],
    )
    .width(Length::Fixed(352.0))
    .height(Length::Fill)
    .style(bar_style(p.sidebar_bg, p.border_subtle));

    row![col1, col2, col3, inspector]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

// ============================================================================
// LAYOUT 02 — OBSIDIAN PRISM (Icon Rail + WGSL Shader + Space Treemap + Waveform)
// ============================================================================
fn view_prism_treemap<'a>(app: &'a MinPackApp) -> Element<'a, Message> {
    let p = app.theme.palette();
    let t = tr(app.lang);
    let Some(tab) = app.active_tab() else {
        return space::horizontal().into();
    };

    // Slim 54px vertical Icon Rail
    let rail_item = |ico: Element<'a, Message>, active: bool, msg: Message| {
        button(
            container(ico)
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(Alignment::Center)
                .align_y(Alignment::Center),
        )
        .width(38)
        .height(38)
        .padding(0)
        .style(seg_button(p, active, 10.0))
        .on_press(msg)
    };

    let rail = container(
        column![
            rail_item(
                icons::layers_icon(16.0, p.accent).into(),
                app.layout == LayoutMode::TreemapList,
                Message::SelectLayout(LayoutMode::TreemapList)
            ),
            rail_item(
                icons::grid_icon(16.0, p.text_secondary).into(),
                app.layout == LayoutMode::MillerColumns,
                Message::SelectLayout(LayoutMode::MillerColumns)
            ),
            rail_item(
                icons::lock_icon(16.0, p.warning).into(),
                false,
                Message::OpenCreateModal(CreateFormat::MpkVault)
            ),
            rail_item(
                icons::sparkles_icon(16.0, p.success).into(),
                false,
                Message::RewriteUtf8Zip
            ),
            rail_item(
                icons::shield_icon(16.0, p.purple).into(),
                false,
                Message::VerifyIntegrity
            ),
            rail_item(
                icons::terminal_icon(16.0, p.text_secondary).into(),
                false,
                Message::ToggleCommandPalette
            ),
            space::vertical(),
            rail_item(
                icons::compare_icon(16.0, p.accent).into(),
                app.layout == LayoutMode::DualPane,
                Message::SelectLayout(LayoutMode::DualPane)
            ),
        ]
        .spacing(8)
        .align_x(Alignment::Center)
        .padding([12, 0]),
    )
    .width(Length::Fixed(54.0))
    .height(Length::Fill)
    .style(bar_style(p.statusbar_bg, p.border_subtle));

    // Top WGSL Shader Accent Banner + Interactive Space Treemap
    let treemap_nodes = tab.archive.vfs.treemap_nodes(&tab.current_dir, app.hide_junk, 6);
    let treemap_sec = container(
        column![
            row![
                text(t.treemap_header)
                    .size(10.5)
                    .font(Font {
                        weight: iced::font::Weight::Bold,
                        ..Font::DEFAULT
                    })
                    .color(p.text_muted),
                text(format!("• {}", t.treemap_hint))
                    .size(10.5)
                    .color(p.accent),
                space::horizontal(),
                text(format!(
                    "{} (−{:.1}%) • {} {}",
                    format_bytes(
                        tab.archive
                            .vfs
                            .summary
                            .total_uncompressed
                            .saturating_sub(tab.archive.vfs.summary.total_compressed)
                    ),
                    tab.archive.vfs.summary.ratio_percent.max(0.0),
                    tab.archive.vfs.summary.total_files,
                    t.files_unit
                ))
                .size(11)
                .font(Font::MONOSPACE)
                .color(p.blue),
            ]
            .spacing(8),
            canvas(SpaceTreemapCanvas {
                nodes: treemap_nodes,
                active_path: tab.selected_entry.clone(),
                palette: p,
            })
            .width(Length::Fill)
            .height(Length::Fixed(172.0)),
        ]
        .spacing(8),
    )
    .padding([12, 16])
    .width(Length::Fill)
    .style(bar_style(p.subbar_bg, p.border_subtle));

    // Precision File Table
    let items = app.visible_primary_items();
    let mut table_rows = column![].spacing(2);
    for item in &items {
        table_rows = table_rows.push(view_table_file_row(app, item, PaneSlot::Primary));
    }

    // Floating Multi-Core Live Extraction Waveform Card
    let wave_card = container(
        row![
            column![
                text(
                    app.busy_label
                        .as_deref()
                        .unwrap_or("Động cơ Rust đa nhân sẵn sàng • Rayon MT")
                )
                .size(12)
                .font(Font {
                    weight: iced::font::Weight::Bold,
                    ..Font::DEFAULT
                })
                .color(p.text_primary),
                text(format!("{} luồng CPU • DirectX 12 wgpu", app.thread_count))
                    .size(10.5)
                    .font(Font::MONOSPACE)
                    .color(p.text_muted),
            ]
            .spacing(4)
            .width(Length::Fixed(245.0)),
            canvas(ThroughputWave {
                samples: app.wave_samples.clone(),
                palette: p,
            })
            .width(Length::Fill)
            .height(Length::Fixed(52.0)),
            column![
                text(app.live_speed_label())
                    .size(15)
                    .font(Font::MONOSPACE)
                    .color(p.blue),
                text("THROUGHPUT")
                    .size(9.5)
                    .font(Font::MONOSPACE)
                    .color(p.text_muted),
            ]
            .align_x(Alignment::End)
            .width(Length::Fixed(108.0)),
        ]
        .spacing(14)
        .align_y(Alignment::Center),
    )
    .padding([10, 14])
    .width(Length::Fill)
    .style(elevated_card_style(p, 12.0));

    let center_col = column![
        treemap_sec,
        view_table_header(p, t),
        scrollable(container(table_rows).padding([4, 10]))
            .height(Length::Fill)
            .style(slim_scrollable(p)),
        container(wave_card).padding([8, 14]),
    ]
    .width(Length::Fill)
    .height(Length::Fill);

    // Right Full-Height Preview Pane (Code / PDF / Image / Markdown)
    let right_col = container(
        column![
            scrollable(
                column![view_preview_body(app, false), view_mojibake_card(app)]
                    .spacing(12)
                    .padding(14),
            )
            .height(Length::Fill)
            .style(slim_scrollable(p)),
            container(view_inspector_actions(app)).padding([10, 14]),
        ],
    )
    .width(Length::Fixed(425.0))
    .height(Length::Fill)
    .style(bar_style(p.sidebar_bg, p.border_subtle));

    row![rail, center_col, right_col]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

// ============================================================================
// LAYOUT 03 — SWISS PORCELAIN (Top Composition Telemetry Strip + 2-Pane Split)
// ============================================================================
fn view_swiss_porcelain<'a>(app: &'a MinPackApp) -> Element<'a, Message> {
    let p = app.theme.palette();
    let t = tr(app.lang);
    let Some(tab) = app.active_tab() else {
        return space::horizontal().into();
    };
    let sum = &tab.archive.vfs.summary;
    let stats = tab.archive.vfs.category_breakdown(app.hide_junk);

    let mut comp_legend = row![].spacing(12);
    for s in stats.iter().take(5) {
        comp_legend = comp_legend.push(
            row![
                container(space::horizontal())
                    .width(7)
                    .height(7)
                    .style(surface_style(
                        category_color(s.category, p),
                        Color::TRANSPARENT,
                        2.0
                    )),
                text(format!(
                    "{} ({:.0}%)",
                    category_label(s.category, t),
                    s.share_percent
                ))
                .size(10.5)
                .color(p.text_secondary),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        );
    }

    let telemetry = container(
        row![
            column![
                text(t.original_size).size(9.5).color(p.text_muted),
                text(format_bytes(sum.total_uncompressed))
                    .size(18)
                    .font(Font {
                        weight: iced::font::Weight::Bold,
                        ..Font::DEFAULT
                    })
                    .color(p.text_primary),
            ]
            .width(Length::Fixed(104.0)),
            column![
                text(t.compressed_size).size(9.5).color(p.text_muted),
                text(format_bytes(sum.total_compressed))
                    .size(18)
                    .font(Font {
                        weight: iced::font::Weight::Bold,
                        ..Font::DEFAULT
                    })
                    .color(p.blue),
            ]
            .width(Length::Fixed(104.0)),
            column![
                text(t.savings_rate).size(9.5).color(p.text_muted),
                text(format!("−{:.1}%", sum.ratio_percent.max(0.0)))
                    .size(18)
                    .font(Font {
                        weight: iced::font::Weight::Bold,
                        ..Font::DEFAULT
                    })
                    .color(p.accent),
            ]
            .width(Length::Fixed(92.0)),
            column![
                canvas(CompositionBar {
                    stats: stats.clone(),
                    palette: p,
                })
                .width(Length::Fill)
                .height(Length::Fixed(10.0)),
                comp_legend,
            ]
            .spacing(6)
            .width(Length::Fill),
            container(
                row![
                    icons::shield_icon(16.0, p.success),
                    column![
                        text("BLAKE3 & ZIP-SLIP")
                            .size(9.5)
                            .font(Font {
                                weight: iced::font::Weight::Bold,
                                ..Font::DEFAULT
                            })
                            .color(p.success),
                        text(t.safe_active).size(10.5).color(p.text_secondary),
                    ]
                ]
                .spacing(7)
                .align_y(Alignment::Center),
            )
            .padding([6, 11])
            .style(surface_style(p.card_bg, p.border, 9.0)),
        ]
        .spacing(16)
        .align_y(Alignment::Center),
    )
    .padding([11, 18])
    .width(Length::Fill)
    .style(bar_style(p.subbar_bg, p.border_subtle));

    // Filter pill bar
    let mut pills = row![
        button(text(format!("{} ({})", t.filter_all, sum.total_files)).size(11))
            .padding([5, 11])
            .style(seg_button(p, app.category_filter.is_none(), 999.0))
            .on_press(Message::SetCategoryFilter(None)),
    ]
    .spacing(6);
    for s in stats.iter().take(4) {
        pills = pills.push(
            button(
                text(format!("{} ({})", category_label(s.category, t), s.file_count)).size(11),
            )
            .padding([5, 11])
            .style(seg_button(p, app.category_filter == Some(s.category), 999.0))
            .on_press(Message::SetCategoryFilter(Some(s.category))),
        );
    }

    let items = app.visible_primary_items();
    let mut rows_col = column![].spacing(3);
    for item in &items {
        rows_col = rows_col.push(view_rich_file_row(app, item, PaneSlot::Primary));
    }

    let left_pane = container(
        column![
            container(pills).padding([10, 16]),
            scrollable(container(rows_col).padding([2, 12]))
                .height(Length::Fill)
                .style(slim_scrollable(p)),
        ],
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .style(bar_style(p.surface, p.border_subtle));

    // Quick-Look Filmstrip Switcher (up to 4 previewable files in the archive)
    let mut filmstrip = row![].spacing(7);
    for item in items.iter().filter(|i| !i.is_dir).take(4) {
        let sel = tab.selected_entry.as_deref() == Some(item.path.as_str());
        let cat = FileCategory::classify(&item.extension, item.encrypted);
        filmstrip = filmstrip.push(
            button(
                column![
                    text(item.extension.to_uppercase())
                        .size(9.5)
                        .font(Font::MONOSPACE)
                        .color(category_color(cat, p)),
                    text(item.name.clone()).size(10.5).color(p.text_primary),
                ]
                .spacing(2),
            )
            .width(Length::Fill)
            .padding([7, 8])
            .style(row_button(p, sel, false, 9.0))
            .on_press(Message::SelectEntry(PaneSlot::Primary, item.path.clone())),
        );
    }

    let right_pane = container(
        column![
            scrollable(
                column![
                    view_preview_body(app, false),
                    view_mojibake_card(app),
                    filmstrip,
                ]
                .spacing(12)
                .padding([14, 18]),
            )
            .height(Length::Fill)
            .style(slim_scrollable(p)),
            container(view_inspector_actions(app)).padding([10, 18]),
        ],
    )
    .width(Length::Fixed(476.0))
    .height(Length::Fill)
    .style(bar_style(p.subbar_bg, p.border_subtle));

    column![telemetry, row![left_pane, right_pane].height(Length::Fill)]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

// ============================================================================
// LAYOUT 04 — HYPERION VAULT (Dual-Pane Commander + Spine + 32 AEAD Chunks)
// ============================================================================
fn view_hyperion_dual<'a>(app: &'a MinPackApp) -> Element<'a, Message> {
    let p = app.theme.palette();
    let t = tr(app.lang);
    let Some(left_tab) = app.active_tab() else {
        return space::horizontal().into();
    };

    let left_pane = view_commander_pane(app, left_tab, PaneSlot::Primary, false);

    // Center Vertical Action Spine
    let spine_btn = |ico: Element<'a, Message>, primary: bool, msg: Message| {
        button(
            container(ico)
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(Alignment::Center)
                .align_y(Alignment::Center),
        )
        .width(40)
        .height(40)
        .padding(0)
        .style(if primary {
            button::primary
        } else {
            button::secondary
        })
        .on_press(msg)
    };
    let _ = spine_btn;

    let spine = container(
        column![
            space::vertical(),
            button(container(icons::arrow_right_icon(16.0, p.accent_fg)).center_x(Length::Fill).center_y(Length::Fill))
                .width(40)
                .height(40)
                .style(primary_button(p, 11.0))
                .on_press(Message::PickSmartExtractAll),
            button(container(icons::lock_icon(16.0, p.warning)).center_x(Length::Fill).center_y(Length::Fill))
                .width(40)
                .height(40)
                .style(ghost_button(p, 11.0))
                .on_press(Message::OpenCreateModal(CreateFormat::MpkVault)),
            button(container(icons::shield_icon(16.0, p.success)).center_x(Length::Fill).center_y(Length::Fill))
                .width(40)
                .height(40)
                .style(ghost_button(p, 11.0))
                .on_press(Message::VerifyIntegrity),
            button(container(icons::sparkles_icon(16.0, p.success)).center_x(Length::Fill).center_y(Length::Fill))
                .width(40)
                .height(40)
                .style(ghost_button(p, 11.0))
                .on_press(Message::RewriteUtf8Zip),
            button(container(icons::terminal_icon(16.0, p.purple)).center_x(Length::Fill).center_y(Length::Fill))
                .width(40)
                .height(40)
                .style(ghost_button(p, 11.0))
                .on_press(Message::ToggleCommandPalette),
            space::vertical(),
        ]
        .spacing(10)
        .align_x(Alignment::Center),
    )
    .width(Length::Fixed(58.0))
    .height(Length::Fill)
    .style(bar_style(p.statusbar_bg, p.border_subtle));

    let right_pane: Element<'a, Message> = if let Some(ref right_tab) = app.secondary_tab {
        view_commander_pane(app, right_tab, PaneSlot::Secondary, true)
    } else {
        // Right pane ready to open a 2nd archive / .mpk Vault OR live RAM Preview!
        container(
            column![
                container(
                    row![
                        icons::lock_icon(16.0, p.warning),
                        text("Két sắt .mpk / Kho khung phải")
                            .size(13)
                            .font(Font {
                                weight: iced::font::Weight::Bold,
                                ..Font::DEFAULT
                            })
                            .color(p.text_primary),
                        space::horizontal(),
                        button(text(t.open_second_archive).size(11))
                            .padding([5, 11])
                            .style(primary_button(p, 8.0))
                            .on_press(Message::PickOpenArchive(PaneSlot::Secondary)),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                )
                .padding([11, 14])
                .width(Length::Fill)
                .style(bar_style(p.subbar_bg, p.border_subtle)),
                scrollable(
                    column![
                        container(
                            column![
                                text(t.right_pane_empty).size(12).color(p.text_secondary),
                                row![
                                    button(text(t.open_second_archive).size(11.5))
                                        .padding([7, 13])
                                        .style(ghost_button(p, 8.0))
                                        .on_press(Message::PickOpenArchive(PaneSlot::Secondary)),
                                    button(text(t.lock_vault_now).size(11.5))
                                        .padding([7, 13])
                                        .style(primary_button(p, 8.0))
                                        .on_press(Message::OpenCreateModal(CreateFormat::MpkVault)),
                                ]
                                .spacing(8),
                            ]
                            .spacing(10)
                        )
                        .padding(14)
                        .width(Length::Fill)
                        .style(surface_style(
                            p.warning_soft,
                            with_alpha(p.warning, 0.30),
                            11.0
                        )),
                        view_preview_body(app, false),
                        view_aead_chunk_card(p, t.aead_chunks_title, 32, 32),
                    ]
                    .spacing(12)
                    .padding(14),
                )
                .height(Length::Fill)
                .style(slim_scrollable(p)),
            ],
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .style(bar_style(p.surface, p.border_subtle))
        .into()
    };

    row![left_pane, spine, right_pane]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn view_commander_pane<'a>(
    app: &'a MinPackApp,
    tab: &'a ArchiveTab,
    slot: PaneSlot,
    is_right: bool,
) -> Element<'a, Message> {
    let p = app.theme.palette();
    let t = tr(app.lang);
    let is_vault = tab.archive.driver.format() == minpack_core::ArchiveFormat::MpkVault;
    let items = tab.archive.vfs.list_dir(&tab.current_dir, app.hide_junk);

    let header = container(
        row![
            icons::file_icon_for_category(
                if is_vault {
                    FileCategory::Vault
                } else {
                    FileCategory::ArchivesAndIso
                },
                16.0,
                if is_vault { p.warning } else { p.blue }
            ),
            column![
                text(&tab.title)
                    .size(13)
                    .font(Font {
                        weight: iced::font::Weight::Bold,
                        ..Font::DEFAULT
                    })
                    .color(p.text_primary),
                text(format!(
                    "{} • {} → {}",
                    tab.archive.driver.format().display_name(),
                    format_bytes(tab.archive.vfs.summary.total_uncompressed),
                    format_bytes(tab.archive.vfs.summary.total_compressed)
                ))
                .size(10.5)
                .font(Font::MONOSPACE)
                .color(if is_vault { p.warning } else { p.blue }),
            ],
            space::horizontal(),
            if !tab.current_dir.is_empty() {
                Element::from(
                    button(text("↑ ..").size(11))
                        .padding([4, 9])
                        .style(ghost_button(p, 6.0))
                        .on_press(Message::NavigateParent(slot.clone())),
                )
            } else {
                Element::from(
                    button(
                        text(if is_right { "Đổi kho..." } else { "NGUỒN" })
                            .size(10)
                            .font(Font::MONOSPACE),
                    )
                    .padding([4, 9])
                    .style(ghost_button(p, 6.0))
                    .on_press(Message::PickOpenArchive(slot.clone())),
                )
            },
        ]
        .spacing(9)
        .align_y(Alignment::Center),
    )
    .padding([10, 14])
    .width(Length::Fill)
    .style(bar_style(p.subbar_bg, p.border_subtle));

    let mut list = column![].spacing(2);
    for item in &items {
        list = list.push(view_rich_file_row(app, item, slot.clone()));
    }

    let mut col = column![
        header,
        scrollable(container(list).padding([6, 10]))
            .height(Length::Fill)
            .style(slim_scrollable(p)),
    ];

    if is_vault || is_right {
        col = col.push(
            container(view_aead_chunk_card(p, t.aead_chunks_title, 32, 32))
                .padding([8, 12]),
        );
    }

    container(col)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(bar_style(p.surface, p.border_subtle))
        .into()
}

fn view_aead_chunk_card<'a>(
    p: Palette,
    title: &'static str,
    verified: usize,
    total: usize,
) -> Element<'a, Message> {
    container(
        column![
            row![
                text(title)
                    .size(9.5)
                    .font(Font::MONOSPACE)
                    .color(p.warning),
                space::horizontal(),
                text(format!("{verified} / {total} OK ✓"))
                    .size(9.5)
                    .font(Font::MONOSPACE)
                    .color(p.success),
            ],
            canvas(AeadChunkStrip {
                verified_chunks: verified,
                total_chunks: total,
                palette: p,
            })
            .width(Length::Fill)
            .height(Length::Fixed(14.0)),
        ]
        .spacing(6),
    )
    .padding([8, 10])
    .width(Length::Fill)
    .style(surface_style(
        p.warning_soft,
        with_alpha(p.warning, 0.28),
        9.0,
    ))
    .into()
}

// ============================================================================
// SHARED FILE ROWS & STATUSBAR
// ============================================================================
fn view_rich_file_row<'a>(
    app: &'a MinPackApp,
    item: &VfsItem,
    slot: PaneSlot,
) -> Element<'a, Message> {
    let p = app.theme.palette();
    let sel = match slot {
        PaneSlot::Primary => app
            .active_tab()
            .and_then(|t| t.selected_entry.as_deref())
            == Some(item.path.as_str()),
        PaneSlot::Secondary => app
            .secondary_tab
            .as_ref()
            .and_then(|t| t.selected_entry.as_deref())
            == Some(item.path.as_str()),
    };

    let cat = FileCategory::classify(&item.extension, item.encrypted);
    let col = category_color(cat, p);
    let ico: Element<'a, Message> = if item.is_dir {
        icons::folder_icon(17.0, p.accent).into()
    } else {
        icons::file_icon_for_category(cat, 17.0, col).into()
    };

    let sub = if item.is_dir {
        format!("Thư mục • {} mục", item.child_count)
    } else {
        let enc_tag = if item.encrypted { " • Mã hóa" } else { "" };
        format!(
            "{} • {}{}",
            if item.extension.is_empty() {
                "FILE".to_string()
            } else {
                item.extension.to_uppercase()
            },
            item.method,
            enc_tag
        )
    };

    let msg = if item.is_dir {
        Message::NavigateDir(slot, item.path.clone())
    } else {
        Message::SelectEntry(slot, item.path.clone())
    };

    let ratio_str = format_ratio(item.size, item.compressed_size);

    button(
        row![
            ico,
            column![
                text(item.name.clone())
                    .size(12.5)
                    .font(Font {
                        weight: if sel {
                            iced::font::Weight::Semibold
                        } else {
                            iced::font::Weight::Normal
                        },
                        ..Font::DEFAULT
                    })
                    .color(if sel { p.text_primary } else { p.text_primary }),
                text(sub).size(10.5).color(p.text_muted),
            ]
            .spacing(1)
            .width(Length::Fill),
            text(format_bytes(item.size))
                .size(11.5)
                .font(Font::MONOSPACE)
                .color(p.text_secondary),
            container(
                text(ratio_str)
                    .size(10.5)
                    .font(Font::MONOSPACE)
                    .color(if sel { p.accent } else { p.success }),
            )
            .padding([2, 7])
            .style(surface_style(
                if sel { p.accent_soft } else { p.success_soft },
                Color::TRANSPARENT,
                6.0
            )),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([7, 11])
    .style(row_button(p, sel, false, 10.0))
    .on_press(msg)
    .into()
}

fn view_table_header<'a>(p: Palette, t: &'static crate::i18n::Strings) -> Element<'a, Message> {
    container(
        row![
            text(t.col_name).size(10).color(p.text_muted).width(Length::Fill),
            text(t.col_raw_size)
                .size(10)
                .font(Font::MONOSPACE)
                .color(p.text_muted)
                .width(Length::Fixed(82.0)),
            text(t.col_packed_size)
                .size(10)
                .font(Font::MONOSPACE)
                .color(p.text_muted)
                .width(Length::Fixed(82.0)),
            text(t.col_ratio)
                .size(10)
                .font(Font::MONOSPACE)
                .color(p.text_muted)
                .width(Length::Fixed(64.0)),
            text(t.col_status)
                .size(10)
                .font(Font::MONOSPACE)
                .color(p.text_muted)
                .width(Length::Fixed(78.0)),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .padding([6, 16])
    .width(Length::Fill)
    .style(bar_style(p.subbar_bg, p.border_subtle))
    .into()
}

fn view_table_file_row<'a>(
    app: &'a MinPackApp,
    item: &VfsItem,
    slot: PaneSlot,
) -> Element<'a, Message> {
    let p = app.theme.palette();
    let sel = app
        .active_tab()
        .and_then(|t| t.selected_entry.as_deref())
        == Some(item.path.as_str());
    let cat = FileCategory::classify(&item.extension, item.encrypted);
    let col = category_color(cat, p);
    let ico: Element<'a, Message> = if item.is_dir {
        icons::folder_icon(15.0, p.accent).into()
    } else {
        icons::file_icon_for_category(cat, 15.0, col).into()
    };
    let msg = if item.is_dir {
        Message::NavigateDir(slot, item.path.clone())
    } else {
        Message::SelectEntry(slot, item.path.clone())
    };
    let status = if item.encrypted {
        "AES-GCM"
    } else if item.is_dir {
        "DIR"
    } else {
        "UTF-8 ✓"
    };

    button(
        row![
            row![ico, text(item.name.clone()).size(12)]
                .spacing(8)
                .align_y(Alignment::Center)
                .width(Length::Fill),
            text(format_bytes(item.size))
                .size(11)
                .font(Font::MONOSPACE)
                .color(p.text_muted)
                .width(Length::Fixed(82.0)),
            text(format_bytes(item.compressed_size))
                .size(11)
                .font(Font::MONOSPACE)
                .color(p.text_secondary)
                .width(Length::Fixed(82.0)),
            text(format_ratio(item.size, item.compressed_size))
                .size(11)
                .font(Font::MONOSPACE)
                .color(p.success)
                .width(Length::Fixed(64.0)),
            container(
                text(status)
                    .size(9.5)
                    .font(Font::MONOSPACE)
                    .color(if item.encrypted { p.warning } else { p.success }),
            )
            .padding([2, 6])
            .width(Length::Fixed(78.0))
            .align_x(Alignment::Center)
            .style(surface_style(
                if item.encrypted {
                    p.warning_soft
                } else {
                    p.success_soft
                },
                Color::TRANSPARENT,
                5.0
            )),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([7, 10])
    .style(row_button(p, sel, false, 8.0))
    .on_press(msg)
    .into()
}

fn smart_filter_row<'a>(
    p: Palette,
    label: &'static str,
    count: u64,
    dot_col: Color,
    active: bool,
    cat: Option<FileCategory>,
) -> Element<'a, Message> {
    button(
        row![
            container(space::horizontal())
                .width(7)
                .height(7)
                .style(surface_style(dot_col, Color::TRANSPARENT, 99.0)),
            text(label).size(11.5).width(Length::Fill),
            text(count.to_string())
                .size(10.5)
                .font(Font::MONOSPACE)
                .color(p.text_muted),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([6, 9])
    .style(row_button(p, active, false, 8.0))
    .on_press(Message::SetCategoryFilter(cat))
    .into()
}

fn category_label(cat: FileCategory, t: &'static crate::i18n::Strings) -> &'static str {
    match cat {
        FileCategory::ArchivesAndIso => t.filter_archives,
        FileCategory::Vault => t.filter_vault,
        FileCategory::DocumentsAndPdf => t.filter_docs,
        FileCategory::ImagesAndVector => t.filter_images,
        FileCategory::SourceCode => t.filter_code,
        FileCategory::Other => t.filter_other,
    }
}

fn view_statusbar<'a>(app: &'a MinPackApp) -> Element<'a, Message> {
    let p = app.theme.palette();
    let t = tr(app.lang);

    let mid_info: Element<'a, Message> = if let Some((ref msg, is_err)) = app.toast {
        button(
            text(msg)
                .size(11)
                .color(if is_err { p.danger } else { p.success }),
        )
        .padding([1, 8])
        .style(row_button(p, false, false, 6.0))
        .on_press(Message::DismissToast)
        .into()
    } else if let Some(ref busy) = app.busy_label {
        text(format!("⚡ {busy} • {}", app.live_speed_label()))
            .size(11)
            .font(Font::MONOSPACE)
            .color(p.accent)
            .into()
    } else {
        text(t.status_drag_hint).size(10.5).color(p.text_muted).into()
    };

    container(
        row![
            container(space::horizontal())
                .width(7)
                .height(7)
                .style(surface_style(p.success, Color::TRANSPARENT, 99.0)),
            text(t.status_native_engine)
                .size(10.5)
                .font(Font {
                    weight: iced::font::Weight::Semibold,
                    ..Font::DEFAULT
                })
                .color(p.text_primary),
            text("• 0% WebView2")
                .size(10.5)
                .font(Font::MONOSPACE)
                .color(p.text_muted),
            space::horizontal(),
            mid_info,
            space::horizontal(),
            text(format!(
                "{} • {} luồng",
                app.lang.label(),
                app.thread_count
            ))
            .size(10.5)
            .font(Font::MONOSPACE)
            .color(p.text_secondary),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    )
    .padding([5, 14])
    .width(Length::Fill)
    .style(bar_style(p.statusbar_bg, p.border_subtle))
    .into()
}
