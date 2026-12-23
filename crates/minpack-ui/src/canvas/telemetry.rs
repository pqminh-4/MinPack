//! Real-Data Hardware-Accelerated `iced::widget::canvas` Telemetry Widgets:
//! - `CpuThreadsCanvas` : Real per-core Win32 CPU utilization bars (idle shows near-zero!)
//! - `ThroughputWave`   : Real `SharedProgress` MB/s throughput waveform (zero fake ramp!)
//! - `CompositionBar`   : Interactive proportional archive strip (click to filter!)
//! - `AeadChunkStrip`   : Genuine `.mpk` v2 AEAD chunk verification strip (Unverified / Verified / Failed)

use crate::canvas::category_color;
use crate::message::Message;
use crate::theme::{Palette, with_alpha};
use iced::mouse;
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, LineCap, Path, Stroke};
use iced::{Point, Rectangle, Renderer, Size, Theme};
use minpack_core::{CategoryStat, FileCategory};

/// Real Win32 Per-Core CPU Utilization Bars (0.0..=1.0 per logical processor)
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
        let n = self.loads.len().clamp(1, 32);
        let gap = 4.0;
        let bar_w = ((bounds.width - gap * (n as f32 - 1.0)) / n as f32).max(3.0);
        let max_h = (bounds.height - 6.0).max(8.0);

        for i in 0..n {
            let x = i as f32 * (bar_w + gap);
            let load = self.loads.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0);
            let h = (max_h * load).max(if load > 0.01 { 3.0 } else { 1.5 });

            // Background slot track
            frame.fill_rectangle(
                Point::new(x, 3.0),
                Size::new(bar_w, max_h),
                with_alpha(self.palette.text_muted, 0.14),
            );

            // Real utilization fill (high load shifts warmly toward warning/accent)
            let bar_col = if load > 0.80 {
                self.palette.warning
            } else if self.active || load > 0.25 {
                self.palette.accent
            } else {
                with_alpha(self.palette.accent, 0.55)
            };
            frame.fill_rectangle(
                Point::new(x, 3.0 + (max_h - h)),
                Size::new(bar_w, h),
                bar_col,
            );
            if load > 0.04 {
                frame.fill_rectangle(
                    Point::new(x, 3.0 + (max_h - h)),
                    Size::new(bar_w, 2.0),
                    self.palette.success,
                );
            }
        }

        vec![frame.into_geometry()]
    }
}

/// Real Multi-Core Throughput Waveform (normalized from real observed MB/s; flat 0 when idle)
pub struct ThroughputWave {
    pub samples: Vec<f32>, // normalized 0.0..1.0
    pub active: bool,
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
                let y = h - 4.0 - v.clamp(0.0, 0.96) * (h - 9.0);
                Point::new(x, y)
            })
            .collect();

        let area = Path::new(|b| {
            b.move_to(Point::new(0.0, h));
            for p in &pts {
                b.line_to(*p);
            }
            b.line_to(Point::new(w, h));
            b.close();
        });
        frame.fill(
            &area,
            with_alpha(
                self.palette.accent_alt,
                if self.active { 0.22 } else { 0.10 },
            ),
        );

        let line_path = Path::new(|b| {
            b.move_to(pts[0]);
            for p in &pts[1..] {
                b.line_to(*p);
            }
        });
        frame.stroke(
            &line_path,
            Stroke {
                width: 5.5,
                style: canvas::Style::Solid(with_alpha(self.palette.accent_alt, 0.18)),
                line_cap: LineCap::Round,
                ..Default::default()
            },
        );
        frame.stroke(
            &line_path,
            Stroke {
                width: 2.0,
                style: canvas::Style::Solid(self.palette.accent_alt),
                line_cap: LineCap::Round,
                ..Default::default()
            },
        );

        if self.active
            && let Some(&last) = pts.last()
        {
            frame.fill(
                &Path::circle(last, 6.5),
                with_alpha(self.palette.success, 0.28),
            );
            frame.fill(&Path::circle(last, 3.2), self.palette.success);
        }

        vec![frame.into_geometry()]
    }
}

/// Interactive Top Segmented Proportional Archive Composition Strip (click to filter!)
pub struct CompositionBar {
    pub stats: Vec<CategoryStat>,
    pub active_filter: Option<FileCategory>,
    pub palette: Palette,
}

#[derive(Default)]
pub struct CompositionBarState {
    hovered_idx: Option<usize>,
}

pub(crate) fn compute_segments(stats: &[CategoryStat], w: f32) -> Vec<(usize, f32, f32)> {
    if stats.is_empty() || w <= 2.0 {
        return Vec::new();
    }
    let total: f32 = stats.iter().map(|s| s.share_percent.max(0.01)).sum();
    if total <= 0.0 {
        return Vec::new();
    }
    let gap = if stats.len() > 1 {
        (2.0_f32).min(w / (stats.len() as f32 * 3.0))
    } else {
        0.0
    };
    let usable = (w - gap * (stats.len().saturating_sub(1) as f32)).max(1.0);
    let mut x = 0.0_f32;
    let mut out = Vec::with_capacity(stats.len());
    for (i, s) in stats.iter().enumerate() {
        let remain = (w - x).max(0.0);
        if remain <= 0.01 {
            break;
        }
        let seg_w = if i + 1 == stats.len() {
            remain
        } else {
            ((s.share_percent.max(0.01) / total) * usable)
                .max(1.0)
                .min(remain)
        };
        out.push((i, x, seg_w));
        x += seg_w + gap;
    }
    out
}

impl canvas::Program<Message> for CompositionBar {
    type State = CompositionBarState;

    fn update(
        &self,
        state: &mut Self::State,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<Action<Message>> {
        let segs = compute_segments(&self.stats, bounds.width);
        let hit = cursor.position_in(bounds).and_then(|pt| {
            segs.iter()
                .find(|(_, x, sw)| pt.x >= *x && pt.x <= *x + *sw)
                .map(|(i, _, _)| *i)
        });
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
                    && let Some(s) = self.stats.get(idx)
                {
                    let next = if self.active_filter == Some(s.category) {
                        None
                    } else {
                        Some(s.category)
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
        let w = bounds.width.max(10.0);
        let h = bounds.height.max(6.0);

        frame.fill_rectangle(
            Point::ORIGIN,
            Size::new(w, h),
            with_alpha(self.palette.text_muted, 0.18),
        );

        for (idx, x, seg_w) in compute_segments(&self.stats, w) {
            let s = &self.stats[idx];
            let base = category_color(s.category, self.palette);
            let active = self.active_filter == Some(s.category);
            let hovered = state.hovered_idx == Some(idx);
            let dimmed = self.active_filter.is_some() && !active && !hovered;
            let col = if dimmed { with_alpha(base, 0.30) } else { base };
            frame.fill_rectangle(Point::new(x, 0.0), Size::new(seg_w, h), col);
        }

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AeadVerifyVisual {
    Unverified,
    Verified,
    Failed,
}

/// Real `.mpk` v2 1 MiB AEAD Chunk Integrity Strip (shown ONLY for `.mpk` v2 vaults!)
pub struct AeadChunkStrip {
    pub verified_chunks: u64,
    pub total_chunks: u64,
    pub state: AeadVerifyVisual,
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
        let blocks = (self.total_chunks as usize).clamp(1, 32);
        let gap = if blocks > 1 {
            (3.5_f32).min(bounds.width / (blocks as f32 * 3.0))
        } else {
            0.0
        };
        let bw = ((bounds.width - gap * (blocks as f32 - 1.0)) / blocks as f32).max(1.0);
        let h = (bounds.height - 2.0).max(6.0);

        let filled_blocks = if self.total_chunks == 0 {
            0
        } else {
            ((self.verified_chunks as f64 / self.total_chunks as f64) * blocks as f64).round()
                as usize
        };

        for i in 0..blocks {
            let x = i as f32 * (bw + gap);
            let col = match self.state {
                AeadVerifyVisual::Unverified => {
                    if i % 3 == 0 {
                        with_alpha(self.palette.warning, 0.42)
                    } else if i % 3 == 1 {
                        with_alpha(self.palette.accent, 0.45)
                    } else {
                        with_alpha(self.palette.accent_alt, 0.42)
                    }
                }
                AeadVerifyVisual::Verified => {
                    if i < filled_blocks {
                        if i % 4 == 0 {
                            with_alpha(self.palette.warning, 0.92)
                        } else if i % 2 == 0 {
                            with_alpha(self.palette.accent, 0.92)
                        } else {
                            with_alpha(self.palette.success, 0.92)
                        }
                    } else {
                        with_alpha(self.palette.text_muted, 0.22)
                    }
                }
                AeadVerifyVisual::Failed => {
                    if i < filled_blocks {
                        with_alpha(self.palette.warning, 0.85)
                    } else {
                        with_alpha(self.palette.danger, 0.90)
                    }
                }
            };
            let pill = Path::rounded_rectangle(Point::new(x, 1.0), Size::new(bw, h), 3.0.into());
            frame.fill(&pill, col);
        }

        vec![frame.into_geometry()]
    }
}
