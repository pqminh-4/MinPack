//! Modular View Composition Root for MinPack Native Iced 0.14
//! — MinDesign v3.2 Option 3: **Pro Workstation** atop VisionOS Frosted Glass.
//!
//! Architecture:
//! - Z0: Translucent VisionOS DWM Acrylic / Hyperion Gold-Violet WGSL Backdrop (`vision_backdrop`)
//! - Z1: Borderless Spatial Header Capsules + Multi-Pane Center Stage (`MillerColumns` / `TreemapList`
//!   / `SwissEditorial` / `DualPane`) split via `workstation_split_frame` with the dense high-frost
//!   Right Telemetry & Crypto Inspector (`workstation_inspector_style`) + 32-Block Telemetry Strip
//! - Z2-A: Pinned Dense High-Frost Left Dock (`workstation_dense_dock_style` / `floating_dock_style_expanded`,
//!   boots pinned expanded at ~92% frost; user can unpin to hover-expand 60px <-> 208px)
//! - Z2-B: Dense Bottom Floating Action Dock (Quick hot-switch layout switcher, 5 `ThemeMode` switches,
//!   live `GlassSettings` popover trigger, and archive status readout)
//! - Z3: Live `GlassSettings` popover, Drag-In hover veil, Toast banner, and Modal overlays

pub mod file_list;
pub mod hyperion;
pub mod icons;
pub mod inspector;
pub mod miller;
pub mod modals;
pub mod porcelain;
pub mod preview_pane;
pub mod prism;
pub mod statusbar;
pub mod subbar;
pub mod topbar;
pub mod welcome;

use crate::i18n::{Language, tr};
use crate::message::Message;
use crate::state::MinPackApp;
use crate::theme::{
    LayoutMode, dock_icon_orb_style, format_bytes, surface_style, with_alpha,
    workstation_subcard_style,
};
use iced::widget::{
    button, column, container, mouse_area, opaque, row, scrollable, slider, space, stack, text,
};
use iced::{Alignment, Color, Element, Length, Padding};
use minpack_core::{ArchiveFormat, CreateFormat};
use minstudio_ui::dock::bottom_action_dock;
use minstudio_ui::fonts::{DISPLAY_SEMIBOLD, MONO_BOLD, MONO_MEDIUM, UI_MEDIUM, UI_SEMIBOLD};
use minstudio_ui::shaders::vision_backdrop;
use minstudio_ui::theme::{
    badge_pill_style, dock_item_style, floating_dock_style_expanded, ghost_btn_style,
    glass_elevated_style, glass_scrollable_style, glass_slider_style, workstation_dense_dock_style,
};
use minstudio_ui::widgets::{h_divider, keycap, v_divider};
use minstudio_ui::{
    BackdropBlurMode, DOCK_METRICS, GlassSettings, StudioTheme, workstation_split_frame,
};

pub fn view_root<'a>(app: &'a MinPackApp) -> Element<'a, Message> {
    let p = app.palette();
    let t = tr(app.lang);
    let st = app.studio_theme();
    let is_vi = matches!(app.lang, Language::Vi);

    let center_stage: Element<'a, Message> = if app.tabs.is_empty() {
        welcome::view_welcome(app)
    } else {
        match app.layout {
            LayoutMode::MillerColumns => miller::view_miller(app),
            LayoutMode::TreemapList => prism::view_prism(app),
            LayoutMode::SwissEditorial => porcelain::view_porcelain(app),
            LayoutMode::DualPane => hyperion::view_hyperion(app),
        }
    };

    // Option 3 Pro Workstation Split Frame: Multi-Pane Center Stage + Dense High-Frost Right Telemetry & Crypto Inspector
    let inspector_width = if app.window_size.0 < 1220 {
        292.0
    } else if app.layout == LayoutMode::DualPane && !app.tabs.is_empty() {
        296.0
    } else {
        336.0
    };

    let workspace_stage: Element<'a, Message> = if app.inspector_open {
        workstation_split_frame(
            st,
            center_stage,
            inspector::view_workstation_inspector(app),
            inspector_width,
        )
    } else {
        center_stage
    };

    // Reserved non-reflowing gutter for Pinned Dense Left Dock + Bottom Floating Action Dock
    let left_gutter = app.dock.reserved_left_gutter();
    let bottom_clearance = DOCK_METRICS.bottom_height + DOCK_METRICS.margin * 1.4;

    let shell_bg = if st.is_translucent && st.backdrop_active {
        Color::TRANSPARENT
    } else {
        with_alpha(p.window_bg, if p.is_dark { 0.30 } else { 0.45 })
    };

    let main_body = container(
        column![
            topbar::view_topbar(app),
            subbar::view_subbar(app),
            container(workspace_stage)
                .padding(Padding {
                    top: 2.0,
                    right: 14.0,
                    bottom: 2.0,
                    left: 14.0,
                })
                .width(Length::Fill)
                .height(Length::Fill),
            statusbar::view_statusbar(app),
        ]
        .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .padding(Padding {
        top: 0.0,
        right: 0.0,
        bottom: bottom_clearance,
        left: left_gutter,
    })
    .style(surface_style(shell_bg, Color::TRANSPARENT, 0.0));

    // Z2-A: Pinned Dense High-Frost Left Dock (Option 3 Pro Workstation)
    let left_dock = container(view_workstation_left_dock(app, st, is_vi))
        .width(Length::Shrink)
        .height(Length::Fill)
        .padding(Padding {
            top: 12.0,
            right: 0.0,
            bottom: bottom_clearance + 2.0,
            left: DOCK_METRICS.margin,
        });

    // Z2-B: Dense Bottom Floating Action Dock (Status + Layout Hot-Switch + 5 ThemeModes + Glass Popover)
    let bottom_dock = container(view_bottom_workstation_dock(app, st, is_vi))
        .width(Length::Fill)
        .height(Length::Fill)
        .align_y(Alignment::End)
        .padding(Padding {
            top: 0.0,
            right: DOCK_METRICS.margin,
            bottom: 10.0,
            left: left_gutter,
        });

    let mut layers: Vec<Element<'a, Message>> = vec![
        vision_backdrop(st, app.shader_time, app.cursor_norm),
        main_body.into(),
        left_dock.into(),
        bottom_dock.into(),
    ];

    // Visual Drag-In Hover Overlay
    if app.is_file_hovered {
        let drop_overlay = container(
            container(
                column![
                    icons::logo_icon(42.0, st.accent_from),
                    text(t.drop_overlay_hint)
                        .font(DISPLAY_SEMIBOLD)
                        .size(16.0)
                        .color(st.text_primary),
                ]
                .spacing(12)
                .align_x(Alignment::Center),
            )
            .padding(Padding::from([28, 40]))
            .style(glass_elevated_style(st)),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .style(surface_style(
            Color::from_rgba(0.0, 0.0, 0.0, 0.48),
            Color::TRANSPARENT,
            0.0,
        ));
        layers.push(drop_overlay.into());
    }

    // Floating Toast Banner (bottom-right)
    if let Some((ref msg, is_err)) = app.toast {
        let col = if is_err { st.danger_text } else { st.ok_text };
        let bg = if is_err { st.danger_bg } else { st.ok_bg };
        let toast = container(
            row![
                text(msg).font(UI_MEDIUM).size(11.8).color(st.text_primary),
                button(text("✕").font(MONO_MEDIUM).size(10.5).color(col))
                    .padding(Padding::from([2, 6]))
                    .style(ghost_btn_style(st, false, 999.0))
                    .on_press(Message::DismissToast),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        )
        .padding(Padding::from([9, 14]))
        .style(surface_style(bg, with_alpha(col, 0.55), 12.0));

        let toast_anchor = container(
            column![space::vertical(), row![space::horizontal(), toast],].padding([0, 18]),
        )
        .padding(Padding {
            top: 0.0,
            right: 16.0,
            bottom: 76.0,
            left: 0.0,
        })
        .width(Length::Fill)
        .height(Length::Fill);
        layers.push(toast_anchor.into());
    }

    // Modal overlay on top of everything
    if let Some(modal) = modals::view_modal_overlay(app) {
        layers.push(modal);
    }

    stack(layers)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

/// Option 3 — Pinned Dense High-Frost Left Dock (~92% dark frost legibility).
/// Boots pinned expanded via `LayoutPreset::ProWorkstation.initial_dock_state()`,
/// and lets users unpin cleanly into hover-expand 60px <-> 208px Z-space mode.
fn view_workstation_left_dock<'a>(
    app: &'a MinPackApp,
    st: StudioTheme,
    is_vi: bool,
) -> Element<'a, Message> {
    let t = tr(app.lang);
    let show_labels = app.dock.width >= 118.0;
    let frost_pct = (app.glass.menu_expanded_frost * 100.0).round() as u32;

    let dock_nav_item = |icon: Element<'a, Message>,
                         label: &'a str,
                         sublabel: &'a str,
                         badge: Option<&'a str>,
                         accent: Color,
                         active: bool,
                         on_press: Message|
     -> Element<'a, Message> {
        let orb = container(icon)
            .width(Length::Fixed(30.0))
            .height(Length::Fixed(30.0))
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .style(dock_icon_orb_style(st, accent, active));

        let body: Element<'a, Message> = if show_labels {
            let mut r = row![
                orb,
                column![
                    text(label).font(UI_SEMIBOLD).size(11.6).color(if active {
                        st.text_primary
                    } else {
                        st.text_secondary
                    }),
                    text(sublabel)
                        .font(UI_MEDIUM)
                        .size(9.3)
                        .color(st.text_muted),
                ]
                .spacing(1)
                .width(Length::Fill),
            ]
            .spacing(8)
            .align_y(Alignment::Center)
            .width(Length::Fill);

            if let Some(b) = badge {
                r = r.push(
                    container(text(b).font(MONO_MEDIUM).size(8.8).color(if active {
                        st.accent_text
                    } else {
                        st.text_muted
                    }))
                    .padding(Padding::from([2, 5]))
                    .style(badge_pill_style(
                        if active {
                            st.accent_soft
                        } else {
                            st.surface_inset
                        },
                        if active {
                            st.accent_border
                        } else {
                            st.border_hairline
                        },
                        if active {
                            st.accent_text
                        } else {
                            st.text_muted
                        },
                    )),
                );
            }
            r.into()
        } else {
            container(orb)
                .width(Length::Fill)
                .align_x(Alignment::Center)
                .into()
        };

        button(body)
            .width(Length::Fill)
            .padding(if show_labels {
                Padding::from([6, 7])
            } else {
                Padding::from([6, 4])
            })
            .style(dock_item_style(st, active))
            .on_press(on_press)
            .into()
    };

    let mut list = column![].spacing(4).width(Length::Fill);

    // Section 1: WORKSPACE (4 Hot-Switch Views)
    if show_labels {
        list = list.push(
            container(
                text(t.ws_workspace_hdr)
                    .font(MONO_BOLD)
                    .size(9.0)
                    .color(st.text_muted),
            )
            .padding(Padding::from([2, 6])),
        );
    }

    list = list
        .push(dock_nav_item(
            icons::folder_icon(
                14.5,
                if app.layout == LayoutMode::MillerColumns {
                    Color::WHITE
                } else {
                    st.accent_text
                },
            )
            .into(),
            t.mode_miller,
            t.ws_sub_miller,
            Some("Alt+1"),
            st.accent_from,
            app.layout == LayoutMode::MillerColumns,
            Message::SelectLayout(LayoutMode::MillerColumns),
        ))
        .push(dock_nav_item(
            icons::sparkles_icon(
                14.5,
                if app.layout == LayoutMode::TreemapList {
                    Color::WHITE
                } else {
                    st.accent_to
                },
            )
            .into(),
            t.mode_treemap,
            t.ws_sub_treemap,
            Some("Alt+2"),
            st.accent_to,
            app.layout == LayoutMode::TreemapList,
            Message::SelectLayout(LayoutMode::TreemapList),
        ))
        .push(dock_nav_item(
            icons::file_icon_for_category(
                minpack_core::FileCategory::DocumentsAndPdf,
                14.5,
                if app.layout == LayoutMode::SwissEditorial {
                    Color::WHITE
                } else {
                    st.accent_lobe3
                },
            )
            .into(),
            t.mode_editorial,
            t.ws_sub_editorial,
            Some("Alt+3"),
            st.accent_lobe3,
            app.layout == LayoutMode::SwissEditorial,
            Message::SelectLayout(LayoutMode::SwissEditorial),
        ))
        .push(dock_nav_item(
            icons::hard_drive_icon(
                14.5,
                if app.layout == LayoutMode::DualPane {
                    Color::WHITE
                } else {
                    st.warn
                },
            )
            .into(),
            t.mode_dual,
            t.ws_sub_dual,
            Some("Alt+4"),
            st.warn,
            app.layout == LayoutMode::DualPane,
            Message::SelectLayout(LayoutMode::DualPane),
        ));

    list = list.push(SpaceDivider::view(st));

    // Section 2: VAULT & CRYPTO SECURITY
    if show_labels {
        list = list.push(
            container(
                text(t.ws_vault_hdr)
                    .font(MONO_BOLD)
                    .size(9.0)
                    .color(st.text_muted),
            )
            .padding(Padding::from([2, 6])),
        );
    }

    list = list.push(dock_nav_item(
        icons::lock_icon(14.5, st.warn).into(),
        t.create_vault,
        t.ws_sub_vault,
        Some("AES"),
        st.warn,
        false,
        Message::OpenCreateModal(CreateFormat::MpkVault),
    ));

    // Compact live Vault Security Status tile inside expanded dock
    if show_labels {
        let (status_title, status_sub, dot_col) = if let Some(tab) = app.active_tab() {
            let is_mpk = tab.archive.driver.format() == ArchiveFormat::MpkVault;
            if let Some(ref rep) = tab.verified_report {
                if rep.ok {
                    (
                        if is_vi {
                            "Toàn vẹn 100% ✓"
                        } else {
                            "Verified 100% ✓"
                        },
                        if is_mpk {
                            "AEAD + BLAKE3"
                        } else {
                            "CRC32 Clean"
                        },
                        st.ok,
                    )
                } else {
                    (
                        if is_vi {
                            "Lỗi toàn vẹn"
                        } else {
                            "Integrity Alert"
                        },
                        "Check report",
                        st.danger,
                    )
                }
            } else if is_mpk {
                ("Argon2id + AEAD", "1 MiB Stream Vault", st.warn)
            } else if tab.archive.vfs.summary.has_encrypted_entries {
                ("AES-256 Active", "Zip-Slip Guard On", st.warn)
            } else {
                (t.ws_zip_slip_guard, "Zero-Disk RAM Safe", st.ok)
            }
        } else {
            (t.ws_zip_slip_guard, "Argon2id + AEAD Ready", st.ok)
        };

        let vault_status_card = container(
            row![
                container(space::horizontal())
                    .width(7)
                    .height(7)
                    .style(surface_style(dot_col, Color::TRANSPARENT, 99.0)),
                column![
                    text(status_title)
                        .font(UI_SEMIBOLD)
                        .size(10.2)
                        .color(st.text_primary),
                    text(status_sub)
                        .font(MONO_MEDIUM)
                        .size(8.8)
                        .color(st.text_muted),
                ]
                .spacing(1),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .padding(Padding::from([6, 8]))
        .width(Length::Fill)
        .style(workstation_subcard_style(st, 11.0));

        list = list.push(vault_status_card);
    }

    list = list.push(SpaceDivider::view(st));

    // Section 3: QUICK COMPRESSION PROFILES + Settings
    if show_labels {
        list = list.push(
            container(
                text(t.ws_profiles_hdr)
                    .font(MONO_BOLD)
                    .size(9.0)
                    .color(st.text_muted),
            )
            .padding(Padding::from([2, 6])),
        );
    }

    list = list
        .push(dock_nav_item(
            icons::plus_icon(14.0, st.accent_text).into(),
            t.ws_profile_zstd,
            "ZIP+Zstd · L3",
            Some("ZST"),
            st.accent_from,
            false,
            Message::OpenQuickCompressProfile {
                format: CreateFormat::ZipZstd,
                level: 3,
            },
        ))
        .push(dock_nav_item(
            icons::file_icon_for_category(
                minpack_core::FileCategory::ArchivesAndIso,
                14.0,
                st.accent_lobe3,
            )
            .into(),
            t.ws_profile_lzma,
            "7z Solid · L9",
            Some("7Z"),
            st.accent_lobe3,
            false,
            Message::OpenQuickCompressProfile {
                format: CreateFormat::SevenZ,
                level: 9,
            },
        ))
        .push(dock_nav_item(
            icons::settings_icon(14.5, st.text_secondary).into(),
            if is_vi { "Cài đặt" } else { "Settings" },
            t.ws_sub_settings,
            None,
            st.text_secondary,
            false,
            Message::OpenSettingsModal,
        ));

    // Bottom Pinned Status / Unpin Toggle Footer (matches `● Pinned · 92% Dense Frost`)
    let pin_footer: Element<'a, Message> = if show_labels {
        let dot_col = if app.dock.pinned {
            st.ok
        } else {
            st.text_muted
        };
        let pin_txt = if app.dock.pinned {
            format!("{} · {frost_pct}% {}", t.ws_pinned_frost, t.ws_dense_frost)
        } else {
            format!("{} · {frost_pct}%", t.ws_float_dock)
        };
        button(
            row![
                container(space::horizontal())
                    .width(6)
                    .height(6)
                    .style(surface_style(dot_col, Color::TRANSPARENT, 99.0)),
                text(pin_txt)
                    .font(MONO_MEDIUM)
                    .size(9.2)
                    .color(if app.dock.pinned {
                        st.text_secondary
                    } else {
                        st.text_muted
                    }),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding(Padding::from([6, 8]))
        .style(ghost_btn_style(st, false, 999.0))
        .on_press(Message::ToggleDockPin)
        .into()
    } else {
        button(
            container(
                text(if app.dock.pinned { "●" } else { "○" })
                    .font(MONO_MEDIUM)
                    .size(10.5)
                    .color(if app.dock.pinned {
                        st.ok
                    } else {
                        st.text_muted
                    }),
            )
            .width(Length::Fill)
            .align_x(Alignment::Center),
        )
        .width(Length::Fill)
        .padding(Padding::from([6, 4]))
        .style(ghost_btn_style(st, app.dock.pinned, 999.0))
        .on_press(Message::ToggleDockPin)
        .into()
    };

    let dock_inner = column![
        scrollable(list)
            .height(Length::Fill)
            .style(glass_scrollable_style(st)),
        h_divider(st),
        pin_footer,
    ]
    .spacing(6)
    .width(Length::Fill)
    .height(Length::Fill);

    // Use `workstation_dense_dock_style` when pinned expanded, or smooth `floating_dock_style_expanded` when animating/unpinned
    let dock_container: Element<'a, Message> = if app.dock.pinned && !app.dock.is_animating() {
        container(dock_inner)
            .width(Length::Fixed(app.dock.width))
            .height(Length::Fill)
            .padding(Padding::from([10, 8]))
            .style(workstation_dense_dock_style(st))
            .into()
    } else {
        container(dock_inner)
            .width(Length::Fixed(app.dock.width))
            .height(Length::Fill)
            .padding(Padding::from([10, 8]))
            .style(floating_dock_style_expanded(st, app.dock.expand_progress()))
            .into()
    };

    mouse_area(dock_container)
        .on_enter(Message::DockHover(true))
        .on_exit(Message::DockHover(false))
        .into()
}

struct SpaceDivider;
impl SpaceDivider {
    fn view<'a>(st: StudioTheme) -> Element<'a, Message> {
        container(h_divider(st))
            .padding(Padding::from([3, 4]))
            .width(Length::Fill)
            .into()
    }
}

/// Option 3 — Dense Bottom Floating Action Dock (VisionOS Ornament Pill):
/// Archive status readout · 4 Quick Layout switches · 5 `ThemeMode` switches · Live `GlassSettings` trigger.
fn view_bottom_workstation_dock<'a>(
    app: &'a MinPackApp,
    st: StudioTheme,
    is_vi: bool,
) -> Element<'a, Message> {
    let t = tr(app.lang);

    let archive_status = if let Some(tab) = app.active_tab() {
        let s = &tab.archive.vfs.summary;
        format!(
            "{} {} · {} (−{:.0}%)",
            s.total_files,
            t.files_unit,
            format_bytes(tab.archive.archive_size),
            s.ratio_percent.max(0.0)
        )
    } else {
        "Crafted by MinStudio · .mpk v2 Vault".to_string()
    };

    let mut bottom_row = row![
        text(archive_status)
            .font(MONO_MEDIUM)
            .size(10.0)
            .color(st.text_secondary),
        v_divider(st, 15.0),
    ]
    .spacing(5)
    .align_y(Alignment::Center);

    // Quick 4-way Hot-Switch Layout Pills
    let quick_layouts = [
        (LayoutMode::MillerColumns, "ML"),
        (LayoutMode::TreemapList, "TM"),
        (LayoutMode::SwissEditorial, "ED"),
        (LayoutMode::DualPane, "DP"),
    ];
    for (mode, code) in quick_layouts {
        bottom_row = bottom_row.push(
            button(text(code).font(MONO_BOLD).size(9.8))
                .padding(Padding::from([4, 7]))
                .style(ghost_btn_style(st, app.layout == mode, 999.0))
                .on_press(Message::SelectLayout(mode)),
        );
    }

    // ThemeMode & Glass Clarity controls live exclusively inside Settings Modal
    let _ = is_vi;
    bottom_action_dock(st, bottom_row)
}

#[allow(dead_code)]
fn view_glass_settings_popover<'a>(
    app: &'a MinPackApp,
    t: StudioTheme,
    is_vi: bool,
) -> Element<'a, Message> {
    let frost_pct = (app.glass.backdrop_frost * 100.0).round() as u32;
    let menu_pct = (app.glass.menu_expanded_frost * 100.0).round() as u32;
    let clear_p = GlassSettings::clear();
    let bal_p = GlassSettings::balanced().with_menu_expanded_frost(0.92);
    let frost_p = GlassSettings::frosted();

    let card = opaque(
        mouse_area(
            container(
                column![
                    row![
                        text(if is_vi {
                            "Cài đặt Kính mờ & Độ xuyên thấu"
                        } else {
                            "Glass Clarity & Dense Frost Inspector"
                        })
                        .font(DISPLAY_SEMIBOLD)
                        .size(14.5)
                        .color(t.text_primary),
                        space::horizontal(),
                        keycap(
                            t,
                            if is_vi {
                                app.layout_preset.label_vi()
                            } else {
                                app.layout_preset.label_en()
                            }
                        ),
                        keycap(t, app.backdrop_status.label()),
                        button(text("✕").font(MONO_MEDIUM).size(11.0))
                            .padding(Padding::from([4, 9]))
                            .style(ghost_btn_style(t, false, 999.0))
                            .on_press(Message::ToggleGlassPanel),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                    h_divider(t),
                    row![
                        button(
                            text(if is_vi { "Siêu trong" } else { "Ultra Clear" })
                                .font(UI_SEMIBOLD)
                                .size(11.5)
                        )
                        .padding(Padding::from([6, 12]))
                        .style(ghost_btn_style(
                            t,
                            (app.glass.backdrop_frost - clear_p.backdrop_frost).abs() < 0.03
                                && app.glass.blur_mode == clear_p.blur_mode,
                            999.0
                        ))
                        .on_press(Message::SetGlassPreset(clear_p)),
                        button(
                            text(if is_vi { "Cân bằng" } else { "Balanced" })
                                .font(UI_SEMIBOLD)
                                .size(11.5)
                        )
                        .padding(Padding::from([6, 12]))
                        .style(ghost_btn_style(
                            t,
                            (app.glass.backdrop_frost - bal_p.backdrop_frost).abs() < 0.03
                                && app.glass.blur_mode == bal_p.blur_mode,
                            999.0
                        ))
                        .on_press(Message::SetGlassPreset(bal_p)),
                        button(
                            text(if is_vi { "Mờ sâu" } else { "Deep Frosted" })
                                .font(UI_SEMIBOLD)
                                .size(11.5)
                        )
                        .padding(Padding::from([6, 12]))
                        .style(ghost_btn_style(
                            t,
                            (app.glass.backdrop_frost - frost_p.backdrop_frost).abs() < 0.03
                                && app.glass.blur_mode == frost_p.blur_mode,
                            999.0
                        ))
                        .on_press(Message::SetGlassPreset(frost_p)),
                    ]
                    .spacing(8),
                    row![
                        button(
                            text(if is_vi {
                                BackdropBlurMode::Win11Acrylic.label_vi()
                            } else {
                                BackdropBlurMode::Win11Acrylic.label_en()
                            })
                            .font(UI_MEDIUM)
                            .size(11.5)
                        )
                        .padding(Padding::from([6, 12]))
                        .style(ghost_btn_style(
                            t,
                            app.glass.blur_mode == BackdropBlurMode::Win11Acrylic,
                            999.0
                        ))
                        .on_press(Message::SetBlurMode(BackdropBlurMode::Win11Acrylic)),
                        button(
                            text(if is_vi {
                                BackdropBlurMode::ClearGlass.label_vi()
                            } else {
                                BackdropBlurMode::ClearGlass.label_en()
                            })
                            .font(UI_MEDIUM)
                            .size(11.5)
                        )
                        .padding(Padding::from([6, 12]))
                        .style(ghost_btn_style(
                            t,
                            app.glass.blur_mode == BackdropBlurMode::ClearGlass,
                            999.0
                        ))
                        .on_press(Message::SetBlurMode(BackdropBlurMode::ClearGlass)),
                    ]
                    .spacing(8),
                    column![
                        row![
                            text(if is_vi {
                                "Độ mờ nền (thấp = nhìn rõ desktop & app sau)"
                            } else {
                                "Backdrop Frost (lower = clearer desktop behind)"
                            })
                            .font(UI_MEDIUM)
                            .size(11.5)
                            .color(t.text_primary),
                            space::horizontal(),
                            text(format!("{frost_pct}%"))
                                .font(MONO_MEDIUM)
                                .size(11.5)
                                .color(t.accent_text),
                        ],
                        slider(
                            0.0..=1.0,
                            app.glass.backdrop_frost,
                            Message::SetBackdropFrost
                        )
                        .step(0.01_f32)
                        .style(glass_slider_style(t)),
                    ]
                    .spacing(5),
                    column![
                        row![
                            text(if is_vi {
                                "Độ mờ đặc Dock & Inspector (cao = chữ sắc nét)"
                            } else {
                                "Dense Dock & Inspector Frost (higher = crisper text)"
                            })
                            .font(UI_MEDIUM)
                            .size(11.5)
                            .color(t.text_primary),
                            space::horizontal(),
                            text(format!("{menu_pct}%"))
                                .font(MONO_MEDIUM)
                                .size(11.5)
                                .color(t.accent_text),
                        ],
                        slider(
                            0.65..=0.98,
                            app.glass.menu_expanded_frost,
                            Message::SetMenuExpandedFrost
                        )
                        .step(0.01_f32)
                        .style(glass_slider_style(t)),
                    ]
                    .spacing(5),
                ]
                .spacing(11),
            )
            .width(Length::Fixed(520.0))
            .padding(18)
            .style(glass_elevated_style(t)),
        )
        .on_press(Message::DismissToast),
    );

    opaque(
        mouse_area(
            container(card)
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(Alignment::Center)
                .align_y(Alignment::End)
                .padding(Padding {
                    top: 0.0,
                    right: 16.0,
                    bottom: 78.0,
                    left: 16.0,
                }),
        )
        .on_press(Message::ToggleGlassPanel),
    )
}
