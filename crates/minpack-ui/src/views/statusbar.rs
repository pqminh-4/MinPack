//! Real Statusbar: Live Progress Bar (0–100%), Current File, Real MB/s + ETA,
//! Active Cancel Button when busy, and Selection/Format Telemetry when idle.

use crate::i18n::tr;
use crate::message::Message;
use crate::state::MinPackApp;
use crate::theme::{bar_style, danger_button, format_bytes};
use iced::widget::{button, container, progress_bar, row, space, text};
use iced::{Alignment, Element, Font, Length};

pub fn view_statusbar<'a>(app: &'a MinPackApp) -> Element<'a, Message> {
    let p = app.palette();
    let t = tr(app.lang);

    let bar: Element<'a, Message> = if let Some(ref label) = app.busy_label {
        let prog = &app.live_progress;
        let pct = prog.percent.clamp(0.0, 100.0);
        let mbps = prog.speed_bps as f64 / (1024.0 * 1024.0);
        let eta_str = match prog.eta_seconds {
            Some(s) if s > 0 => format!(" • ETA {s}s"),
            _ => String::new(),
        };
        let cur_file = if prog.current_file.chars().count() > 32 {
            format!(
                "…{}",
                prog.current_file
                    .chars()
                    .rev()
                    .take(30)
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
                .size(11)
                .font(Font {
                    weight: iced::font::Weight::Bold,
                    ..Font::DEFAULT
                })
                .color(p.accent),
            container(progress_bar(0.0..=100.0, pct))
                .width(Length::Fixed(180.0))
                .height(Length::Fixed(8.0)),
            text(format!("{mbps:.1} MB/s{eta_str}"))
                .size(11)
                .font(Font::MONOSPACE)
                .color(p.success),
            text(cur_file)
                .size(11)
                .font(Font::MONOSPACE)
                .color(p.text_muted),
            space::horizontal(),
        ]
        .spacing(10)
        .align_y(Alignment::Center);

        if app.active_cancel.is_some() {
            r = r.push(
                button(text(t.cancel_btn).size(10.5))
                    .padding([3, 10])
                    .style(danger_button(p, 6.0))
                    .on_press(Message::CancelActiveJob),
            );
        }
        r.into()
    } else if let Some(tab) = app.active_tab() {
        let sel_count = tab.selection.count();
        let summary = &tab.archive.vfs.summary;
        let sel_txt = if sel_count > 0 {
            format!(" • {sel_count} {}", t.selected_unit)
        } else {
            String::new()
        };
        let enc_txt = tab
            .archive
            .driver
            .encryption_summary()
            .unwrap_or_else(|| tab.archive.driver.format().display_name().to_string());

        row![
            text(format!(
                "{} v{}",
                t.status_native_engine,
                env!("CARGO_PKG_VERSION")
            ))
            .size(10.5)
            .font(Font::MONOSPACE)
            .color(p.text_muted),
            text("•").size(10.5).color(p.text_muted),
            text(enc_txt)
                .size(10.5)
                .font(Font::MONOSPACE)
                .color(p.accent),
            text(format!(
                "• {} {} ({}){sel_txt}",
                summary.total_files,
                t.files_unit,
                format_bytes(summary.total_uncompressed)
            ))
            .size(10.5)
            .font(Font::MONOSPACE)
            .color(p.text_secondary),
            space::horizontal(),
            text(t.status_drag_hint).size(10.5).color(p.text_muted),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .into()
    } else {
        row![
            text(format!(
                "{} v{}",
                t.status_native_engine,
                env!("CARGO_PKG_VERSION")
            ))
            .size(10.5)
            .font(Font::MONOSPACE)
            .color(p.text_muted),
            space::horizontal(),
            text(t.status_drag_hint).size(10.5).color(p.text_muted),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .into()
    };

    container(bar)
        .padding([5, 14])
        .width(Length::Fill)
        .style(bar_style(p.statusbar_bg, p.border_subtle))
        .into()
}
