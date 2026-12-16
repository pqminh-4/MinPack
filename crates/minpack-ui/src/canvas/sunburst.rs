//! Hardware-Accelerated Interactive 2-Ring Radial Sunburst Compression Chart.
//! - Exact 360° normalized arc allocation (never overflows 2π!)
//! - Hover highlight + live center category readout
//! - Click any slice to toggle `FileCategory` filter immediately

use crate::canvas::category_color;
use crate::message::Message;
use crate::theme::{Palette, format_bytes, with_alpha};
use iced::mouse;
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, LineCap, Path, Stroke, Text};
use iced::{Alignment, Font, Point, Radians, Rectangle, Renderer, Theme};
use minpack_core::{CategoryStat, FileCategory};
use std::f32::consts::{FRAC_PI_2, TAU};

pub struct SunburstChart {
    pub stats: Vec<CategoryStat>,
    pub savings_percent: f32,
    pub saved_label: &'static str,
    pub active_filter: Option<FileCategory>,
    pub palette: Palette,
}

#[derive(Default)]
pub struct SunburstState {
    hovered_idx: Option<usize>,
}

struct SliceArc {
    idx: usize,
    start: f32,
    end: f32,
}

fn compute_arcs(stats: &[CategoryStat]) -> Vec<SliceArc> {
    let raw_weights: Vec<f32> = stats
        .iter()
        .map(|s| (s.uncompressed_bytes.max(1) as f32).max(s.share_percent))
        .collect();
    let total: f32 = raw_weights.iter().sum();
    if total <= 0.0 {
        return Vec::new();
    }

    // Give tiny slices a minimum visible share, then re-normalize so the sum ALWAYS == exact TAU!
    let min_share = 0.03_f32.min(1.0 / (stats.len().max(1) as f32));
    let adjusted: Vec<f32> = raw_weights
        .iter()
        .map(|w| (w / total).max(min_share))
        .collect();
    let adj_sum: f32 = adjusted.iter().sum();

    let mut angle = -FRAC_PI_2;
    let mut out = Vec::with_capacity(stats.len());
    for (idx, frac_raw) in adjusted.into_iter().enumerate() {
        let frac = frac_raw / adj_sum;
        let span = frac * TAU;
        out.push(SliceArc {
            idx,
            start: angle,
            end: angle + span,
        });
        angle += span;
    }
    out
}

fn hit_test_slice(arcs: &[SliceArc], bounds: Rectangle, pt: Point) -> Option<usize> {
    let cx = bounds.width * 0.5;
    let cy = bounds.height * 0.5;
    let radius = (bounds.width.min(bounds.height) * 0.5 - 10.0).max(20.0);
    let dx = pt.x - cx;
    let dy = pt.y - cy;
    let dist = (dx * dx + dy * dy).sqrt();
    if dist < (radius - 20.0).max(8.0) || dist > radius + 12.0 {
        return None;
    }
    let mut ang = dy.atan2(dx);
    if ang < -FRAC_PI_2 {
        ang += TAU;
    }
    arcs.iter()
        .find(|a| ang >= a.start && ang <= a.end)
        .map(|a| a.idx)
}

impl canvas::Program<Message> for SunburstChart {
    type State = SunburstState;

    fn update(
        &self,
        state: &mut Self::State,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<Action<Message>> {
        let arcs = compute_arcs(&self.stats);
        let hit = cursor
            .position_in(bounds)
            .and_then(|pt| hit_test_slice(&arcs, bounds, pt));

        match event {
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                if state.hovered_idx != hit {
                    state.hovered_idx = hit;
                    return Some(Action::request_redraw());
                }
                None
            }
            Event::Mouse(mouse::Event::CursorLeft) => {
                if state.hovered_idx.is_some() {
                    state.hovered_idx = None;
                    return Some(Action::request_redraw());
                }
                None
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(idx) = hit
                    && let Some(stat) = self.stats.get(idx)
                {
                    let next = if self.active_filter == Some(stat.category) {
                        None
                    } else {
                        Some(stat.category)
                    };
                    return Some(Action::publish(Message::SetCategoryFilter(next)));
                }
                None
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let cx = bounds.width * 0.5;
        let cy = bounds.height * 0.5;
        let center = Point::new(cx, cy);
        let radius = (bounds.width.min(bounds.height) * 0.5 - 10.0).max(20.0);

        let track = Path::circle(center, radius);
        frame.stroke(
            &track,
            Stroke {
                width: 11.0,
                style: canvas::Style::Solid(with_alpha(
                    self.palette.text_muted,
                    if self.palette.is_dark { 0.14 } else { 0.18 },
                )),
                ..Default::default()
            },
        );

        let arcs = compute_arcs(&self.stats);
        let gap = if arcs.len() > 1 { 0.055 } else { 0.0 };

        for arc in &arcs {
            let s = &self.stats[arc.idx];
            let sweep = (arc.end - arc.start - gap).max(0.03);
            let col = category_color(s.category, self.palette);
            let hovered = state.hovered_idx == Some(arc.idx);
            let filtered = self.active_filter == Some(s.category);
            let dimmed = self.active_filter.is_some() && !filtered && !hovered;

            let arc_path = Path::new(|b| {
                b.arc(canvas::path::Arc {
                    center,
                    radius: if hovered || filtered {
                        radius + 1.5
                    } else {
                        radius
                    },
                    start_angle: Radians(arc.start),
                    end_angle: Radians(arc.start + sweep),
                });
            });
            frame.stroke(
                &arc_path,
                Stroke {
                    width: if hovered || filtered { 18.0 } else { 15.0 },
                    style: canvas::Style::Solid(with_alpha(col, if dimmed { 0.06 } else { 0.20 })),
                    line_cap: LineCap::Round,
                    ..Default::default()
                },
            );
            frame.stroke(
                &arc_path,
                Stroke {
                    width: if hovered || filtered { 12.0 } else { 10.0 },
                    style: canvas::Style::Solid(if dimmed { with_alpha(col, 0.35) } else { col }),
                    line_cap: LineCap::Round,
                    ..Default::default()
                },
            );

            // Inner compression ratio arc
            let pack_ratio = if s.uncompressed_bytes > 0 {
                (s.compressed_bytes as f32 / s.uncompressed_bytes as f32).clamp(0.12, 1.0)
            } else {
                0.5
            };
            let inner_path = Path::new(|b| {
                b.arc(canvas::path::Arc {
                    center,
                    radius: (radius - 13.0).max(12.0),
                    start_angle: Radians(arc.start),
                    end_angle: Radians(arc.start + sweep * pack_ratio),
                });
            });
            frame.stroke(
                &inner_path,
                Stroke {
                    width: 3.6,
                    style: canvas::Style::Solid(with_alpha(col, if dimmed { 0.20 } else { 0.58 })),
                    line_cap: LineCap::Round,
                    ..Default::default()
                },
            );
        }

        // Center readout: hovered slice details OR overall archive savings
        if let Some(h_idx) = state.hovered_idx
            && let Some(s) = self.stats.get(h_idx)
        {
            frame.fill_text(Text {
                content: format!("{:.0}%", s.share_percent),
                position: Point::new(cx, cy - 5.0),
                color: category_color(s.category, self.palette),
                size: 16.5.into(),
                font: Font {
                    weight: iced::font::Weight::Bold,
                    ..Font::DEFAULT
                },
                align_x: iced::alignment::Horizontal::Center.into(),
                align_y: Alignment::Center.into(),
                ..Default::default()
            });
            frame.fill_text(Text {
                content: format_bytes(s.uncompressed_bytes),
                position: Point::new(cx, cy + 12.0),
                color: self.palette.text_secondary,
                size: 9.0.into(),
                font: Font::MONOSPACE,
                align_x: iced::alignment::Horizontal::Center.into(),
                align_y: Alignment::Center.into(),
                ..Default::default()
            });
            return vec![frame.into_geometry()];
        }

        frame.fill_text(Text {
            content: format!("{:.1}%", self.savings_percent.max(0.0)),
            position: Point::new(cx, cy - 3.0),
            color: self.palette.text_primary,
            size: 18.0.into(),
            font: Font {
                weight: iced::font::Weight::Bold,
                ..Font::DEFAULT
            },
            align_x: iced::alignment::Horizontal::Center.into(),
            align_y: Alignment::Center.into(),
            ..Default::default()
        });
        frame.fill_text(Text {
            content: self.saved_label.to_string(),
            position: Point::new(cx, cy + 13.0),
            color: self.palette.accent,
            size: 8.5.into(),
            font: Font {
                weight: iced::font::Weight::Bold,
                ..Font::DEFAULT
            },
            align_x: iced::alignment::Horizontal::Center.into(),
            align_y: Alignment::Center.into(),
            ..Default::default()
        });

        vec![frame.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        state: &Self::State,
        _bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if state.hovered_idx.is_some() {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }
}
