//! Layout 04 — Hyperion Vault (Real Dual-Pane Commander: Archive ↔ Local Folder / Archive,
//! Working Cross-Pane Transfer Axis, Real `.mpk` v2 AEAD Chunk Verification Strip).

use crate::canvas::category_color;
use crate::canvas::telemetry::{AeadChunkStrip, AeadVerifyVisual};
use crate::i18n::tr;
use crate::message::{Message, PaneSlot};
use crate::state::{LocalDirState, MinPackApp, SecondaryPane};
use crate::theme::{
    elevated_card_style, format_bytes, ghost_button, primary_button, row_button, slim_scrollable,
    surface_style, with_alpha,
};
use crate::views::file_list::view_sortable_file_list;
use crate::views::icons;
use crate::views::preview_pane::view_preview_body;
use iced::widget::{button, canvas, column, container, row, scrollable, space, text};
use iced::{Alignment, Element, Font, Length};
use minpack_core::ArchiveFormat;

pub fn view_hyperion<'a>(app: &'a MinPackApp) -> Element<'a, Message> {
    let p = app.palette();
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
                p.text_muted,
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
                p.success,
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
                p.danger,
            ),
        };

        let aead_card = container(
            column![
                row![
                    icons::shield_icon(14.0, badge_col),
                    text(t.aead_chunks_title)
                        .size(10)
                        .font(Font {
                            weight: iced::font::Weight::Bold,
                            ..Font::DEFAULT
                        })
                        .color(p.warning),
                    space::horizontal(),
                    text(status_label)
                        .size(10.5)
                        .font(Font::MONOSPACE)
                        .color(badge_col),
                    if tab.verified_report.is_some() {
                        Element::from(
                            button(text("Report").size(10))
                                .padding([2, 8])
                                .style(ghost_button(p, 6.0))
                                .on_press(Message::OpenVerifyReportModal),
                        )
                    } else {
                        Element::from(
                            button(text(t.verify_integrity).size(10))
                                .padding([2, 8])
                                .style(ghost_button(p, 6.0))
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
                .height(Length::Fixed(14.0)),
            ]
            .spacing(6),
        )
        .padding([8, 12])
        .width(Length::Fill)
        .style(surface_style(
            p.warning_soft,
            with_alpha(p.warning, 0.35),
            11.0,
        ));

        root_col = root_col.push(aead_card);
    }

    // Left Pane: Active Archive
    let left_pane = container(
        column![
            row![
                icons::file_icon_for_category(
                    minpack_core::FileCategory::ArchivesAndIso,
                    14.0,
                    p.accent
                ),
                text(&tab.title)
                    .size(12)
                    .font(Font {
                        weight: iced::font::Weight::Bold,
                        ..Font::DEFAULT
                    })
                    .color(p.text_primary),
                space::horizontal(),
                text(tab.archive.driver.format().display_name())
                    .size(10)
                    .font(Font::MONOSPACE)
                    .color(p.accent),
            ]
            .spacing(7)
            .align_y(Alignment::Center),
            view_sortable_file_list(app, true),
        ]
        .spacing(7)
        .height(Length::Fill),
    )
    .padding(10)
    .width(Length::FillPortion(5))
    .height(Length::Fill)
    .style(elevated_card_style(p, 12.0));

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
            button(icons::arrow_right_icon(16.0, p.accent_fg))
                .padding([10, 10])
                .style(primary_button(p, 9.0))
                .on_press_maybe(can_l2r.then_some(Message::TransferLeftToRight)),
            text("L → R")
                .size(9.5)
                .font(Font::MONOSPACE)
                .color(p.text_muted),
            space::vertical().height(6),
            button(icons::arrow_left_icon(16.0, p.text_primary))
                .padding([10, 10])
                .style(ghost_button(p, 9.0))
                .on_press_maybe(can_r2l.then_some(Message::TransferRightToLeft)),
            text("R → L")
                .size(9.5)
                .font(Font::MONOSPACE)
                .color(p.text_muted),
            space::vertical(),
        ]
        .spacing(4)
        .align_x(Alignment::Center),
    )
    .width(Length::Fixed(54.0))
    .height(Length::Fill)
    .align_x(Alignment::Center);

    // Right Pane: Local Filesystem Browser OR Second Archive OR Empty Launcher
    let right_pane: Element<'a, Message> = match &app.secondary {
        SecondaryPane::Empty => container(
            column![
                icons::hard_drive_icon(34.0, p.accent),
                text(t.right_pane_empty).size(12).color(p.text_secondary),
                row![
                    button(
                        row![
                            icons::folder_icon(14.0, p.accent_fg),
                            text(t.browse_local_folder).size(12),
                        ]
                        .spacing(6)
                        .align_y(Alignment::Center),
                    )
                    .padding([8, 14])
                    .style(primary_button(p, 9.0))
                    .on_press(Message::NavigateLocalDir(
                        PaneSlot::Secondary,
                        LocalDirState::default_home_dir()
                    )),
                    button(
                        row![
                            icons::file_icon_for_category(
                                minpack_core::FileCategory::ArchivesAndIso,
                                14.0,
                                p.accent
                            ),
                            text(t.open_second_archive).size(12),
                        ]
                        .spacing(6)
                        .align_y(Alignment::Center),
                    )
                    .padding([8, 14])
                    .style(ghost_button(p, 9.0))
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
        .style(elevated_card_style(p, 12.0))
        .into(),

        SecondaryPane::Local(local) => {
            let mut list = column![].spacing(2);
            if local.dir.parent().is_some() {
                list = list.push(
                    button(
                        row![icons::folder_icon(14.0, p.warning), text("..").size(12)]
                            .spacing(8)
                            .align_y(Alignment::Center),
                    )
                    .width(Length::Fill)
                    .padding([5, 8])
                    .style(row_button(p, false, false, 7.0))
                    .on_press(Message::NavigateLocalParent(PaneSlot::Secondary)),
                );
            }
            if let Some(ref err) = local.error {
                list = list.push(text(err).size(11.5).color(p.danger));
            }
            for entry in local.entries.iter().take(500) {
                let is_sel = local.selected.as_ref() == Some(&entry.path);
                let icon: Element<'a, Message> = if entry.is_dir {
                    icons::folder_icon(14.0, p.warning).into()
                } else {
                    icons::file_icon_for_category(
                        minpack_core::FileCategory::Other,
                        14.0,
                        p.text_secondary,
                    )
                    .into()
                };
                list = list.push(
                    button(
                        row![
                            icon,
                            text(&entry.name).size(12),
                            space::horizontal(),
                            text(crate::theme::format_short_time(entry.modified_ts))
                                .size(9.5)
                                .font(Font::MONOSPACE)
                                .color(p.text_muted),
                            text(if entry.is_dir {
                                "DIR".to_string()
                            } else {
                                format_bytes(entry.size)
                            })
                            .size(10.5)
                            .font(Font::MONOSPACE)
                            .color(p.text_muted),
                        ]
                        .spacing(8)
                        .align_y(Alignment::Center),
                    )
                    .width(Length::Fill)
                    .padding([5, 8])
                    .style(row_button(p, is_sel, false, 7.0))
                    .on_press(Message::SelectLocalEntry(
                        PaneSlot::Secondary,
                        entry.path.clone(),
                    )),
                );
            }

            container(
                column![
                    row![
                        icons::hard_drive_icon(14.0, p.success),
                        text(local.dir.display().to_string())
                            .size(11)
                            .font(Font::MONOSPACE)
                            .color(p.text_primary),
                        space::horizontal(),
                        button(text("Explorer").size(10.5))
                            .padding([3, 7])
                            .style(ghost_button(p, 6.0))
                            .on_press(Message::OpenFolderInExplorer(local.dir.clone())),
                        button(text(t.choose_folder_btn).size(10.5))
                            .padding([3, 7])
                            .style(ghost_button(p, 6.0))
                            .on_press(Message::PickLocalFolder(PaneSlot::Secondary)),
                        button(text("✕").size(11))
                            .padding([3, 7])
                            .style(ghost_button(p, 6.0))
                            .on_press(Message::CloseSecondaryPane),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                    scrollable(list)
                        .height(Length::Fill)
                        .style(slim_scrollable(p)),
                ]
                .spacing(7)
                .height(Length::Fill),
            )
            .padding(10)
            .width(Length::FillPortion(5))
            .height(Length::Fill)
            .style(elevated_card_style(p, 12.0))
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
            let mut list = column![].spacing(2);
            if !sec.current_dir.is_empty() {
                list = list.push(
                    button(
                        row![icons::folder_icon(14.0, p.warning), text("..").size(12)]
                            .spacing(8)
                            .align_y(Alignment::Center),
                    )
                    .width(Length::Fill)
                    .padding([5, 8])
                    .style(row_button(p, false, false, 7.0))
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
                    icons::folder_icon(14.0, p.warning).into()
                } else {
                    let cat = minpack_core::FileCategory::classify(&item.extension, item.encrypted);
                    icons::file_icon_for_category(cat, 14.0, category_color(cat, p)).into()
                };
                let (diff_tag, diff_col) = if item.is_dir {
                    ("", p.text_muted)
                } else {
                    match left_map.get(item.path.as_str()) {
                        None => ("NEW", p.success),
                        Some(&(lsz, lcrc))
                            if lsz == item.size
                                && (lcrc.is_none()
                                    || item.crc32.is_none()
                                    || lcrc == item.crc32) =>
                        {
                            ("=", p.text_muted)
                        }
                        Some(_) => ("DIFF", p.warning),
                    }
                };
                list = list.push(
                    button(
                        row![
                            icon,
                            text(item.name).size(12),
                            space::horizontal(),
                            text(diff_tag)
                                .size(9.5)
                                .font(Font::MONOSPACE)
                                .color(diff_col),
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
                    .padding([5, 8])
                    .style(row_button(p, is_sel, false, 7.0))
                    .on_press(msg),
                );
            }

            container(
                column![
                    row![
                        icons::file_icon_for_category(
                            minpack_core::FileCategory::ArchivesAndIso,
                            14.0,
                            p.warning
                        ),
                        text(&sec.title)
                            .size(12)
                            .font(Font {
                                weight: iced::font::Weight::Bold,
                                ..Font::DEFAULT
                            })
                            .color(p.text_primary),
                        space::horizontal(),
                        button(text(t.local_folder_badge).size(9.5))
                            .padding([3, 7])
                            .style(ghost_button(p, 6.0))
                            .on_press(Message::NavigateLocalDir(
                                PaneSlot::Secondary,
                                LocalDirState::default_home_dir()
                            )),
                        button(text("✕").size(11))
                            .padding([3, 7])
                            .style(ghost_button(p, 6.0))
                            .on_press(Message::CloseSecondaryPane),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                    container(
                        text(diff_summary)
                            .size(10)
                            .font(Font::MONOSPACE)
                            .color(p.accent),
                    )
                    .padding([4, 8])
                    .width(Length::Fill)
                    .style(surface_style(p.input_bg, p.border_subtle, 6.0)),
                    scrollable(list)
                        .height(Length::Fill)
                        .style(slim_scrollable(p)),
                ]
                .spacing(7)
                .height(Length::Fill),
            )
            .padding(10)
            .width(Length::FillPortion(5))
            .height(Length::Fill)
            .style(elevated_card_style(p, 12.0))
            .into()
        }
    };

    // Compact live RAM preview drawer on far right
    let preview_drawer = container(
        scrollable(view_preview_body(app, true))
            .height(Length::Fill)
            .style(slim_scrollable(p)),
    )
    .padding(10)
    .width(Length::Fixed(310.0))
    .height(Length::Fill)
    .style(elevated_card_style(p, 12.0));

    root_col = root_col.push(
        row![left_pane, center_axis, right_pane, preview_drawer]
            .spacing(8)
            .height(Length::Fill),
    );

    container(root_col)
        .padding(12)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}
