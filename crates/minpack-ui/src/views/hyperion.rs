//! Layout 04 — Hyperion Vault Dual-Pane Commander (Archive ↔ Local Folder / Archive,
//! Working Cross-Pane Transfer Axis, Live Two-Archive Diff, and `.mpk` v2 AEAD Chunk Strip).
//! Paired with the Right Telemetry & Crypto Inspector via `minstudio_ui::workstation_split_frame`.

use crate::canvas::category_color;
use crate::canvas::telemetry::{AeadChunkStrip, AeadVerifyVisual};
use crate::i18n::tr;
use crate::message::{Message, PaneSlot};
use crate::state::{LocalDirState, MinPackApp, SecondaryPane};
use crate::theme::{
    format_bytes, ghost_button, slim_scrollable, surface_style, with_alpha, workstation_cta_button,
    workstation_pane_style, workstation_row_button,
};
use crate::views::file_list::view_sortable_file_list;
use crate::views::icons;
use iced::widget::{button, canvas, column, container, row, scrollable, space, text};
use iced::{Alignment, Color, Element, Length, Padding};
use minpack_core::ArchiveFormat;
use minstudio_ui::fonts::{MONO_BOLD, MONO_MEDIUM, UI_MEDIUM, UI_SEMIBOLD};

pub fn view_hyperion<'a>(app: &'a MinPackApp) -> Element<'a, Message> {
    let p = app.palette();
    let st = app.studio_theme();
    let t = tr(app.lang);
    let Some(tab) = app.active_tab() else {
        return space::vertical().height(0).into();
    };
    let busy = app.is_busy();

    let mut root_col = column![].spacing(10).height(Length::Fill);

    // Real `.mpk` v2 AEAD Chunk Strip — shown ONLY when an `.mpk` v2 Vault is open!
    if tab.archive.driver.format() == ArchiveFormat::MpkVault {
        let total_chunks = tab.archive.driver.total_aead_chunks();
        let (verified_chunks, state, status_label, badge_col) = match &tab.verified_report {
            None => (
                0u64,
                AeadVerifyVisual::Unverified,
                format!("0/{total_chunks} • {}", t.aead_unverified),
                st.text_muted,
            ),
            Some(rep) if rep.ok => (
                rep.chunks_verified.max(total_chunks),
                AeadVerifyVisual::Verified,
                format!(
                    "{}/{} • {} ✓",
                    rep.chunks_verified,
                    rep.chunks_total.max(total_chunks),
                    t.aead_verified
                ),
                st.ok_text,
            ),
            Some(rep) => (
                rep.chunks_verified,
                AeadVerifyVisual::Failed,
                format!(
                    "{}/{} • {} ({})",
                    rep.chunks_verified,
                    rep.chunks_total.max(total_chunks),
                    t.aead_failed,
                    rep.failures.len()
                ),
                st.danger_text,
            ),
        };

        let aead_card = container(
            column![
                row![
                    icons::shield_icon(14.0, badge_col),
                    text(t.aead_chunks_title)
                        .size(9.8)
                        .font(MONO_BOLD)
                        .color(st.warn_text),
                    space::horizontal(),
                    text(status_label)
                        .size(10.0)
                        .font(MONO_MEDIUM)
                        .color(badge_col),
                    if tab.verified_report.is_some() {
                        Element::from(
                            button(text("Report").font(MONO_MEDIUM).size(9.5))
                                .padding(Padding::from([2, 8]))
                                .style(ghost_button(p, 999.0))
                                .on_press(Message::OpenVerifyReportModal),
                        )
                    } else {
                        Element::from(
                            button(text(t.verify_integrity).font(MONO_MEDIUM).size(9.5))
                                .padding(Padding::from([2, 8]))
                                .style(ghost_button(p, 999.0))
                                .on_press_maybe((!busy).then_some(Message::VerifyIntegrity)),
                        )
                    },
                ]
                .spacing(8)
                .align_y(Alignment::Center),
                canvas(AeadChunkStrip {
                    verified_chunks,
                    total_chunks,
                    state,
                    palette: p,
                })
                .width(Length::Fill)
                .height(Length::Fixed(12.0)),
            ]
            .spacing(6),
        )
        .padding(Padding::from([8, 12]))
        .width(Length::Fill)
        .style(surface_style(st.warn_bg, with_alpha(st.warn, 0.42), 12.0));

        root_col = root_col.push(aead_card);
    }

    // Left Pane: Active Archive
    let left_pane = container(
        column![
            row![
                icons::file_icon_for_category(
                    minpack_core::FileCategory::ArchivesAndIso,
                    14.0,
                    st.accent_text
                ),
                text(&tab.title)
                    .size(11.8)
                    .font(UI_SEMIBOLD)
                    .color(st.text_primary),
                space::horizontal(),
                text(tab.archive.driver.format().display_name())
                    .size(9.8)
                    .font(MONO_MEDIUM)
                    .color(st.accent_text),
            ]
            .spacing(7)
            .align_y(Alignment::Center),
            view_sortable_file_list(app, true),
        ]
        .spacing(7)
        .height(Length::Fill),
    )
    .padding(11)
    .width(Length::FillPortion(5))
    .height(Length::Fill)
    .style(workstation_pane_style(st, 16.0));

    // Middle Working Transfer Axis
    let can_l2r = !busy && !matches!(app.secondary, SecondaryPane::Empty);
    let can_r2l = !busy
        && tab.is_editable()
        && match &app.secondary {
            SecondaryPane::Local(l) => l.selected.is_some(),
            SecondaryPane::Archive(_) => true,
            SecondaryPane::Empty => false,
        };

    let center_axis = container(
        column![
            space::vertical(),
            button(icons::arrow_right_icon(15.0, Color::WHITE))
                .padding(10)
                .style(workstation_cta_button(st, 10.0))
                .on_press_maybe(can_l2r.then_some(Message::TransferLeftToRight)),
            text("L → R")
                .size(9.2)
                .font(MONO_MEDIUM)
                .color(st.text_muted),
            space::vertical().height(6),
            button(icons::arrow_left_icon(15.0, st.text_primary))
                .padding(10)
                .style(ghost_button(p, 10.0))
                .on_press_maybe(can_r2l.then_some(Message::TransferRightToLeft)),
            text("R → L")
                .size(9.2)
                .font(MONO_MEDIUM)
                .color(st.text_muted),
            space::vertical(),
        ]
        .spacing(4)
        .align_x(Alignment::Center),
    )
    .width(Length::Fixed(50.0))
    .height(Length::Fill)
    .align_x(Alignment::Center);

    // Right Pane: Local Filesystem Browser OR Second Archive OR Empty Launcher
    let right_pane: Element<'a, Message> = match &app.secondary {
        SecondaryPane::Empty => container(
            column![
                icons::hard_drive_icon(34.0, st.accent_from),
                text(t.right_pane_empty)
                    .font(UI_MEDIUM)
                    .size(12.0)
                    .color(st.text_secondary),
                row![
                    button(
                        row![
                            icons::folder_icon(13.5, Color::WHITE),
                            text(t.browse_local_folder).font(UI_SEMIBOLD).size(11.5),
                        ]
                        .spacing(6)
                        .align_y(Alignment::Center),
                    )
                    .padding(Padding::from([8, 14]))
                    .style(workstation_cta_button(st, 999.0))
                    .on_press(Message::NavigateLocalDir(
                        PaneSlot::Secondary,
                        LocalDirState::default_home_dir()
                    )),
                    button(
                        row![
                            icons::file_icon_for_category(
                                minpack_core::FileCategory::ArchivesAndIso,
                                13.5,
                                st.accent_text
                            ),
                            text(t.open_second_archive).font(UI_MEDIUM).size(11.5),
                        ]
                        .spacing(6)
                        .align_y(Alignment::Center),
                    )
                    .padding(Padding::from([8, 14]))
                    .style(ghost_button(p, 999.0))
                    .on_press(Message::PickOpenArchive(PaneSlot::Secondary)),
                ]
                .spacing(8),
            ]
            .spacing(12)
            .align_x(Alignment::Center),
        )
        .padding(24)
        .width(Length::FillPortion(5))
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .style(workstation_pane_style(st, 16.0))
        .into(),

        SecondaryPane::Local(local) => {
            let mut list = column![].spacing(3);
            if local.dir.parent().is_some() {
                list = list.push(
                    button(
                        row![
                            icons::folder_icon(14.0, st.warn),
                            text("..").font(MONO_MEDIUM).size(11.5)
                        ]
                        .spacing(8)
                        .align_y(Alignment::Center),
                    )
                    .width(Length::Fill)
                    .padding(Padding::from([6, 8]))
                    .style(workstation_row_button(st, false, false, false, 9.0))
                    .on_press(Message::NavigateLocalParent(PaneSlot::Secondary)),
                );
            }
            if let Some(ref err) = local.error {
                list = list.push(text(err).size(11.2).color(st.danger_text));
            }
            for entry in local.entries.iter().take(500) {
                let is_sel = local.selected.as_ref() == Some(&entry.path);
                let icon: Element<'a, Message> = if entry.is_dir {
                    icons::folder_icon(14.0, st.warn).into()
                } else {
                    icons::file_icon_for_category(
                        minpack_core::FileCategory::Other,
                        14.0,
                        st.text_secondary,
                    )
                    .into()
                };
                list = list.push(
                    button(
                        row![
                            icon,
                            text(&entry.name).font(UI_MEDIUM).size(11.6),
                            space::horizontal(),
                            text(crate::theme::format_short_time(entry.modified_ts))
                                .size(9.5)
                                .font(MONO_MEDIUM)
                                .color(st.text_muted),
                            text(if entry.is_dir {
                                "DIR".to_string()
                            } else {
                                format_bytes(entry.size)
                            })
                            .size(10.0)
                            .font(MONO_MEDIUM)
                            .color(st.text_muted),
                        ]
                        .spacing(8)
                        .align_y(Alignment::Center),
                    )
                    .width(Length::Fill)
                    .padding(Padding::from([6, 8]))
                    .style(workstation_row_button(
                        st,
                        is_sel,
                        !entry.is_dir,
                        false,
                        9.0,
                    ))
                    .on_press(Message::SelectLocalEntry(
                        PaneSlot::Secondary,
                        entry.path.clone(),
                    )),
                );
            }

            container(
                column![
                    row![
                        icons::hard_drive_icon(14.0, st.ok),
                        text(local.dir.display().to_string())
                            .size(10.5)
                            .font(MONO_MEDIUM)
                            .color(st.text_primary),
                        space::horizontal(),
                        button(text("Explorer").font(UI_MEDIUM).size(10.0))
                            .padding(Padding::from([3, 8]))
                            .style(ghost_button(p, 999.0))
                            .on_press(Message::OpenFolderInExplorer(local.dir.clone())),
                        button(text(t.choose_folder_btn).font(UI_MEDIUM).size(10.0))
                            .padding(Padding::from([3, 8]))
                            .style(ghost_button(p, 999.0))
                            .on_press(Message::PickLocalFolder(PaneSlot::Secondary)),
                        button(text("✕").font(MONO_MEDIUM).size(10.5))
                            .padding(Padding::from([3, 7]))
                            .style(ghost_button(p, 999.0))
                            .on_press(Message::CloseSecondaryPane),
                    ]
                    .spacing(5)
                    .align_y(Alignment::Center),
                    scrollable(list)
                        .height(Length::Fill)
                        .style(slim_scrollable(p)),
                ]
                .spacing(7)
                .height(Length::Fill),
            )
            .padding(11)
            .width(Length::FillPortion(5))
            .height(Length::Fill)
            .style(workstation_pane_style(st, 16.0))
            .into()
        }

        SecondaryPane::Archive(sec) => {
            // Live two-archive comparison map: path -> (size, crc32)
            let left_map: std::collections::HashMap<&str, (u64, Option<u32>)> = tab
                .archive
                .vfs
                .nodes
                .iter()
                .filter(|n| !n.is_dir && !(app.hide_junk && n.is_junk))
                .map(|n| (n.path.as_str(), (n.size, n.crc32)))
                .collect();
            let mut only_right = 0usize;
            let mut modified = 0usize;
            let mut identical = 0usize;
            let mut seen_right = std::collections::HashSet::new();
            for n in sec
                .archive
                .vfs
                .nodes
                .iter()
                .filter(|n| !n.is_dir && !(app.hide_junk && n.is_junk))
            {
                seen_right.insert(n.path.as_str());
                match left_map.get(n.path.as_str()) {
                    None => only_right += 1,
                    Some(&(lsz, lcrc)) => {
                        if lsz == n.size && (lcrc.is_none() || n.crc32.is_none() || lcrc == n.crc32)
                        {
                            identical += 1;
                        } else {
                            modified += 1;
                        }
                    }
                }
            }
            let only_left = left_map.keys().filter(|k| !seen_right.contains(*k)).count();
            let diff_summary = match app.lang {
                crate::i18n::Language::Vi => format!(
                    "So sánh: chỉ trái {only_left} • chỉ phải {only_right} • khác {modified} • giống {identical}"
                ),
                crate::i18n::Language::En => format!(
                    "Compare: left-only {only_left} • right-only {only_right} • modified {modified} • same {identical}"
                ),
            };

            let items = sec.archive.vfs.list_dir(&sec.current_dir, app.hide_junk);
            let mut list = column![].spacing(3);
            if !sec.current_dir.is_empty() {
                list = list.push(
                    button(
                        row![
                            icons::folder_icon(14.0, st.warn),
                            text("..").font(MONO_MEDIUM).size(11.5)
                        ]
                        .spacing(8)
                        .align_y(Alignment::Center),
                    )
                    .width(Length::Fill)
                    .padding(Padding::from([6, 8]))
                    .style(workstation_row_button(st, false, false, false, 9.0))
                    .on_press(Message::NavigateParent(PaneSlot::Secondary)),
                );
            }
            for item in items.into_iter().take(500) {
                let is_sel = sec.selection.is_selected(&item.path);
                let msg = if item.is_dir {
                    Message::NavigateDir(PaneSlot::Secondary, item.path.clone())
                } else {
                    Message::SelectEntry(PaneSlot::Secondary, item.path.clone())
                };
                let icon: Element<'a, Message> = if item.is_dir {
                    icons::folder_icon(14.0, st.warn).into()
                } else {
                    let cat = minpack_core::FileCategory::classify(&item.extension, item.encrypted);
                    icons::file_icon_for_category(cat, 14.0, category_color(cat, p)).into()
                };
                let (diff_tag, diff_col) = if item.is_dir {
                    ("", st.text_muted)
                } else {
                    match left_map.get(item.path.as_str()) {
                        None => ("NEW", st.ok_text),
                        Some(&(lsz, lcrc))
                            if lsz == item.size
                                && (lcrc.is_none()
                                    || item.crc32.is_none()
                                    || lcrc == item.crc32) =>
                        {
                            ("=", st.text_muted)
                        }
                        Some(_) => ("DIFF", st.warn_text),
                    }
                };
                list = list.push(
                    button(
                        row![
                            icon,
                            text(item.name).font(UI_MEDIUM).size(11.6),
                            space::horizontal(),
                            text(diff_tag).size(9.5).font(MONO_BOLD).color(diff_col),
                            text(if item.is_dir {
                                "DIR".to_string()
                            } else {
                                format_bytes(item.size)
                            })
                            .size(10.0)
                            .font(MONO_MEDIUM)
                            .color(st.text_muted),
                        ]
                        .spacing(8)
                        .align_y(Alignment::Center),
                    )
                    .width(Length::Fill)
                    .padding(Padding::from([6, 8]))
                    .style(workstation_row_button(st, is_sel, !item.is_dir, false, 9.0))
                    .on_press(msg),
                );
            }

            container(
                column![
                    row![
                        icons::file_icon_for_category(
                            minpack_core::FileCategory::ArchivesAndIso,
                            14.0,
                            st.warn
                        ),
                        text(&sec.title)
                            .size(11.8)
                            .font(UI_SEMIBOLD)
                            .color(st.text_primary),
                        space::horizontal(),
                        button(text(t.local_folder_badge).font(MONO_MEDIUM).size(9.2))
                            .padding(Padding::from([3, 8]))
                            .style(ghost_button(p, 999.0))
                            .on_press(Message::NavigateLocalDir(
                                PaneSlot::Secondary,
                                LocalDirState::default_home_dir()
                            )),
                        button(text("✕").font(MONO_MEDIUM).size(10.5))
                            .padding(Padding::from([3, 7]))
                            .style(ghost_button(p, 999.0))
                            .on_press(Message::CloseSecondaryPane),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                    container(
                        text(diff_summary)
                            .size(9.8)
                            .font(MONO_MEDIUM)
                            .color(st.accent_text),
                    )
                    .padding(Padding::from([4, 8]))
                    .width(Length::Fill)
                    .style(surface_style(p.input_bg, st.border_hairline, 8.0)),
                    scrollable(list)
                        .height(Length::Fill)
                        .style(slim_scrollable(p)),
                ]
                .spacing(7)
                .height(Length::Fill),
            )
            .padding(11)
            .width(Length::FillPortion(5))
            .height(Length::Fill)
            .style(workstation_pane_style(st, 16.0))
            .into()
        }
    };

    root_col = root_col.push(
        row![left_pane, center_axis, right_pane]
            .spacing(8)
            .height(Length::Fill),
    );

    root_col.width(Length::Fill).into()
}
