//! MinDesign v3.2 Option 3 — 32-Block AEAD Stream Verification & Live Telemetry Strip.
//!
//! Renders cleanly below the multi-pane workspace:
//! - Busy state: Live progress bar (0–100%), active file, real MB/s + ETA, and Cancel button.
//! - Open `.mpk` v2 Vault: Real 32-block `AeadChunkStrip` verification bar + chunk readout.
//! - Open Archive (ZIP/7z/RAR/TAR/ISO): Real 32-block proportional compression/category ribbon
//!   (`minstudio_ui::widgets::segment_ribbon`) + tabular compression & real throughput readout.
//! - Welcome idle: Native engine + Zip-Slip Guard + shortcuts strip.

use crate::canvas::telemetry::{AeadChunkStrip, AeadVerifyVisual};
use crate::i18n::tr;
use crate::message::Message;
use crate::state::MinPackApp;
use crate::theme::{danger_button, format_bytes, workstation_pane_style};
use iced::widget::{button, canvas, column, container, progress_bar, row, space, text};
use iced::{Alignment, Element, Length, Padding};
use minpack_core::ArchiveFormat;
use minstudio_ui::fonts::{MONO_BOLD, MONO_MEDIUM, UI_MEDIUM};
use minstudio_ui::theme::glass_progress_style;
use minstudio_ui::widgets::segment_ribbon;

pub fn view_statusbar<'a>(app: &'a MinPackApp) -> Element<'a, Message> {
    let p = app.palette();
    let st = app.studio_theme();
    let t = tr(app.lang);

    let inner: Element<'a, Message> = if let Some(ref label) = app.busy_label {
        let prog = &app.live_progress;
        let pct = prog.percent.clamp(0.0, 100.0);
        let mbps = prog.speed_bps as f64 / (1024.0 * 1024.0);
        let eta_str = match prog.eta_seconds {
            Some(s) if s > 0 => format!(" • ETA {s}s"),
            _ => String::new(),
        };
        let cur_file = if prog.current_file.chars().count() > 36 {
            format!(
                "…{}",
                prog.current_file
                    .chars()
                    .rev()
                    .take(34)
                    .collect::<String>()
                    .chars()
                    .rev()
                    .collect::<String>()
            )
        } else {
            prog.current_file.clone()
        };

        let mut r = row![
            text(format!("{label}: {pct:.0}%"))
                .size(10.5)
                .font(MONO_BOLD)
                .color(st.accent_text),
            container(progress_bar(0.0..=100.0, pct).style(glass_progress_style(st)))
                .width(Length::Fixed(200.0))
                .height(Length::Fixed(8.0)),
            text(format!("{mbps:.1} MB/s{eta_str}"))
                .size(10.5)
                .font(MONO_MEDIUM)
                .color(st.warn_text),
            text(cur_file)
                .size(10.2)
                .font(MONO_MEDIUM)
                .color(st.text_muted),
            space::horizontal(),
        ]
        .spacing(10)
        .align_y(Alignment::Center);

        if app.active_cancel.is_some() {
            r = r.push(
                button(text(t.cancel_btn).font(MONO_MEDIUM).size(10.0))
                    .padding(Padding::from([3, 10]))
                    .style(danger_button(p, 999.0))
                    .on_press(Message::CancelActiveJob),
            );
        }
        r.into()
    } else if let Some(tab) = app.active_tab() {
        let summary = &tab.archive.vfs.summary;
        let format = tab.archive.driver.format();
        let peak_mbps = app.peak_speed_bps as f64 / (1024.0 * 1024.0);
        let speed_tag = if peak_mbps > 0.1 {
            format!(
                "{peak_mbps:.1} MB/s • {}T {}",
                app.thread_count,
                format.display_name()
            )
        } else {
            format!(
                "−{:.1}% {} • {} {} ({}) • {}T",
                summary.ratio_percent.max(0.0),
                t.saved_label.to_lowercase(),
                summary.total_files,
                t.files_unit,
                format_bytes(summary.total_uncompressed),
                app.thread_count
            )
        };

        if format == ArchiveFormat::MpkVault {
            let total_chunks = tab.archive.driver.total_aead_chunks();
            let (verified_chunks, state, status_txt) = match &tab.verified_report {
                None => (
                    0u64,
                    AeadVerifyVisual::Unverified,
                    format!("0/{total_chunks} • {}", t.aead_unverified),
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
                ),
                Some(rep) => (
                    rep.chunks_verified,
                    AeadVerifyVisual::Failed,
                    format!(
                        "{}/{} • {}",
                        rep.chunks_verified,
                        rep.chunks_total.max(total_chunks),
                        t.aead_failed
                    ),
                ),
            };

            column![
                row![
                    text(t.ws_stream_telemetry)
                        .font(MONO_BOLD)
                        .size(9.5)
                        .color(st.text_muted),
                    space::horizontal(),
                    text(format!("{status_txt} • {speed_tag}"))
                        .font(MONO_MEDIUM)
                        .size(10.0)
                        .color(st.warn_text),
                ]
                .align_y(Alignment::Center),
                canvas(AeadChunkStrip {
                    verified_chunks,
                    total_chunks,
                    state,
                    palette: p,
                })
                .width(Length::Fill)
                .height(Length::Fixed(10.0)),
            ]
            .spacing(5)
            .into()
        } else {
            // Build a genuine 32-block proportional archive ribbon from cached category shares
            let stats = tab.analytics.categories(app.hide_junk);
            let verified_ok = tab.verified_report.as_ref().map(|r| r.ok).unwrap_or(false);
            let mut segments = Vec::with_capacity(32);
            let active_ratio = if verified_ok {
                1.0_f32
            } else {
                (1.0 - (summary.ratio_percent.clamp(0.0, 92.0) / 100.0)).clamp(0.35, 1.0)
            };
            if stats.is_empty() {
                segments.resize(32, (0.5 * active_ratio).clamp(0.35, 1.0));
            } else {
                let total_share: f32 = stats
                    .iter()
                    .map(|c| c.share_percent.max(0.1))
                    .sum::<f32>()
                    .max(0.1);
                for (cat_idx, stat) in stats.iter().enumerate() {
                    if segments.len() >= 32 {
                        break;
                    }
                    let remaining = 32 - segments.len();
                    let slots = if cat_idx + 1 == stats.len() {
                        remaining
                    } else {
                        ((stat.share_percent / total_share) * 32.0)
                            .round()
                            .clamp(1.0, remaining as f32) as usize
                    };
                    let band_val = (0.45
                        + (stat.share_percent / 100.0) * 0.45 * active_ratio
                        + ((cat_idx % 3) as f32) * 0.05)
                        .clamp(0.35, 1.0);
                    for _ in 0..slots {
                        segments.push(band_val);
                    }
                }
                while segments.len() < 32 {
                    segments.push(0.45);
                }
            }

            let sel_count = tab.selection.count();
            let sel_note = if sel_count > 0 {
                format!(" • {sel_count} {}", t.selected_unit)
            } else {
                String::new()
            };

            column![
                row![
                    text(t.ws_archive_telemetry)
                        .font(MONO_BOLD)
                        .size(9.5)
                        .color(st.text_muted),
                    space::horizontal(),
                    text(format!("{speed_tag}{sel_note}"))
                        .font(MONO_MEDIUM)
                        .size(10.0)
                        .color(st.warn_text),
                ]
                .align_y(Alignment::Center),
                segment_ribbon(st, segments, 10.0),
            ]
            .spacing(5)
            .into()
        }
    } else {
        row![
            text(format!(
                "{} v{}",
                t.status_native_engine,
                env!("CARGO_PKG_VERSION")
            ))
            .size(10.0)
            .font(MONO_MEDIUM)
            .color(st.text_muted),
            text("•").size(10.0).color(st.text_muted),
            text(format!("{} • {}T", t.ws_ready_label, app.thread_count))
                .size(10.0)
                .font(MONO_MEDIUM)
                .color(st.accent_text),
            space::horizontal(),
            text(t.status_drag_hint)
                .font(UI_MEDIUM)
                .size(10.2)
                .color(st.text_muted),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .into()
    };

    container(
        container(inner)
            .padding(Padding::from([8, 12]))
            .width(Length::Fill)
            .style(workstation_pane_style(st, 14.0)),
    )
    .padding(Padding {
        top: 6.0,
        right: 14.0,
        bottom: 4.0,
        left: 14.0,
    })
    .width(Length::Fill)
    .into()
}
