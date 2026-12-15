//! Bespoke Hardware-Accelerated `iced::widget::canvas` Telemetry Widgets:
//! - `CpuThreadsCanvas`   (Demo 01: 16-Core Rust CPU Thread Activity Bars)
//! - `ThroughputWave`     (Demo 02: Glowing Multi-Core MB/s Area Waveform)
//! - `CompositionBar`     (Demo 03: Top Segmented Proportional Archive Strip)
//! - `AeadChunkStrip`     (Demo 04: 32 Verified 1 MiB AEAD Chunk Blocks)

use crate::canvas::category_color;
use crate::theme::{Palette, with_alpha};
use iced::mouse;
use iced::widget::canvas::{self, Frame, Geometry, LineCap, Path, Stroke};
use iced::{Point, Rectangle, Renderer, Size, Theme};
use minpack_core::CategoryStat;

/// Demo 01: 16-Core Rust CPU Activity Bars
pub struct CpuThreadsCanvas {
    pub loads: Vec<f32>,
    pub active: bool,
    pub palette: Palette,
}

impl<M> canvas::Program<M> for CpuThreadsCanvas {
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
        let n = self.loads.len().clamp(4, 32);
        let gap = 4.0;
        let bar_w = ((bounds.width - gap * (n as f32 - 1.0)) / n as f32).max(3.0);
        let max_h = (bounds.height - 6.0).max(8.0);

        for i in 0..n {
            let x = i as f32 * (bar_w + gap);
            let load = self.loads.get(i).copied().unwrap_or(0.25).clamp(0.08, 1.0);
            let h = max_h * load;

            // Track
            frame.fill_rectangle(
                Point::new(x, 3.0),
                Size::new(bar_w, max_h),
                with_alpha(self.palette.text_muted, 0.14),
            );

            // Active fill
            let bar_col = if self.active {
                self.palette.accent
            } else {
                with_alpha(self.palette.accent, 0.68)
            };
            frame.fill_rectangle(
                Point::new(x, 3.0 + (max_h - h)),
                Size::new(bar_w, h),
                bar_col,
            );
            // Bright top specular cap
            frame.fill_rectangle(
                Point::new(x, 3.0 + (max_h - h)),
                Size::new(bar_w, 2.2),
                self.palette.success,
            );
        }

        vec![frame.into_geometry()]
    }
}

/// Demo 02: Glowing Multi-Core Extraction MB/s Area Waveform
pub struct ThroughputWave {
    pub samples: Vec<f32>, // normalized 0.0..1.0
    pub palette: Palette,
}

impl<M> canvas::Program<M> for ThroughputWave {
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
        let w = bounds.width.max(20.0);
        let h = bounds.height.max(16.0);

        // Subtle horizontal gridlines
        for frac in [0.25, 0.55, 0.85] {
            let y = h * frac;
            let line = Path::line(Point::new(0.0, y), Point::new(w, y));
            frame.stroke(
                &line,
                Stroke {
                    width: 1.0,
                    style: canvas::Style::Solid(with_alpha(self.palette.text_muted, 0.16)),
                    ..Default::default()
                },
            );
        }

        if self.samples.len() < 2 {
            return vec![frame.into_geometry()];
        }

        let step = w / (self.samples.len() - 1) as f32;
        let pts: Vec<Point> = self
            .samples
            .iter()
            .enumerate()
            .map(|(i, &v)| {
                let x = i as f32 * step;
                let y = h - 5.0 - v.clamp(0.05, 0.96) * (h - 10.0);
                Point::new(x, y)
            })
            .collect();

        // Translucent area under curve
        let area = Path::new(|b| {
            b.move_to(Point::new(0.0, h));
            for p in &pts {
                b.line_to(*p);
            }
            b.line_to(Point::new(w, h));
            b.close();
        });
        frame.fill(&area, with_alpha(self.palette.accent_alt, 0.18));

        // Glowing stroke line
        let line_path = Path::new(|b| {
            b.move_to(pts[0]);
            for p in &pts[1..] {
                b.line_to(*p);
            }
        });
        frame.stroke(
            &line_path,
            Stroke {
                width: 6.0,
                style: canvas::Style::Solid(with_alpha(self.palette.accent_alt, 0.22)),
                line_cap: LineCap::Round,
                ..Default::default()
            },
        );
        frame.stroke(
            &line_path,
            Stroke {
                width: 2.2,
                style: canvas::Style::Solid(self.palette.accent_alt),
                line_cap: LineCap::Round,
                ..Default::default()
            },
        );

        // Live pulse tip dot
        if let Some(&last) = pts.last() {
            frame.fill(&Path::circle(last, 7.0), with_alpha(self.palette.success, 0.28));
            frame.fill(&Path::circle(last, 3.6), self.palette.success);
        }

        vec![frame.into_geometry()]
    }
}

/// Demo 03: Top Full-Width Segmented Proportional Archive Composition Strip
pub struct CompositionBar {
    pub stats: Vec<CategoryStat>,
    pub palette: Palette,
}

impl<M> canvas::Program<M> for CompositionBar {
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
        let w = bounds.width.max(10.0);
        let h = bounds.height.max(6.0);

        frame.fill_rectangle(
            Point::ORIGIN,
            Size::new(w, h),
            with_alpha(self.palette.text_muted, 0.18),
        );

        let total: f32 = self.stats.iter().map(|s| s.share_percent).sum();
        if total > 0.01 {
            let mut x = 0.0;
            let gap = 2.5;
            for (i, s) in self.stats.iter().enumerate() {
                let frac = (s.share_percent / total).clamp(0.02, 1.0);
                let seg_w = if i + 1 == self.stats.len() {
                    (w - x).max(2.0)
                } else {
                    (w * frac - gap).max(3.0)
                };
                frame.fill_rectangle(
                    Point::new(x, 0.0),
                    Size::new(seg_w, h),
                    category_color(s.category, self.palette),
                );
                x += seg_w + gap;
            }
        }

        vec![frame.into_geometry()]
    }
}

/// Demo 04: 32-Block 1 MiB AEAD Chunk Integrity Strip
pub struct AeadChunkStrip {
    pub verified_chunks: usize,
    pub total_chunks: usize,
    pub palette: Palette,
}

impl<M> canvas::Program<M> for AeadChunkStrip {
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
        let n = self.total_chunks.clamp(8, 32);
        let gap = 3.5;
        let bw = ((bounds.width - gap * (n as f32 - 1.0)) / n as f32).max(4.0);
        let h = (bounds.height - 2.0).max(6.0);

        for i in 0..n {
            let x = i as f32 * (bw + gap);
            let col = if i < self.verified_chunks {
                if i < (n * 3) / 4 {
                    with_alpha(self.palette.warning, 0.85)
                } else {
                    with_alpha(self.palette.success, 0.90)
                }
            } else {
                with_alpha(self.palette.text_muted, 0.22)
            };
            frame.fill_rectangle(Point::new(x, 1.0), Size::new(bw, h), col);
        }

        vec![frame.into_geometry()]
    }
}
