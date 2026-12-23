//! True Squarified Space Treemap (`iced::widget::canvas`) for Obsidian Prism.
//! - Uses Bruls-Huizing-van Wijk squarified strip packing for balanced aspect ratios
//! - Clears hover cleanly on `CursorLeft`
//! - Aggregates tail nodes beyond 11 blocks into an interactive `Other` bucket

use crate::canvas::category_color;
use crate::message::Message;
use crate::theme::{Palette, format_bytes, with_alpha};
use iced::mouse;
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, Path, Stroke, Text};
use iced::{Font, Point, Rectangle, Renderer, Size, Theme};
use minpack_core::{FileCategory, TreemapNode};

pub struct SpaceTreemapCanvas {
    pub nodes: Vec<TreemapNode>,
    pub active_path: Option<String>,
    pub other_label: &'static str,
    pub palette: Palette,
}

#[derive(Default)]
pub struct TreemapState {
    hovered_idx: Option<usize>,
}

pub(crate) struct TileRect {
    pub(crate) node: TreemapNode,
    pub(crate) is_other_bucket: bool,
    pub(crate) rect: Rectangle,
}

/// Prepares up to 11 primary nodes + an aggregated `Other` bucket for remaining items.
fn prepare_display_nodes(nodes: &[TreemapNode], other_label: &str) -> Vec<(TreemapNode, bool)> {
    const MAX_PRIMARY: usize = 11;
    if nodes.len() <= MAX_PRIMARY + 1 {
        return nodes.iter().cloned().map(|n| (n, false)).collect();
    }
    let mut out: Vec<(TreemapNode, bool)> = nodes[..MAX_PRIMARY]
        .iter()
        .cloned()
        .map(|n| (n, false))
        .collect();
    let tail = &nodes[MAX_PRIMARY..];
    let raw_sum: u64 = tail.iter().map(|n| n.uncompressed_bytes).sum();
    let packed_sum: u64 = tail.iter().map(|n| n.compressed_bytes).sum();
    let share_sum: f32 = tail.iter().map(|n| n.share_percent).sum();
    let savings = if raw_sum > 0 {
        ((1.0 - packed_sum as f64 / raw_sum as f64) * 100.0).max(0.0) as f32
    } else {
        0.0
    };
    let file_count_sum: u64 = tail.iter().map(|n| n.file_count).sum();
    out.push((
        TreemapNode {
            label: format!("{other_label} ({})", tail.len()),
            path: String::new(),
            is_dir: false,
            file_count: file_count_sum,
            uncompressed_bytes: raw_sum.max(1),
            compressed_bytes: packed_sum,
            share_percent: share_sum,
            savings_percent: savings,
            category: FileCategory::Other,
        },
        true,
    ));
    out
}

fn worst_aspect_ratio(row_areas: &[f64], side: f64) -> f64 {
    if row_areas.is_empty() || side <= 0.0 {
        return f64::INFINITY;
    }
    let sum: f64 = row_areas.iter().sum();
    if sum <= 0.0 {
        return f64::INFINITY;
    }
    let s2 = sum * sum;
    let side2 = side * side;
    let mut worst = 0.0_f64;
    for &a in row_areas {
        if a <= 0.0 {
            continue;
        }
        let r1 = (side2 * a) / s2;
        let r2 = s2 / (side2 * a);
        worst = worst.max(r1.max(r2));
    }
    worst
}

pub(crate) fn layout_squarified(
    nodes: &[TreemapNode],
    bounds: Size,
    other_label: &str,
) -> Vec<TileRect> {
    if nodes.is_empty() || bounds.width < 24.0 || bounds.height < 24.0 {
        return Vec::new();
    }
    let prepared = prepare_display_nodes(nodes, other_label);
    let total_weight: f64 = prepared
        .iter()
        .map(|(n, _)| (n.uncompressed_bytes.max(1)) as f64)
        .sum();
    if total_weight <= 0.0 {
        return Vec::new();
    }

    let total_area = (bounds.width as f64) * (bounds.height as f64);
    let items: Vec<(TreemapNode, bool, f64)> = prepared
        .into_iter()
        .map(|(n, is_other)| {
            let area = ((n.uncompressed_bytes.max(1) as f64) / total_weight) * total_area;
            (n, is_other, area.max(1.0))
        })
        .collect();

    let mut out = Vec::with_capacity(items.len());
    let mut rx = 0.0_f64;
    let mut ry = 0.0_f64;
    let mut rw = bounds.width as f64;
    let mut rh = bounds.height as f64;
    let gap = 4.0_f32;

    let mut cursor = 0usize;
    while cursor < items.len() && rw > 2.0 && rh > 2.0 {
        let short_side = rw.min(rh);
        let mut row_end = cursor + 1;
        let mut row_areas = vec![items[cursor].2];
        let mut cur_worst = worst_aspect_ratio(&row_areas, short_side);

        while row_end < items.len() {
            row_areas.push(items[row_end].2);
            let next_worst = worst_aspect_ratio(&row_areas, short_side);
            if next_worst <= cur_worst {
                cur_worst = next_worst;
                row_end += 1;
            } else {
                row_areas.pop();
                break;
            }
        }

        let row_sum: f64 = row_areas.iter().sum();
        let horizontal_strip = rw >= rh; // pack vertically along left column if wide
        if horizontal_strip {
            let strip_w = (row_sum / rh).min(rw).max(1.0);
            let mut cy = ry;
            for (i, item) in items[cursor..row_end].iter().enumerate() {
                let is_last = i + 1 == (row_end - cursor);
                let tile_h = if is_last {
                    (ry + rh - cy).max(1.0)
                } else {
                    (item.2 / strip_w).max(1.0)
                };
                out.push(TileRect {
                    node: item.0.clone(),
                    is_other_bucket: item.1,
                    rect: Rectangle {
                        x: rx as f32 + gap * 0.5,
                        y: cy as f32 + gap * 0.5,
                        width: (strip_w as f32 - gap).max(2.0),
                        height: (tile_h as f32 - gap).max(2.0),
                    },
                });
                cy += tile_h;
            }
            rx += strip_w;
            rw = (rw - strip_w).max(0.0);
        } else {
            let strip_h = (row_sum / rw).min(rh).max(1.0);
            let mut cx = rx;
            for (i, item) in items[cursor..row_end].iter().enumerate() {
                let is_last = i + 1 == (row_end - cursor);
                let tile_w = if is_last {
                    (rx + rw - cx).max(1.0)
                } else {
                    (item.2 / strip_h).max(1.0)
                };
                out.push(TileRect {
                    node: item.0.clone(),
                    is_other_bucket: item.1,
                    rect: Rectangle {
                        x: cx as f32 + gap * 0.5,
                        y: ry as f32 + gap * 0.5,
                        width: (tile_w as f32 - gap).max(2.0),
                        height: (strip_h as f32 - gap).max(2.0),
                    },
                });
                cx += tile_w;
            }
            ry += strip_h;
            rh = (rh - strip_h).max(0.0);
        }
        cursor = row_end;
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
        let tiles = layout_squarified(&self.nodes, bounds.size(), self.other_label);
        let hit = cursor.position_in(bounds).and_then(|pt| {
            tiles
                .iter()
                .enumerate()
                .find(|(_, t)| !t.is_other_bucket && t.rect.contains(pt))
                .map(|(i, _)| i)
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
                    && let Some(tile) = tiles.get(idx)
                    && !tile.is_other_bucket
                    && !tile.node.path.is_empty()
                {
                    return Some(Action::publish(Message::TreemapClicked(
                        tile.node.path.clone(),
                    )));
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
        let tiles = layout_squarified(&self.nodes, bounds.size(), self.other_label);

        for (idx, t) in tiles.iter().enumerate() {
            let node = &t.node;
            let base_col = if t.is_other_bucket {
                self.palette.text_muted
            } else {
                category_color(node.category, self.palette)
            };
            let is_hovered = state.hovered_idx == Some(idx);
            let is_active =
                !t.is_other_bucket && self.active_path.as_deref() == Some(node.path.as_str());

            let fill_alpha = if is_hovered {
                if self.palette.is_dark { 0.34 } else { 0.25 }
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
                8.0.into(),
            );
            frame.fill(&rounded, with_alpha(base_col, fill_alpha));
            frame.stroke(
                &rounded,
                Stroke {
                    width: if is_hovered || is_active { 1.6 } else { 1.0 },
                    style: canvas::Style::Solid(with_alpha(
                        base_col,
                        if is_hovered || is_active { 0.88 } else { 0.42 },
                    )),
                    ..Default::default()
                },
            );

            if r.width > 64.0 && r.height > 32.0 {
                let max_chars = ((r.width - 16.0) / 6.8).max(5.0) as usize;
                let mut label = node.label.clone();
                if label.chars().count() > max_chars {
                    label = format!(
                        "{}…",
                        label
                            .chars()
                            .take(max_chars.saturating_sub(1))
                            .collect::<String>()
                    );
                }
                frame.fill_text(Text {
                    content: label,
                    position: Point::new(r.x + 8.0, r.y + 7.0),
                    color: self.palette.text_primary,
                    size: 11.5.into(),
                    font: Font {
                        weight: iced::font::Weight::Semibold,
                        ..Font::DEFAULT
                    },
                    ..Default::default()
                });

                if r.height > 54.0 {
                    let sub = format!(
                        "{} • {:.0}%",
                        format_bytes(node.uncompressed_bytes),
                        node.share_percent
                    );
                    frame.fill_text(Text {
                        content: sub,
                        position: Point::new(r.x + 8.0, r.y + r.height - 20.0),
                        color: base_col,
                        size: 11.5.into(),
                        font: Font {
                            weight: iced::font::Weight::Bold,
                            ..Font::DEFAULT
                        },
                        ..Default::default()
                    });
                }
                if r.width > 135.0 && r.height > 54.0 && node.savings_percent > 1.0 {
                    frame.fill_text(Text {
                        content: format!("−{:.0}%", node.savings_percent),
                        position: Point::new(r.x + r.width - 8.0, r.y + r.height - 19.0),
                        color: self.palette.success,
                        size: 10.0.into(),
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
