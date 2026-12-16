//! Layout 02 — Obsidian Prism (Live WGSL Refraction Backdrop + Squarified Space Treemap
//! + Sortable Virtualized File List + Real Throughput Waveform + RAM Preview).

use crate::canvas::telemetry::ThroughputWave;
use crate::canvas::treemap::SpaceTreemapCanvas;
use crate::i18n::tr;
use crate::message::{Message, PaneSlot};
use crate::shader::prism_bg::PrismBackdrop;
use crate::state::MinPackApp;
use crate::theme::{ThemePreset, elevated_card_style, ghost_button, slim_scrollable};
use crate::views::file_list::view_sortable_file_list;
use crate::views::preview_pane::{view_inspector_actions, view_preview_body};
use iced::widget::{
    button, canvas, column, container, row, scrollable, shader, space, stack, text,
};
use iced::{Alignment, Element, Font, Length};

pub fn view_prism<'a>(app: &'a MinPackApp) -> Element<'a, Message> {
    let p = app.palette();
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
            .size(10)
            .font(Font {
                weight: iced::font::Weight::Bold,
                ..Font::DEFAULT
            })
            .color(p.accent),
        space::horizontal(),
        text(t.treemap_hint).size(10.5).color(p.text_muted),
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    if !tab.current_dir.is_empty() {
        tm_header = tm_header.push(
            button(text(t.treemap_up).size(10.5))
                .padding([3, 8])
                .style(ghost_button(p, 6.0))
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
    .style(elevated_card_style(p, 13.0));

    let list_card = container(view_sortable_file_list(app, true))
        .padding(10)
        .width(Length::FillPortion(6))
        .height(Length::Fill)
        .style(elevated_card_style(p, 13.0));

    // Real throughput waveform card — shows real peak MB/s or Idle (NEVER hardcoded 2,909 MB/s!)
    let cur_mbps = app.live_progress.speed_bps as f64 / (1024.0 * 1024.0);
    let peak_mbps = app.peak_speed_bps as f64 / (1024.0 * 1024.0);
    let speed_readout = if app.busy_label.is_some() {
        format!("{cur_mbps:.1} MB/s (peak {peak_mbps:.1})")
    } else if peak_mbps > 0.05 {
        format!("{} • peak {peak_mbps:.1} MB/s", t.idle_label)
    } else {
        t.idle_label.to_string()
    };

    let wave_card = container(
        column![
            row![
                text("THROUGHPUT • LIVE I/O")
                    .size(9.5)
                    .font(Font {
                        weight: iced::font::Weight::Bold,
                        ..Font::DEFAULT
                    })
                    .color(p.text_muted),
                space::horizontal(),
                text(speed_readout).size(10.5).font(Font::MONOSPACE).color(
                    if app.busy_label.is_some() {
                        p.success
                    } else {
                        p.text_secondary
                    }
                ),
            ],
            canvas(ThroughputWave {
                samples: app.wave_samples.clone(),
                active: app.busy_label.is_some(),
                palette: p,
            })
            .width(Length::Fill)
            .height(Length::Fixed(62.0)),
        ]
        .spacing(6),
    )
    .padding(10)
    .width(Length::Fill)
    .style(elevated_card_style(p, 12.0));

    let right_col = column![
        wave_card,
        container(
            column![
                scrollable(view_preview_body(app, true))
                    .height(Length::Fill)
                    .style(slim_scrollable(p)),
                view_inspector_actions(app),
            ]
            .spacing(8),
        )
        .padding(10)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(elevated_card_style(p, 13.0)),
    ]
    .spacing(10)
    .width(Length::FillPortion(4))
    .height(Length::Fill);

    let foreground = container(
        column![
            treemap_card,
            row![list_card, right_col].spacing(10).height(Length::Fill),
        ]
        .spacing(10)
        .height(Length::Fill),
    )
    .padding(12)
    .width(Length::Fill)
    .height(Length::Fill);

    // Live WGSL Refraction Shader behind Obsidian Prism cards!
    if app.theme == ThemePreset::ObsidianPrism {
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
