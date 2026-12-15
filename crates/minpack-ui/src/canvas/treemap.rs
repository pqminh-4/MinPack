//! Demo 02 (`Obsidian Prism`) Interactive Squarified Space Treemap (`iced::widget::canvas`).
//! Click any folder/file block to drill down or select immediately!

use crate::canvas::category_color;
use crate::message::Message;
use crate::theme::{Palette, format_bytes, with_alpha};
use iced::mouse;
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, Path, Stroke, Text};
use iced::{Font, Point, Rectangle, Renderer, Size, Theme};
use minpack_core::TreemapNode;

pub struct SpaceTreemapCanvas {
    pub nodes: Vec<TreemapNode>,
    pub active_path: Option<String>,
    pub palette: Palette,
}

#[derive(Default)]
pub struct TreemapState {
    hovered_idx: Option<usize>,
}

struct TileRect {
    node_idx: usize,
    rect: Rectangle,
}

fn layout_treemap(nodes: &[TreemapNode], bounds: Size) -> Vec<TileRect> {
    if nodes.is_empty() || bounds.width < 20.0 || bounds.height < 20.0 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(nodes.len());
    let mut x = 0.0_f32;
    let mut y = 0.0_f32;
    let mut w = bounds.width;
    let mut h = bounds.height;
    let gap = 5.0_f32;

    let mut remaining_weight: f64 = nodes
        .iter()
        .map(|n| (n.uncompressed_bytes.max(1)) as f64)
        .sum();

    for (idx, node) in nodes.iter().enumerate() {
        let weight = (node.uncompressed_bytes.max(1)) as f64;
        let frac = if remaining_weight > 0.0 {
            (weight / remaining_weight).clamp(0.10, 1.0) as f32
        } else {
            1.0 / (nodes.len() - idx) as f32
        };

        let is_last = idx + 1 == nodes.len();
        if is_last {
            out.push(TileRect {
                node_idx: idx,
                rect: Rectangle {
                    x,
                    y,
                    width: w.max(1.0),
                    height: h.max(1.0),
                },
            });
            break;
        }

        if w >= h {
            let tw = (w * frac - gap).max(48.0).min(w - gap - 40.0).max(16.0);
            out.push(TileRect {
                node_idx: idx,
                rect: Rectangle {
                    x,
                    y,
                    width: tw,
                    height: h,
                },
            });
            x += tw + gap;
            w = (w - tw - gap).max(1.0);
        } else {
            let th = (h * frac - gap).max(38.0).min(h - gap - 32.0).max(16.0);
            out.push(TileRect {
                node_idx: idx,
                rect: Rectangle {
                    x,
                    y,
                    width: w,
                    height: th,
                },
            });
            y += th + gap;
            h = (h - th - gap).max(1.0);
        }
        remaining_weight = (remaining_weight - weight).max(1.0);
    }

    out
}

impl canvas::Program<Message> for SpaceTreemapCanvas {
    type State = TreemapState;

    fn update(
        &self,
        state: &mut Self::State,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<Action<Message>> {
        let rel = cursor.position_in(bounds);
        let tiles = layout_treemap(&self.nodes, bounds.size());
        let hit = rel.and_then(|pt| {
            tiles
                .iter()
                .find(|t| t.rect.contains(pt))
                .map(|t| t.node_idx)
        });

        match event {
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                if state.hovered_idx != hit {
                    state.hovered_idx = hit;
                    return Some(Action::request_redraw());
                }
                None
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(idx) = hit {
                    if let Some(node) = self.nodes.get(idx) {
                        return Some(Action::publish(Message::TreemapClicked(node.path.clone())));
                    }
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
        let tiles = layout_treemap(&self.nodes, bounds.size());

        for t in tiles {
            let node = &self.nodes[t.node_idx];
            let base_col = category_color(node.category, self.palette);
            let is_hovered = state.hovered_idx == Some(t.node_idx);
            let is_active = self.active_path.as_deref() == Some(node.path.as_str());

            let fill_alpha = if is_hovered {
                if self.palette.is_dark { 0.32 } else { 0.24 }
            } else if is_active {
                if self.palette.is_dark { 0.28 } else { 0.20 }
            } else if self.palette.is_dark {
                0.19
            } else {
                0.13
            };

            let r = t.rect;
            let rounded = Path::rounded_rectangle(
                Point::new(r.x, r.y),
                Size::new(r.width, r.height),
                9.0.into(),
            );
            frame.fill(&rounded, with_alpha(base_col, fill_alpha));
            frame.stroke(
                &rounded,
                Stroke {
                    width: if is_hovered || is_active { 1.6 } else { 1.0 },
                    style: canvas::Style::Solid(with_alpha(
                        base_col,
                        if is_hovered || is_active { 0.85 } else { 0.42 },
                    )),
                    ..Default::default()
                },
            );

            // Render crisp label + metrics if tile is big enough
            if r.width > 74.0 && r.height > 40.0 {
                let max_chars = ((r.width - 20.0) / 7.0).max(6.0) as usize;
                let mut label = node.label.clone();
                if label.chars().count() > max_chars {
                    label = format!(
                        "{}…",
                        label.chars().take(max_chars.saturating_sub(1)).collect::<String>()
                    );
                }
                frame.fill_text(Text {
                    content: label,
                    position: Point::new(r.x + 10.0, r.y + 8.0),
                    color: self.palette.text_primary,
                    size: 12.0.into(),
                    font: Font {
                        weight: iced::font::Weight::Semibold,
                        ..Font::DEFAULT
                    },
                    ..Default::default()
                });

                if r.height > 62.0 {
                    let sub = format!(
                        "{} • {:.0}%",
                        format_bytes(node.uncompressed_bytes),
                        node.share_percent
                    );
                    frame.fill_text(Text {
                        content: sub,
                        position: Point::new(r.x + 10.0, r.y + r.height - 22.0),
                        color: base_col,
                        size: 12.5.into(),
                        font: Font {
                            weight: iced::font::Weight::Bold,
                            ..Font::DEFAULT
                        },
                        ..Default::default()
                    });
                }
                if r.width > 145.0 && r.height > 62.0 && node.savings_percent > 1.0 {
                    frame.fill_text(Text {
                        content: format!("−{:.0}%", node.savings_percent),
                        position: Point::new(r.x + r.width - 10.0, r.y + r.height - 21.0),
                        color: self.palette.success,
                        size: 10.5.into(),
                        font: Font::MONOSPACE,
                        align_x: iced::alignment::Horizontal::Right.into(),
                        ..Default::default()
                    });
                }
            }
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
