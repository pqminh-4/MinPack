//! MinDesign v3.2 Option 3 — Borderless Spatial Header Capsules for MinPack Commander.
//!
//! Renders 3 floating cut-glass capsule clusters directly over the continuous VisionOS backdrop:
//! 1. Left Capsule: Hyperion Brand Emblem + Version badge + Horizontally Scrollable Archive Tabs
//! 2. Center Capsule: Active Archive Path / Breadcrumb summary + `Zip-Slip Guard` + `{N} Threads`
//! 3. Right Capsule: Compress/Extract/Verify CTAs + Ed25519 Update Badge + Inspector Toggle + VI/EN + Settings

use crate::i18n::{Language, tr};
use crate::message::{Message, PaneSlot};
use crate::state::{ContextMenuTarget, MinPackApp, UpdateState};
use crate::theme::{
    dock_icon_orb_style, ghost_button, seg_button, slim_scrollable, surface_style, with_alpha,
    workstation_cta_button,
};
use crate::views::icons;
use iced::widget::{button, container, mouse_area, row, scrollable, space, text};
use iced::{Alignment, Color, Element, Length, Padding};
use minpack_core::CreateFormat;
use minstudio_ui::fonts::{DISPLAY_SEMIBOLD, MONO_MEDIUM, UI_MEDIUM, UI_SEMIBOLD};
use minstudio_ui::theme::{
    badge_pill_style, close_btn_style, ghost_btn_style, header_pill_style, topbar_style,
};
use minstudio_ui::widgets::v_divider;

pub fn view_topbar<'a>(app: &'a MinPackApp) -> Element<'a, Message> {
    let p = app.palette();
    let st = app.studio_theme();
    let t = tr(app.lang);
    let is_vi = matches!(app.lang, Language::Vi);
    let busy = app.is_busy();
    let has_tab = app.active_tab().is_some();

    // Cluster 1 (Left): Brand + Version + Open Tabs Capsule
    let emblem = container(icons::logo_icon(16.0, Color::WHITE))
        .width(Length::Fixed(26.0))
        .height(Length::Fixed(26.0))
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .style(dock_icon_orb_style(st, st.accent_from, true));

    let brand_drag = mouse_area(
        row![
            emblem,
            text("MinPack")
                .font(DISPLAY_SEMIBOLD)
                .size(13.5)
                .color(st.text_primary),
        ]
        .spacing(7)
        .align_y(Alignment::Center),
    )
    .on_press(Message::WindowDrag);

    let version_btn = button(
        container(
            text(format!("v{}", env!("CARGO_PKG_VERSION")))
                .font(MONO_MEDIUM)
                .size(9.5)
                .color(st.accent_text),
        )
        .padding(Padding::from([2, 7]))
        .style(badge_pill_style(
            st.accent_soft,
            st.accent_border,
            st.accent_text,
        )),
    )
    .padding(0)
    .style(ghost_btn_style(st, false, 999.0))
    .on_press(Message::OpenAboutModal);

    let brand_block = row![brand_drag, version_btn]
        .spacing(6)
        .align_y(Alignment::Center);

    let mut left_capsule_row = row![brand_block].spacing(8).align_y(Alignment::Center);

    if !app.tabs.is_empty() {
        let mut tabs_row = row![].spacing(4).align_y(Alignment::Center);
        for (idx, tab) in app.tabs.iter().enumerate() {
            let active = idx == app.active_tab;
            let short_title = if tab.title.chars().count() > 20 {
                format!("{}…", tab.title.chars().take(19).collect::<String>())
            } else {
                tab.title.clone()
            };
            // Separate sibling close button — never nested buttons!
            let pill = container(
                row![
                    button(
                        row![
                            icons::file_icon_for_category(
                                minpack_core::FileCategory::ArchivesAndIso,
                                11.5,
                                if active {
                                    st.accent_text
                                } else {
                                    st.text_muted
                                }
                            ),
                            text(short_title).font(UI_MEDIUM).size(11.0),
                        ]
                        .spacing(5)
                        .align_y(Alignment::Center),
                    )
                    .padding(Padding::from([3, 8]))
                    .style(seg_button(p, active, 999.0))
                    .on_press(Message::SwitchTab(idx)),
                    button(text("×").font(MONO_MEDIUM).size(11.0).color(st.text_muted))
                        .padding(Padding::from([2, 5]))
                        .style(seg_button(p, false, 999.0))
                        .on_press(Message::CloseTab(idx)),
                ]
                .spacing(1)
                .align_y(Alignment::Center),
            )
            .padding(Padding::from([1, 2]))
            .style(surface_style(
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
                999.0,
            ));
            tabs_row = tabs_row.push(mouse_area(pill).on_right_press(Message::OpenContextMenu(
                ContextMenuTarget::Tab { index: idx },
            )));
        }

        let tabs_scroll = scrollable(tabs_row)
            .direction(scrollable::Direction::Horizontal(
                scrollable::Scrollbar::new().width(2).scroller_width(2),
            ))
            .width(Length::Fill)
            .style(slim_scrollable(p));

        left_capsule_row = left_capsule_row.push(tabs_scroll);
    }

    let left_capsule = container(left_capsule_row)
        .padding(Padding::from([5, 11]))
        .width(if app.tabs.is_empty() {
            Length::Shrink
        } else {
            Length::FillPortion(4)
        })
        .style(header_pill_style(st));

    // Cluster 2 (Center): Active Archive Path + Zip-Slip Guard + Multi-Core Threads Capsule
    let path_label = if let Some(tab) = app.active_tab() {
        let raw_path = if tab.current_dir.is_empty() {
            format!("/{}/", tab.title)
        } else {
            format!("/{}/{}/", tab.title, tab.current_dir)
        };
        if raw_path.chars().count() > 34 {
            format!(
                "…{}",
                raw_path
                    .chars()
                    .rev()
                    .take(32)
                    .collect::<String>()
                    .chars()
                    .rev()
                    .collect::<String>()
            )
        } else {
            raw_path
        }
    } else if is_vi {
        "Trạm Nén & Két sắt .mpk v2".to_string()
    } else {
        "Archive & .mpk v2 Vault Studio".to_string()
    };

    let center_capsule = mouse_area(
        container(
            row![
                text(path_label)
                    .font(MONO_MEDIUM)
                    .size(10.8)
                    .color(st.text_primary),
                container(
                    text(t.ws_zip_slip_guard)
                        .font(MONO_MEDIUM)
                        .size(9.5)
                        .color(st.ok_text)
                )
                .padding(Padding::from([2, 8]))
                .style(badge_pill_style(
                    st.ok_bg,
                    with_alpha(st.ok, 0.45),
                    st.ok_text
                )),
                container(
                    text(format!("{} {}", app.thread_count, t.ws_threads_unit))
                        .font(MONO_MEDIUM)
                        .size(9.5)
                        .color(st.accent_text)
                )
                .padding(Padding::from([2, 8]))
                .style(badge_pill_style(
                    st.accent_soft,
                    st.accent_border,
                    st.accent_text
                )),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .padding(Padding::from([6, 12]))
        .style(header_pill_style(st)),
    )
    .on_press(Message::WindowDrag);

    // Cluster 3 (Right): Primary Archive Actions + Update Badge + Controls Capsule
    let open_btn = button(
        row![
            icons::folder_icon(12.5, st.accent_text),
            text(t.open_archive).font(UI_MEDIUM).size(11.0),
        ]
        .spacing(5)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([5, 10]))
    .style(ghost_button(p, 999.0))
    .on_press_maybe((!busy).then_some(Message::PickOpenArchive(PaneSlot::Primary)));

    let new_btn = button(
        row![
            icons::plus_icon(12.0, st.text_primary),
            text(t.create_archive).font(UI_MEDIUM).size(11.0),
        ]
        .spacing(4)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([5, 10]))
    .style(ghost_button(p, 999.0))
    .on_press_maybe((!busy).then_some(Message::OpenCreateModal(CreateFormat::ZipZstd)));

    let extract_btn = button(
        row![
            icons::extract_icon(12.5, Color::WHITE),
            text(t.smart_extract).font(UI_SEMIBOLD).size(11.0),
        ]
        .spacing(5)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([5, 11]))
    .style(workstation_cta_button(st, 999.0))
    .on_press_maybe((has_tab && !busy).then_some(Message::PickSmartExtractAll));

    let ext_opt_btn = button(text("⋯").font(MONO_MEDIUM).size(11.5))
        .padding(Padding::from([5, 8]))
        .style(ghost_button(p, 999.0))
        .on_press_maybe(
            (has_tab && !busy).then_some(Message::OpenExtractOptionsModal {
                selected_only: false,
            }),
        );

    let verify_btn = button(
        row![
            icons::shield_icon(13.0, st.ok),
            text(t.verify_short_btn).font(UI_MEDIUM).size(10.5),
        ]
        .spacing(4)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([5, 9]))
    .style(ghost_button(p, 999.0))
    .on_press_maybe((has_tab && !busy).then_some(Message::VerifyIntegrity));

    let update_pill: Option<Element<'a, Message>> = match &app.update_state {
        UpdateState::Available { offer, .. } => Some(
            button(
                row![
                    icons::sparkles_icon(12.0, st.ok),
                    text(format!("v{}", offer.manifest.version))
                        .size(10.5)
                        .font(MONO_MEDIUM)
                        .color(st.ok_text),
                ]
                .spacing(4)
                .align_y(Alignment::Center),
            )
            .padding(Padding::from([4, 9]))
            .style(move |_, _| iced::widget::button::Style {
                background: Some(iced::Background::Color(st.ok_bg)),
                text_color: st.ok_text,
                border: iced::Border {
                    color: with_alpha(st.ok, 0.50),
                    width: 1.0,
                    radius: 999.0.into(),
                },
                ..Default::default()
            })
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
                        .size(10.5)
                        .font(MONO_MEDIUM)
                        .color(st.accent_text),
                )
                .padding(Padding::from([4, 9]))
                .style(ghost_button(p, 999.0))
                .on_press(Message::OpenUpdateModal)
                .into(),
            )
        }
        _ => None,
    };

    let inspector_btn = button(text(t.ws_inspector_toggle).font(MONO_MEDIUM).size(10.0))
        .padding(Padding::from([5, 9]))
        .style(seg_button(p, app.inspector_open, 999.0))
        .on_press(Message::ToggleInspector);

    let palette_btn = button(text("Ctrl+K").size(10.0).font(MONO_MEDIUM))
        .padding(Padding::from([5, 8]))
        .style(ghost_button(p, 999.0))
        .on_press(Message::ToggleCommandPalette);

    let lang_btn = button(
        text(format!("UTF-8 {}", app.lang.code()))
            .size(10.0)
            .font(MONO_MEDIUM),
    )
    .padding(Padding::from([5, 8]))
    .style(seg_button(p, true, 999.0))
    .on_press(Message::ToggleLanguage);

    let settings_btn = button(icons::settings_icon(13.5, st.text_secondary))
        .padding(Padding::from([5, 8]))
        .style(ghost_button(p, 999.0))
        .on_press(Message::OpenSettingsModal);

    let mut right_row = row![open_btn, new_btn]
        .spacing(4)
        .align_y(Alignment::Center);
    if has_tab {
        right_row = right_row
            .push(extract_btn)
            .push(ext_opt_btn)
            .push(verify_btn);
    }
    if let Some(up) = update_pill {
        right_row = right_row.push(up);
    }
    let min_btn = button(text("–").font(UI_MEDIUM).size(12.5))
        .padding(Padding::from([3, 8]))
        .style(ghost_btn_style(st, false, 999.0))
        .on_press(Message::WindowMinimize);

    let max_btn = button(text("□").font(UI_MEDIUM).size(10.5))
        .padding(Padding::from([4, 8]))
        .style(ghost_btn_style(st, false, 999.0))
        .on_press(Message::WindowToggleMaximize);

    let close_btn = button(text("✕").font(UI_MEDIUM).size(11.0))
        .padding(Padding::from([4, 8]))
        .style(close_btn_style(st))
        .on_press(Message::WindowCloseClick);

    right_row = right_row
        .push(inspector_btn)
        .push(palette_btn)
        .push(lang_btn)
        .push(settings_btn)
        .push(v_divider(st, 15.0))
        .push(min_btn)
        .push(max_btn)
        .push(close_btn);

    let right_capsule = container(right_row)
        .padding(Padding::from([4, 7]))
        .style(header_pill_style(st));

    let drag_gap = || {
        mouse_area(space::horizontal().height(Length::Fixed(34.0))).on_press(Message::WindowDrag)
    };

    let bar = if app.tabs.is_empty() {
        row![
            left_capsule,
            drag_gap(),
            center_capsule,
            drag_gap(),
            right_capsule,
        ]
        .spacing(10)
        .align_y(Alignment::Center)
    } else {
        row![left_capsule, center_capsule, right_capsule]
            .spacing(10)
            .align_y(Alignment::Center)
    };

    container(bar)
        .padding(Padding {
            top: 10.0,
            right: 14.0,
            bottom: 4.0,
            left: 14.0,
        })
        .width(Length::Fill)
        .style(topbar_style(st))
        .into()
}
