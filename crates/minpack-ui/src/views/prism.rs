//! Layout 02 — Space Treemap Prism (Squarified Space Treemap + Live I/O Throughput Waveform,
//! Sortable Virtualized File List, and optional Live WGSL Refraction Backdrop).
//!
//! Paired with the Right Telemetry & Crypto Inspector via `minstudio_ui::workstation_split_frame`.

use crate::canvas::telemetry::ThroughputWave;
use crate::canvas::treemap::SpaceTreemapCanvas;
use crate::i18n::tr;
use crate::message::{Message, PaneSlot};
use crate::shader::prism_bg::PrismBackdrop;
use crate::state::MinPackApp;
use crate::theme::{ThemePreset, ghost_button, workstation_pane_style};
use crate::views::file_list::view_sortable_file_list;
use iced::widget::{button, canvas, column, container, row, shader, space, stack, text};
use iced::{Alignment, Element, Length, Padding};
use minstudio_ui::fonts::{MONO_BOLD, MONO_MEDIUM, UI_MEDIUM};

pub fn view_prism<'a>(app: &'a MinPackApp) -> Element<'a, Message> {
    let p = app.palette();
    let st = app.studio_theme();
    let t = tr(app.lang);
    let Some(tab) = app.active_tab() else {
        return space::vertical().height(0).into();
    };

    let treemap_nodes = tab
        .archive
        .vfs
        .treemap_nodes(&tab.current_dir, app.hide_junk, 24);

    let mut tm_header = row![
        text(t.treemap_header)
            .size(9.8)
            .font(MONO_BOLD)
            .color(st.accent_text),
        space::horizontal(),
        text(t.treemap_hint)
            .font(UI_MEDIUM)
            .size(10.2)
            .color(st.text_muted),
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    if !tab.current_dir.is_empty() {
        tm_header = tm_header.push(
            button(text(t.treemap_up).font(UI_MEDIUM).size(10.2))
                .padding(Padding::from([3, 9]))
                .style(ghost_button(p, 999.0))
                .on_press(Message::NavigateParent(PaneSlot::Primary)),
        );
    }

    let treemap_card = container(
        column![
            tm_header,
            canvas(SpaceTreemapCanvas {
                nodes: treemap_nodes,
                active_path: tab.selection.primary.clone(),
                palette: p,
            })
            .width(Length::Fill)
            .height(Length::Fixed(185.0)),
        ]
        .spacing(8),
    )
    .padding(12)
    .width(Length::Fill)
    .style(workstation_pane_style(st, 16.0));

    // Real throughput waveform strip — shows real peak MB/s or Idle (NEVER fake numbers!)
    let cur_mbps = app.live_progress.speed_bps as f64 / (1024.0 * 1024.0);
    let peak_mbps = app.peak_speed_bps as f64 / (1024.0 * 1024.0);
    let speed_readout = if app.busy_label.is_some() {
        format!("{cur_mbps:.1} MB/s (peak {peak_mbps:.1})")
    } else if peak_mbps > 0.05 {
        format!("{} • peak {peak_mbps:.1} MB/s", t.idle_label)
    } else {
        t.idle_label.to_string()
    };

    let wave_strip = container(
        row![
            text("I/O WAVE")
                .size(9.2)
                .font(MONO_BOLD)
                .color(st.text_muted),
            container(
                canvas(ThroughputWave {
                    samples: app.wave_samples.clone(),
                    active: app.busy_label.is_some(),
                    palette: p,
                })
                .width(Length::Fill)
                .height(Length::Fixed(28.0)),
            )
            .width(Length::Fill),
            text(speed_readout)
                .size(10.0)
                .font(MONO_MEDIUM)
                .color(if app.busy_label.is_some() {
                    st.ok_text
                } else {
                    st.text_secondary
                }),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([6, 12]))
    .width(Length::Fill)
    .style(workstation_pane_style(st, 12.0));

    let list_card = container(view_sortable_file_list(app, true))
        .padding(10)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(workstation_pane_style(st, 16.0));

    let foreground = column![treemap_card, wave_strip, list_card]
        .spacing(10)
        .width(Length::Fill)
        .height(Length::Fill);

    // Live WGSL Refraction Shader behind Obsidian Prism when not translucent DWM
    if app.theme == ThemePreset::ObsidianPrism && !st.is_translucent && !st.is_lite {
        let bg = shader(PrismBackdrop::new(app.shader_time, app.theme))
            .width(Length::Fill)
            .height(Length::Fill);
        stack![bg, foreground]
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    } else {
        foreground.into()
    }
}
