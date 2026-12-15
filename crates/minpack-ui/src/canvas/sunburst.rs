//! Demo 01 (`COSMIC Aurora`) Hardware-Accelerated 2-Ring Radial Sunburst Compression Chart.

use crate::canvas::category_color;
use crate::theme::{Palette, with_alpha};
use iced::mouse;
use iced::widget::canvas::{self, Frame, Geometry, LineCap, Path, Stroke, Text};
use iced::{Alignment, Font, Point, Radians, Rectangle, Renderer, Theme};
use minpack_core::CategoryStat;
use std::f32::consts::{FRAC_PI_2, TAU};

pub struct SunburstChart {
    pub stats: Vec<CategoryStat>,
    pub savings_percent: f32,
    pub saved_label: &'static str,
    pub palette: Palette,
}

impl<M> canvas::Program<M> for SunburstChart {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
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

        // Outer ambient track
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

        let total: f32 = self.stats.iter().map(|s| s.share_percent).sum();
        if total > 0.01 {
            let mut angle = -FRAC_PI_2;
            for s in &self.stats {
                let frac = (s.share_percent / total).clamp(0.02, 1.0);
                let sweep = (frac * TAU - 0.07).max(0.05);
                let col = category_color(s.category, self.palette);

                // Soft glow under-stroke
                let arc_path = Path::new(|b| {
                    b.arc(canvas::path::Arc {
                        center,
                        radius,
                        start_angle: Radians(angle),
                        end_angle: Radians(angle + sweep),
                    });
                });
                frame.stroke(
                    &arc_path,
                    Stroke {
                        width: 16.0,
                        style: canvas::Style::Solid(with_alpha(col, 0.18)),
                        line_cap: LineCap::Round,
                        ..Default::default()
                    },
                );
                frame.stroke(
                    &arc_path,
                    Stroke {
                        width: 10.5,
                        style: canvas::Style::Solid(col),
                        line_cap: LineCap::Round,
                        ..Default::default()
                    },
                );

                // Inner secondary compression ring (packed / raw ratio)
                let pack_ratio = if s.uncompressed_bytes > 0 {
                    (s.compressed_bytes as f32 / s.uncompressed_bytes as f32).clamp(0.15, 1.0)
                } else {
                    0.5
                };
                let inner_path = Path::new(|b| {
                    b.arc(canvas::path::Arc {
                        center,
                        radius: (radius - 13.0).max(12.0),
                        start_angle: Radians(angle),
                        end_angle: Radians(angle + sweep * pack_ratio),
                    });
                });
                frame.stroke(
                    &inner_path,
                    Stroke {
                        width: 3.8,
                        style: canvas::Style::Solid(with_alpha(col, 0.55)),
                        line_cap: LineCap::Round,
                        ..Default::default()
                    },
                );

                angle += frac * TAU;
            }
        }

        // Center crisp percentage & label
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
}
