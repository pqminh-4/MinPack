//! Custom Iced 0.14 `tiny-skia` Canvas primitives:
//! - `AuroraBackdrop`: Translucent COSMIC Aurora / Swiss Porcelain frosted surface + ambient glow + hairline rim
//! - `AuroraProgressBar`: Smooth cyan-to-cobalt gradient progress bar with shimmer highlight
//! - `StepStatusDot`: Vector emerald checkmark / spinning cyan ring / muted pending ring
//! - `SuccessHeroBadge`: Glowing radial emerald-cyan completion badge
//! - `SpinnerIconHalo`: Spinning cyan aurora ring behind the app icon during installation

use crate::theme::{Palette, hex, rgba};
use iced::mouse;
use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke, gradient};
use iced::{Color, Point, Rectangle, Renderer, Size, Theme};
use std::f32::consts::{PI, TAU};

pub struct AuroraBackdrop<'a> {
    pub palette: Palette,
    pub cache: &'a canvas::Cache,
}

impl<M> canvas::Program<M> for AuroraBackdrop<'_> {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let geom = self.cache.draw(renderer, bounds.size(), |frame| {
            let w = bounds.width;
            let h = bounds.height;

            // 1. Base frosted window fill with silky diagonal Aurora sheen
            if self.palette.is_dark {
                let base_grad = gradient::Linear::new(Point::ORIGIN, Point::new(w, h))
                    .add_stop(0.0, rgba(16, 26, 44, self.palette.base_bg.a))
                    .add_stop(0.42, self.palette.base_bg)
                    .add_stop(1.0, rgba(11, 14, 24, self.palette.base_bg.a));
                frame.fill_rectangle(Point::ORIGIN, bounds.size(), base_grad);
            } else {
                let base_grad = gradient::Linear::new(Point::ORIGIN, Point::new(w, h))
                    .add_stop(0.0, rgba(247, 250, 255, self.palette.base_bg.a))
                    .add_stop(0.55, self.palette.base_bg)
                    .add_stop(1.0, rgba(238, 242, 249, self.palette.base_bg.a));
                frame.fill_rectangle(Point::ORIGIN, bounds.size(), base_grad);
            }

            // 2. Velvety 36-layer radial ambient Aurora bloom behind hero region (cached once!)
            if self.palette.is_dark {
                let cyan_center = Point::new(w * 0.22, h * 0.22);
                fill_soft_radial_glow(frame, cyan_center, w * 0.50, 86, 212, 224, 0.13);
                fill_soft_radial_glow(
                    frame,
                    Point::new(w * 0.34, h * 0.28),
                    w * 0.44,
                    46,
                    124,
                    246,
                    0.08,
                );
                let violet_center = Point::new(w * 0.84, h * 0.14);
                fill_soft_radial_glow(frame, violet_center, w * 0.44, 99, 102, 241, 0.08);
            } else {
                let sky_center = Point::new(w * 0.20, h * 0.18);
                fill_soft_radial_glow(frame, sky_center, w * 0.48, 56, 189, 248, 0.08);
            }

            // 3. Subtle top divider below 42px custom titlebar
            let divider = Path::line(Point::new(0.0, 42.0), Point::new(w, 42.0));
            frame.stroke(
                &divider,
                Stroke::default()
                    .with_color(if self.palette.is_dark {
                        rgba(255, 255, 255, 0.07)
                    } else {
                        rgba(15, 23, 42, 0.07)
                    })
                    .with_width(1.0),
            );

            // 4. Crisp 1px inset hairline frame border
            let border_rect = Path::rectangle(Point::new(0.5, 0.5), Size::new(w - 1.0, h - 1.0));
            frame.stroke(
                &border_rect,
                Stroke::default()
                    .with_color(if self.palette.is_dark {
                        rgba(255, 255, 255, 0.13)
                    } else {
                        rgba(15, 23, 42, 0.11)
                    })
                    .with_width(1.0),
            );
        });

        vec![geom]
    }
}

pub struct AuroraProgressBar {
    pub progress: f32,
    pub phase: f32,
    pub palette: Palette,
}

impl<M> canvas::Program<M> for AuroraProgressBar {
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
        let w = bounds.width;
        let h = bounds.height;
        let r = h * 0.5;

        // Track (built-in Path::rounded_rectangle for mathematically perfect pill capsule)
        let radius = iced::border::Radius::from(r);
        let track = Path::rounded_rectangle(Point::ORIGIN, Size::new(w, h), radius);
        frame.fill(&track, self.palette.track_bg);

        // Fill
        let frac = self.progress.clamp(0.02, 1.0);
        let fill_w = (w * frac).max(h);
        let fill_path = Path::rounded_rectangle(Point::ORIGIN, Size::new(fill_w, h), radius);
        let grad = gradient::Linear::new(Point::new(0.0, 0.0), Point::new(w, 0.0))
            .add_stop(0.0, self.palette.accent_alt)
            .add_stop(0.55, self.palette.accent)
            .add_stop(1.0, hex(0x7CF4FF));
        frame.fill(&fill_path, grad);

        // Subtle moving specular highlight along active bar
        if self.progress < 0.995 && fill_w > h * 2.0 {
            let shimmer_x = ((self.phase * 0.45) % 1.3 - 0.15) * fill_w;
            let sx = shimmer_x.clamp(r, fill_w - r);
            let shimmer = gradient::Linear::new(
                Point::new((sx - h * 3.0).max(0.0), 0.0),
                Point::new((sx + h * 3.0).min(fill_w), 0.0),
            )
            .add_stop(0.0, Color::TRANSPARENT)
            .add_stop(0.5, rgba(255, 255, 255, 0.36))
            .add_stop(1.0, Color::TRANSPARENT);
            frame.fill(&fill_path, shimmer);
        }

        vec![frame.into_geometry()]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepVisualState {
    Pending,
    Active,
    Done,
}

pub struct StepStatusDot {
    pub state: StepVisualState,
    pub phase: f32,
    pub palette: Palette,
}

impl<M> canvas::Program<M> for StepStatusDot {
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
        let c = Point::new(bounds.width * 0.5, bounds.height * 0.5);
        let r = bounds.width.min(bounds.height) * 0.42;

        match self.state {
            StepVisualState::Done => {
                frame.fill(&Path::circle(c, r), self.palette.success);
                let check = Path::new(|b| {
                    b.move_to(Point::new(c.x - r * 0.44, c.y + r * 0.02));
                    b.line_to(Point::new(c.x - r * 0.10, c.y + r * 0.36));
                    b.line_to(Point::new(c.x + r * 0.48, c.y - r * 0.32));
                });
                frame.stroke(
                    &check,
                    Stroke::default()
                        .with_color(if self.palette.is_dark {
                            hex(0x041C11)
                        } else {
                            Color::WHITE
                        })
                        .with_width(2.0)
                        .with_line_cap(canvas::LineCap::Round)
                        .with_line_join(canvas::LineJoin::Round),
                );
            }
            StepVisualState::Active => {
                // Muted ring track
                frame.stroke(
                    &Path::circle(c, r),
                    Stroke::default()
                        .with_color(self.palette.border_strong)
                        .with_width(2.0),
                );
                // Animated cyan spinning arc
                let start = self.phase * 4.5;
                let arc = Path::new(|b| {
                    b.arc(canvas::path::Arc {
                        center: c,
                        radius: r,
                        start_angle: iced::Radians(start),
                        end_angle: iced::Radians(start + PI * 1.25),
                    });
                });
                frame.stroke(
                    &arc,
                    Stroke::default()
                        .with_color(self.palette.accent)
                        .with_width(2.2)
                        .with_line_cap(canvas::LineCap::Round),
                );
            }
            StepVisualState::Pending => {
                frame.stroke(
                    &Path::circle(c, r),
                    Stroke::default()
                        .with_color(self.palette.border_strong)
                        .with_width(1.5),
                );
            }
        }

        vec![frame.into_geometry()]
    }
}

pub struct SuccessHeroBadge {
    pub is_error: bool,
}

impl<M> canvas::Program<M> for SuccessHeroBadge {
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
        let c = Point::new(bounds.width * 0.5, bounds.height * 0.5);
        let outer = bounds.width.min(bounds.height) * 0.48;
        let core = outer * 0.64;

        let ((gr, gg, gb), start_c, end_c) = if self.is_error {
            ((244u8, 63u8, 94u8), hex(0xFB7185), hex(0xE11D48))
        } else {
            ((61u8, 214u8, 140u8), hex(0x52F0A8), hex(0x18B5B8))
        };

        // Soft outer radial aura
        fill_soft_radial_glow(&mut frame, c, outer, gr, gg, gb, 0.28);

        // Main circular badge
        let badge_grad = gradient::Linear::new(
            Point::new(c.x - core, c.y - core),
            Point::new(c.x + core, c.y + core),
        )
        .add_stop(0.0, start_c)
        .add_stop(1.0, end_c);
        frame.fill(&Path::circle(c, core), badge_grad);

        // Symbol inside
        if self.is_error {
            let d = core * 0.34;
            let cross = Path::new(|b| {
                b.move_to(Point::new(c.x - d, c.y - d));
                b.line_to(Point::new(c.x + d, c.y + d));
                b.move_to(Point::new(c.x + d, c.y - d));
                b.line_to(Point::new(c.x - d, c.y + d));
            });
            frame.stroke(
                &cross,
                Stroke::default()
                    .with_color(Color::WHITE)
                    .with_width(4.0)
                    .with_line_cap(canvas::LineCap::Round),
            );
        } else {
            let check = Path::new(|b| {
                b.move_to(Point::new(c.x - core * 0.36, c.y + core * 0.02));
                b.line_to(Point::new(c.x - core * 0.08, c.y + core * 0.30));
                b.line_to(Point::new(c.x + core * 0.38, c.y - core * 0.26));
            });
            frame.stroke(
                &check,
                Stroke::default()
                    .with_color(Color::WHITE)
                    .with_width(4.2)
                    .with_line_cap(canvas::LineCap::Round)
                    .with_line_join(canvas::LineJoin::Round),
            );
        }

        vec![frame.into_geometry()]
    }
}

pub struct SpinnerIconHalo {
    pub phase: f32,
    pub palette: Palette,
}

impl<M> canvas::Program<M> for SpinnerIconHalo {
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
        let c = Point::new(bounds.width * 0.5, bounds.height * 0.5);
        let r = bounds.width.min(bounds.height) * 0.45;

        frame.stroke(
            &Path::circle(c, r),
            Stroke::default()
                .with_color(rgba(86, 212, 224, 0.18))
                .with_width(2.0),
        );

        let start = (self.phase * 2.8) % TAU;
        let arc = Path::new(|b| {
            b.arc(canvas::path::Arc {
                center: c,
                radius: r,
                start_angle: iced::Radians(start),
                end_angle: iced::Radians(start + PI * 1.15),
            });
        });
        frame.stroke(
            &arc,
            Stroke::default()
                .with_color(self.palette.accent)
                .with_width(2.4)
                .with_line_cap(canvas::LineCap::Round),
        );

        vec![frame.into_geometry()]
    }
}

fn fill_soft_radial_glow(
    frame: &mut Frame,
    center: Point,
    radius: f32,
    r: u8,
    g: u8,
    b: u8,
    peak_alpha: f32,
) {
    const LAYERS: usize = 36;
    for i in (1..=LAYERS).rev() {
        let t = i as f32 / LAYERS as f32;
        let rad = radius * t;
        // Smooth cosine bell falloff with ultra-fine alpha steps (eliminates visible rings)
        let weight = (1.0 - t).powf(1.8);
        let alpha = (peak_alpha / (LAYERS as f32)) * (0.45 + 2.4 * weight);
        frame.fill(
            &Path::circle(center, rad),
            rgba(r, g, b, alpha.clamp(0.0, 0.06)),
        );
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChromeGlyph {
    Moon,
    Sun,
    Minimize,
    Close,
    BulletDot,
}

pub struct ChromeIcon {
    pub glyph: ChromeGlyph,
    pub color: Color,
}

impl<M> canvas::Program<M> for ChromeIcon {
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
        let c = Point::new(bounds.width * 0.5, bounds.height * 0.5);
        let stroke = Stroke::default()
            .with_color(self.color)
            .with_width(1.5)
            .with_line_cap(canvas::LineCap::Round)
            .with_line_join(canvas::LineJoin::Round);

        match self.glyph {
            ChromeGlyph::Minimize => {
                let line = Path::line(Point::new(c.x - 5.0, c.y), Point::new(c.x + 5.0, c.y));
                frame.stroke(&line, stroke);
            }
            ChromeGlyph::Close => {
                let x_path = Path::new(|b| {
                    b.move_to(Point::new(c.x - 4.5, c.y - 4.5));
                    b.line_to(Point::new(c.x + 4.5, c.y + 4.5));
                    b.move_to(Point::new(c.x + 4.5, c.y - 4.5));
                    b.line_to(Point::new(c.x - 4.5, c.y + 4.5));
                });
                frame.stroke(&x_path, stroke);
            }
            ChromeGlyph::Sun => {
                frame.stroke(&Path::circle(c, 3.0), stroke);
                for i in 0..8 {
                    let a = (i as f32) * (TAU / 8.0);
                    let p1 = Point::new(c.x + a.cos() * 4.8, c.y + a.sin() * 4.8);
                    let p2 = Point::new(c.x + a.cos() * 6.4, c.y + a.sin() * 6.4);
                    frame.stroke(&Path::line(p1, p2), stroke);
                }
            }
            ChromeGlyph::Moon => {
                // Crisp closed crescent moon drawn with smooth cubic curves
                let moon = Path::new(|b| {
                    b.move_to(Point::new(c.x + 1.0, c.y - 5.4));
                    b.bezier_curve_to(
                        Point::new(c.x - 4.8, c.y - 5.2),
                        Point::new(c.x - 6.6, c.y + 1.4),
                        Point::new(c.x - 1.8, c.y + 4.8),
                    );
                    b.bezier_curve_to(
                        Point::new(c.x + 1.4, c.y + 6.6),
                        Point::new(c.x + 5.0, c.y + 4.4),
                        Point::new(c.x + 5.4, c.y + 1.4),
                    );
                    b.bezier_curve_to(
                        Point::new(c.x + 2.2, c.y + 2.2),
                        Point::new(c.x - 0.8, c.y + 0.4),
                        Point::new(c.x - 0.8, c.y - 2.2),
                    );
                    b.bezier_curve_to(
                        Point::new(c.x - 0.8, c.y - 3.6),
                        Point::new(c.x - 0.1, c.y - 4.6),
                        Point::new(c.x + 1.0, c.y - 5.4),
                    );
                    b.close();
                });
                frame.stroke(&moon, stroke);
            }
            ChromeGlyph::BulletDot => {
                frame.fill(&Path::circle(c, 2.8), self.color);
            }
        }

        vec![frame.into_geometry()]
    }
}
