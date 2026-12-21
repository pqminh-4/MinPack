//! MinDesign v3.2 Option 3 — Pro Workstation Right Telemetry & Crypto Inspector Sidebar.
//!
//! Hosted inside `minstudio_ui::workstation_split_frame` (`workstation_inspector_style`),
//! delivering dense ~92% dark-frost legibility with `JetBrains Mono` tabular numbers:
//! - Real-time compression ratio telemetry + interactive Sunburst chart
//! - Codec / compression breakdown (Zstd / LZMA2 / Deflate / `.mpk` AEAD) + live Win32 CPU cores
//! - Argon2id / AES-256-GCM AEAD Vault security verification badge
//! - Selected item metadata & BLAKE3 / CRC32 checksum readout with 1-click Copy Hash
//! - Integrated Zero-Disk RAM Preview + Mojibake UTF-8 NFC repair status + Hyperion Extract CTA

use crate::canvas::sunburst::SunburstChart;
use crate::canvas::telemetry::CpuThreadsCanvas;
use crate::i18n::{Language, tr};
use crate::message::{Message, PaneSlot};
use crate::state::{MinPackApp, PreviewState};
use crate::theme::{
    format_bytes, format_ratio, ghost_button, slim_scrollable, surface_style, with_alpha,
    workstation_cta_button, workstation_subcard_style,
};
use crate::views::icons;
use crate::views::preview_pane::{view_mojibake_card, view_preview_body};
use iced::widget::{button, canvas, column, container, row, scrollable, space, text};
use iced::{Alignment, Color, Element, Length, Padding};
use minpack_core::{ArchiveFormat, CreateFormat, VfsItem};
use minstudio_ui::fonts::{DISPLAY_SEMIBOLD, MONO_BOLD, MONO_MEDIUM, UI_MEDIUM, UI_SEMIBOLD};
use minstudio_ui::theme::badge_pill_style;
use minstudio_ui::widgets::h_divider;
use std::collections::BTreeMap;

/// Renders the Right Telemetry & Crypto Inspector pane (placed inside `workstation_split_frame`).
pub fn view_workstation_inspector<'a>(app: &'a MinPackApp) -> Element<'a, Message> {
    if app.active_tab().is_some() {
        view_archive_inspector(app)
    } else {
        view_welcome_inspector(app)
    }
}

fn view_archive_inspector<'a>(app: &'a MinPackApp) -> Element<'a, Message> {
    let p = app.palette();
    let st = app.studio_theme();
    let t = tr(app.lang);
    let is_vi = matches!(app.lang, Language::Vi);
    let busy = app.is_busy();
    let Some(tab) = app.active_tab() else {
        return space::vertical().height(0).into();
    };

    let summary = &tab.archive.vfs.summary;
    let format = tab.archive.driver.format();
    let is_vault = format == ArchiveFormat::MpkVault;
    let enc_report = &tab.archive.encoding_report;

    // Header: TELEMETRY & CRYPTO + Encoding Badge
    let enc_badge_label = if enc_report.applied_encoding.contains("UTF-8") {
        "UTF-8 NFC"
    } else {
        enc_report.applied_encoding.as_str()
    };
    let header = row![
        text(t.ws_inspector_title)
            .font(MONO_BOLD)
            .size(10.0)
            .color(st.text_muted),
        space::horizontal(),
        container(
            text(enc_badge_label)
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
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    // 1. Real-Time Compression Ratio & Codec Telemetry Card
    let ratio_saved = summary.ratio_percent.clamp(0.0, 99.9);
    let ratio_packed = if summary.total_uncompressed > 0 {
        ((tab.archive.archive_size as f64 / summary.total_uncompressed as f64) * 100.0)
            .clamp(0.0, 999.9)
    } else {
        0.0
    };

    // Collect top codec methods present in archive entries
    let codec_counts = summarize_codecs(&tab.archive.vfs.nodes, format);
    let mut codec_row = row![].spacing(5).align_y(Alignment::Center);
    for (codec_name, count) in codec_counts.iter().take(3) {
        let chip_col = codec_accent(codec_name, st);
        codec_row = codec_row.push(
            container(
                text(format!("{codec_name} · {count}"))
                    .font(MONO_MEDIUM)
                    .size(9.5)
                    .color(chip_col),
            )
            .padding(Padding::from([2, 7]))
            .style(badge_pill_style(
                with_alpha(chip_col, if st.is_dark { 0.16 } else { 0.12 }),
                with_alpha(chip_col, 0.42),
                chip_col,
            )),
        );
    }
    if tab.archive.driver.is_solid() {
        codec_row = codec_row.push(
            container(text("SOLID").font(MONO_BOLD).size(9.0).color(st.warn_text))
                .padding(Padding::from([2, 6]))
                .style(badge_pill_style(
                    st.warn_bg,
                    with_alpha(st.warn, 0.42),
                    st.warn_text,
                )),
        );
    }

    let avg_cpu = if app.core_loads.is_empty() {
        0.0
    } else {
        (app.core_loads.iter().sum::<f32>() / app.core_loads.len() as f32) * 100.0
    };

    let telemetry_card = container(
        column![
            row![
                text(t.compression_canvas_title)
                    .font(MONO_BOLD)
                    .size(9.0)
                    .color(st.text_muted),
                space::horizontal(),
                text(format.display_name())
                    .font(MONO_MEDIUM)
                    .size(9.5)
                    .color(st.accent_text),
            ]
            .align_y(Alignment::Center),
            row![
                column![
                    text(format!("{ratio_packed:.1}%"))
                        .font(MONO_BOLD)
                        .size(20.0)
                        .color(st.text_primary),
                    text(format!(
                        "−{ratio_saved:.1}% {}",
                        t.saved_label.to_lowercase()
                    ))
                    .font(MONO_MEDIUM)
                    .size(10.0)
                    .color(st.ok_text),
                    space::vertical().height(4),
                    text(format!(
                        "{} → {}",
                        format_bytes(summary.total_uncompressed),
                        format_bytes(tab.archive.archive_size)
                    ))
                    .font(MONO_MEDIUM)
                    .size(10.0)
                    .color(st.text_secondary),
                    text(format!(
                        "{} {} • {} {}",
                        summary.total_files,
                        t.files_unit,
                        summary.total_dirs,
                        if is_vi { "thư mục" } else { "dirs" }
                    ))
                    .font(MONO_MEDIUM)
                    .size(9.5)
                    .color(st.text_muted),
                ]
                .spacing(2)
                .width(Length::Fill),
                canvas(SunburstChart {
                    stats: tab.archive.vfs.category_breakdown(app.hide_junk),
                    savings_percent: summary.ratio_percent,
                    saved_label: t.saved_label,
                    active_filter: app.category_filter,
                    palette: p,
                })
                .width(Length::Fixed(108.0))
                .height(Length::Fixed(108.0)),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            codec_row,
            row![
                text(format!("{}T CPU", app.core_loads.len().max(1)))
                    .font(MONO_MEDIUM)
                    .size(9.2)
                    .color(st.text_muted),
                container(
                    canvas(CpuThreadsCanvas {
                        loads: app.core_loads.clone(),
                        active: app.busy_label.is_some(),
                        palette: p,
                    })
                    .width(Length::Fill)
                    .height(Length::Fixed(24.0)),
                )
                .width(Length::Fill),
                text(format!("{avg_cpu:02.0}%"))
                    .font(MONO_MEDIUM)
                    .size(9.5)
                    .color(if avg_cpu > 55.0 {
                        st.warn_text
                    } else {
                        st.ok_text
                    }),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        ]
        .spacing(8),
    )
    .padding(10)
    .width(Length::Fill)
    .style(workstation_subcard_style(st, 12.0));

    // 2. Argon2id / AEAD Vault Security & Integrity Badge
    let enc_summary = tab.archive.driver.encryption_summary();
    let total_chunks = tab.archive.driver.total_aead_chunks();
    let (sec_title, sec_detail, sec_col, sec_bg) = if let Some(ref rep) = tab.verified_report {
        if rep.ok {
            let detail = if rep.chunks_total > 0 {
                format!(
                    "AEAD {}/{} • {} ms • BLAKE3 ✓",
                    rep.chunks_verified, rep.chunks_total, rep.elapsed_ms
                )
            } else {
                format!(
                    "{} {} • {} ms • CRC32 ✓",
                    rep.files_checked, t.files_unit, rep.elapsed_ms
                )
            };
            (
                t.verify_passed_badge.to_string(),
                detail,
                st.ok_text,
                st.ok_bg,
            )
        } else {
            (
                t.verify_failed_badge.to_string(),
                format!("{} errors", rep.failures.len()),
                st.danger_text,
                st.danger_bg,
            )
        }
    } else if is_vault {
        (
            "Argon2id + AES-256-GCM".to_string(),
            format!(
                "{} • {total_chunks} AEAD chunks",
                enc_summary.unwrap_or_else(|| ".mpk v2 Vault".to_string())
            ),
            st.warn_text,
            st.warn_bg,
        )
    } else if summary.has_encrypted_entries || enc_summary.is_some() {
        (
            enc_summary.unwrap_or_else(|| "AES-256 Encrypted".to_string()),
            format!("{} • {}", t.ws_zip_slip_guard, t.aead_unverified),
            st.warn_text,
            st.warn_bg,
        )
    } else {
        (
            format!("{} ✓", t.ws_zip_slip_guard),
            if is_vi {
                "Chống thoát đường dẫn & Zip-Bomb hoạt động".to_string()
            } else {
                "Path traversal & Zip-Bomb protection active".to_string()
            },
            st.ok_text,
            st.ok_bg,
        )
    };

    let verify_action_btn: Element<'a, Message> = if tab.verified_report.is_some() {
        button(
            text(if is_vi { "Báo cáo" } else { "Report" })
                .font(MONO_MEDIUM)
                .size(9.5),
        )
        .padding(Padding::from([3, 8]))
        .style(ghost_button(p, 999.0))
        .on_press(Message::OpenVerifyReportModal)
        .into()
    } else {
        button(
            text(if is_vi { "Kiểm tra" } else { "Verify" })
                .font(MONO_MEDIUM)
                .size(9.5),
        )
        .padding(Padding::from([3, 8]))
        .style(ghost_button(p, 999.0))
        .on_press_maybe((!busy).then_some(Message::VerifyIntegrity))
        .into()
    };

    let crypto_card = container(
        row![
            icons::shield_icon(15.0, sec_col),
            column![
                text(sec_title).font(UI_SEMIBOLD).size(11.0).color(sec_col),
                text(sec_detail)
                    .font(MONO_MEDIUM)
                    .size(9.3)
                    .color(st.text_secondary),
            ]
            .spacing(1)
            .width(Length::Fill),
            verify_action_btn,
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([8, 10]))
    .width(Length::Fill)
    .style(surface_style(sec_bg, with_alpha(sec_col, 0.38), 11.0));

    // 3. Selected Item Metadata & BLAKE3 / CRC32 Checksum Readout
    let selected_item: Option<&VfsItem> = tab
        .selection
        .primary
        .as_deref()
        .and_then(|path| tab.archive.vfs.nodes.iter().find(|n| n.path == path));

    let blake3_opt: Option<&str> = match &app.preview {
        PreviewState::Code { blake3_short, .. } | PreviewState::Hex { blake3_short, .. } => {
            Some(blake3_short.as_str())
        }
        _ => None,
    };

    let copyable_hash: Option<String> = blake3_opt
        .map(|b| format!("BLAKE3:{b}"))
        .or_else(|| selected_item.and_then(|it| it.crc32.map(|c| format!("{c:08X}"))));

    let mut scroll_col = column![telemetry_card, crypto_card].spacing(9);

    if let Some(item) = selected_item {
        let method_lbl = if item.method.is_empty() {
            if item.is_dir {
                "DIR".to_string()
            } else {
                format.display_name().to_string()
            }
        } else {
            item.method.clone()
        };

        let checksum_line = match (blake3_opt, item.crc32) {
            (Some(b3), Some(crc)) => format!("BLAKE3 {b3} • CRC32 {crc:08X}"),
            (Some(b3), None) => format!("BLAKE3 {b3} ✓"),
            (None, Some(crc)) => format!("CRC32 {crc:08X}"),
            (None, None) => {
                if item.encrypted {
                    "AEAD / Authenticated".to_string()
                } else {
                    "—".to_string()
                }
            }
        };

        let mut meta_rows =
            column![
                row![
                    text(t.ws_selected_meta)
                        .font(MONO_BOLD)
                        .size(9.2)
                        .color(st.text_muted),
                    space::horizontal(),
                    container(text(method_lbl).font(MONO_MEDIUM).size(9.2).color(
                        if item.encrypted {
                            st.warn_text
                        } else {
                            st.accent_text
                        }
                    ))
                    .padding(Padding::from([2, 6]))
                    .style(badge_pill_style(
                        if item.encrypted {
                            st.warn_bg
                        } else {
                            st.accent_soft
                        },
                        if item.encrypted {
                            with_alpha(st.warn, 0.45)
                        } else {
                            st.accent_border
                        },
                        if item.encrypted {
                            st.warn_text
                        } else {
                            st.accent_text
                        }
                    )),
                ]
                .align_y(Alignment::Center),
                text(&item.name)
                    .font(UI_SEMIBOLD)
                    .size(12.0)
                    .color(st.text_primary),
                row![
                    text(if item.is_dir {
                        format!("{} {}", item.child_count, t.files_unit)
                    } else {
                        format!(
                            "{} → {} ({})",
                            format_bytes(item.size),
                            format_bytes(item.compressed_size),
                            format_ratio(item.size, item.compressed_size)
                        )
                    })
                    .font(MONO_MEDIUM)
                    .size(10.0)
                    .color(st.text_secondary),
                ],
                row![
                    text(checksum_line)
                        .font(MONO_MEDIUM)
                        .size(9.8)
                        .color(st.ok_text),
                    space::horizontal(),
                    if let Some(ref hash_val) = copyable_hash {
                        Element::from(
                            button(text(t.ws_copy_hash).font(MONO_MEDIUM).size(9.5))
                                .padding(Padding::from([2, 8]))
                                .style(ghost_button(p, 999.0))
                                .on_press(Message::CopyHashToClipboard(hash_val.clone())),
                        )
                    } else {
                        Element::from(space::horizontal().width(0))
                    },
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            ]
            .spacing(4);

        if let Some(ts) = item.modified_ts {
            meta_rows = meta_rows.push(
                text(format!(
                    "{}: {}",
                    t.col_modified,
                    crate::theme::format_short_time(Some(ts))
                ))
                .font(MONO_MEDIUM)
                .size(9.2)
                .color(st.text_muted),
            );
        }

        scroll_col = scroll_col.push(
            container(meta_rows)
                .padding(10)
                .width(Length::Fill)
                .style(workstation_subcard_style(st, 12.0)),
        );
    }

    // 4. Zero-Disk RAM Preview Stage + Mojibake Card
    scroll_col = scroll_col
        .push(view_preview_body(app, true))
        .push(view_mojibake_card(app));

    // 5. Sticky Bottom Actions (Hyperion Violet->Gold CTA + Secondary Action)
    let has_sel = !busy && tab.selection.count() > 0;
    let can_rewrite = !busy && !tab.is_in_memory && format.supports_rewrite_utf8();

    let extract_cta = button(
        container(
            row![
                icons::extract_icon(13.5, Color::WHITE),
                text(if has_sel {
                    t.extract_selected
                } else {
                    t.smart_extract
                })
                .font(UI_SEMIBOLD)
                .size(11.8),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .align_x(Alignment::Center),
    )
    .padding(Padding::from([9, 12]))
    .width(Length::Fill)
    .style(workstation_cta_button(st, 999.0))
    .on_press_maybe(if busy {
        None
    } else if has_sel {
        Some(Message::PickExtractSelected)
    } else {
        Some(Message::PickSmartExtractAll)
    });

    let secondary_btn: Element<'a, Message> = if let Some(hash_val) = copyable_hash {
        button(text(t.ws_copy_hash).font(UI_SEMIBOLD).size(11.0))
            .padding(Padding::from([9, 12]))
            .style(ghost_button(p, 999.0))
            .on_press(Message::CopyHashToClipboard(hash_val))
            .into()
    } else if can_rewrite {
        button(text(t.rewrite_utf8_zip).font(UI_SEMIBOLD).size(11.0))
            .padding(Padding::from([9, 12]))
            .style(ghost_button(p, 999.0))
            .on_press(Message::RewriteUtf8Zip)
            .into()
    } else {
        button(text(t.verify_integrity).font(UI_SEMIBOLD).size(11.0))
            .padding(Padding::from([9, 12]))
            .style(ghost_button(p, 999.0))
            .on_press_maybe((!busy).then_some(Message::VerifyIntegrity))
            .into()
    };

    let footer = row![extract_cta, secondary_btn]
        .spacing(8)
        .align_y(Alignment::Center);

    column![
        header,
        h_divider(st),
        scrollable(scroll_col)
            .height(Length::Fill)
            .style(slim_scrollable(p)),
        h_divider(st),
        footer,
    ]
    .spacing(9)
    .height(Length::Fill)
    .into()
}

/// Welcome-state Right Telemetry & Crypto Readiness Inspector (Pro Workstation on first boot).
fn view_welcome_inspector<'a>(app: &'a MinPackApp) -> Element<'a, Message> {
    let p = app.palette();
    let st = app.studio_theme();
    let t = tr(app.lang);
    let is_vi = matches!(app.lang, Language::Vi);

    let avg_cpu = if app.core_loads.is_empty() {
        0.0
    } else {
        (app.core_loads.iter().sum::<f32>() / app.core_loads.len() as f32) * 100.0
    };

    let header = row![
        text(t.ws_workstation_specs)
            .font(MONO_BOLD)
            .size(10.0)
            .color(st.text_muted),
        space::horizontal(),
        container(
            text("AEAD v2")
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
    ]
    .align_y(Alignment::Center);

    let cpu_card = container(
        column![
            row![
                text(t.cpu_threads_title)
                    .font(MONO_BOLD)
                    .size(9.2)
                    .color(st.text_muted),
                space::horizontal(),
                text(format!("{}T • {avg_cpu:02.0}%", app.thread_count))
                    .font(MONO_MEDIUM)
                    .size(10.0)
                    .color(st.accent_text),
            ]
            .align_y(Alignment::Center),
            canvas(CpuThreadsCanvas {
                loads: app.core_loads.clone(),
                active: false,
                palette: p,
            })
            .width(Length::Fill)
            .height(Length::Fixed(42.0)),
            text(t.status_native_engine)
                .font(MONO_MEDIUM)
                .size(9.5)
                .color(st.text_muted),
        ]
        .spacing(6),
    )
    .padding(11)
    .width(Length::Fill)
    .style(workstation_subcard_style(st, 12.0));

    let spec_row = |k: &'static str, v: &'static str, accent: Color| {
        row![
            text(k).font(UI_MEDIUM).size(10.5).color(st.text_secondary),
            space::horizontal(),
            text(v).font(MONO_MEDIUM).size(10.2).color(accent),
        ]
        .align_y(Alignment::Center)
    };

    let vault_card = container(
        column![
            row![
                icons::shield_icon(15.0, st.warn),
                text(if is_vi {
                    "Két sắt Mật mã .mpk v2"
                } else {
                    ".mpk v2 Cryptographic Vault"
                })
                .font(DISPLAY_SEMIBOLD)
                .size(12.0)
                .color(st.text_primary),
            ]
            .spacing(7)
            .align_y(Alignment::Center),
            spec_row("KDF", "Argon2id (64–256 MiB)", st.accent_text),
            spec_row("Cipher", "AES-256-GCM AEAD", st.warn_text),
            spec_row("Chunking", "1 MiB Stream Auth", st.ok_text),
            spec_row("Integrity", "BLAKE3 + Ed25519 v2", st.ok_text),
            spec_row("Guard", "Zip-Slip & Zip-Bomb", st.ok_text),
        ]
        .spacing(6),
    )
    .padding(11)
    .width(Length::Fill)
    .style(workstation_subcard_style(st, 12.0));

    let codec_card = container(
        column![
            text(t.ws_codec_breakdown)
                .font(MONO_BOLD)
                .size(9.2)
                .color(st.text_muted),
            spec_row(
                "Zstandard",
                "Multi-Core ZIP+Zstd / .tar.zst",
                st.accent_text
            ),
            spec_row("LZMA2", "Solid .7z High Ratio", st.warn_text),
            spec_row("Mojibake", "CP1258 / TCVN3 / SJIS → UTF-8", st.ok_text),
            spec_row(
                "RAM Preview",
                "4K Img • Hayro PDF • Syntect",
                st.text_primary
            ),
        ]
        .spacing(6),
    )
    .padding(11)
    .width(Length::Fill)
    .style(workstation_subcard_style(st, 12.0));

    let footer = row![
        button(
            container(
                row![
                    icons::lock_icon(13.5, Color::WHITE),
                    text(t.lock_vault_now).font(UI_SEMIBOLD).size(11.5),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .align_x(Alignment::Center),
        )
        .padding(Padding::from([9, 12]))
        .width(Length::Fill)
        .style(workstation_cta_button(st, 999.0))
        .on_press(Message::OpenCreateModal(CreateFormat::MpkVault)),
        button(text(t.open_archive).font(UI_SEMIBOLD).size(11.0))
            .padding(Padding::from([9, 12]))
            .style(ghost_button(p, 999.0))
            .on_press(Message::PickOpenArchive(PaneSlot::Primary)),
    ]
    .spacing(8);

    column![
        header,
        h_divider(st),
        scrollable(column![cpu_card, vault_card, codec_card].spacing(10))
            .height(Length::Fill)
            .style(slim_scrollable(p)),
        h_divider(st),
        footer,
    ]
    .spacing(9)
    .height(Length::Fill)
    .into()
}

fn summarize_codecs(nodes: &[VfsItem], format: ArchiveFormat) -> Vec<(String, usize)> {
    let mut map: BTreeMap<String, usize> = BTreeMap::new();
    for n in nodes.iter().filter(|n| !n.is_dir) {
        let key = if n.method.trim().is_empty() {
            match format {
                ArchiveFormat::MpkVault => "AEAD+Zstd".to_string(),
                ArchiveFormat::SevenZ => "LZMA2".to_string(),
                ArchiveFormat::TarZst | ArchiveFormat::Zstd => "ZSTD".to_string(),
                ArchiveFormat::TarXz | ArchiveFormat::Xz => "XZ/LZMA".to_string(),
                ArchiveFormat::TarGz | ArchiveFormat::Gzip => "Deflate".to_string(),
                ArchiveFormat::Rar => "RAR".to_string(),
                _ => format.display_name().to_string(),
            }
        } else {
            n.method.trim().to_string()
        };
        *map.entry(key).or_insert(0) += 1;
    }
    let mut list: Vec<(String, usize)> = map.into_iter().collect();
    list.sort_by_key(|a| std::cmp::Reverse(a.1));
    list
}

fn codec_accent(name: &str, st: minstudio_ui::StudioTheme) -> Color {
    let low = name.to_ascii_lowercase();
    if low.contains("zstd") || low.contains("zst") {
        st.accent_text
    } else if low.contains("aead") || low.contains("aes") || low.contains("mpk") {
        st.warn_text
    } else if low.contains("lzma") || low.contains("7z") || low.contains("xz") {
        st.accent_lobe3
    } else {
        st.ok_text
    }
}
