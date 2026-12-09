use crate::dom::NodeId;
use crate::layout::{LayoutResult, Rect};
use crate::style::cascade::StyleResult;
use crate::style::computed::{ComputedStyle, ScrollbarWidth};
use std::collections::HashMap;
use taffy::Overflow;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scroller {
    pub node: NodeId,
    pub port: Rect,
    pub offset: (f32, f32),
    pub max: (f32, f32),
    pub axes: (bool, bool),
}

impl Scroller {
    pub fn can_move(&self, dx: f32, dy: f32) -> bool {
        let x = self.axes.0
            && ((dx < 0.0 && self.offset.0 > 0.0) || (dx > 0.0 && self.offset.0 < self.max.0));
        let y = self.axes.1
            && ((dy < 0.0 && self.offset.1 > 0.0) || (dy > 0.0 && self.offset.1 < self.max.1));
        x || y
    }
}

const INSET: f32 = 2.0;
const MIN_THUMB: f32 = 24.0;

pub fn bar_width(w: ScrollbarWidth) -> Option<f32> {
    match w {
        ScrollbarWidth::Auto => Some(6.0),
        ScrollbarWidth::Thin => Some(4.0),
        ScrollbarWidth::None => None,
    }
}

pub fn gutter(s: &ComputedStyle) -> f32 {
    match bar_width(s.scrollbar_width) {
        Some(width) if s.scrollbar_gutter => width + 2.0 * INSET,
        _ => 0.0,
    }
}

impl Scroller {
    fn shows(&self, vertical: bool) -> bool {
        if vertical {
            self.axes.1 && self.max.1 > 0.0
        } else {
            self.axes.0 && self.max.0 > 0.0
        }
    }

    pub fn track(&self, vertical: bool, width: f32) -> Option<Rect> {
        if !self.shows(vertical) {
            return None;
        }
        let p = self.port;
        let corner = if self.shows(!vertical) {
            width + INSET
        } else {
            0.0
        };
        let r = if vertical {
            Rect {
                x: p.x + p.width - INSET - width,
                y: p.y + INSET,
                width,
                height: p.height - 2.0 * INSET - corner,
            }
        } else {
            Rect {
                x: p.x + INSET,
                y: p.y + p.height - INSET - width,
                width: p.width - 2.0 * INSET - corner,
                height: width,
            }
        };
        (r.width > 0.0 && r.height > 0.0 && r.x >= p.x && r.y >= p.y).then_some(r)
    }

    pub fn thumb(&self, vertical: bool, width: f32) -> Option<Rect> {
        let t = self.track(vertical, width)?;
        let (len, view, max, off) = if vertical {
            (t.height, self.port.height, self.max.1, self.offset.1)
        } else {
            (t.width, self.port.width, self.max.0, self.offset.0)
        };
        let size = (len * view / (view + max)).clamp(MIN_THUMB.min(len), len);
        let at = (len - size) * (off / max).clamp(0.0, 1.0);
        Some(if vertical {
            Rect {
                y: t.y + at,
                height: size,
                ..t
            }
        } else {
            Rect {
                x: t.x + at,
                width: size,
                ..t
            }
        })
    }

    pub fn offset_for_thumb(&self, vertical: bool, width: f32, start: f32) -> Option<f32> {
        let t = self.track(vertical, width)?;
        let thumb = self.thumb(vertical, width)?;
        let (len, size, origin, max) = if vertical {
            (t.height, thumb.height, t.y, self.max.1)
        } else {
            (t.width, thumb.width, t.x, self.max.0)
        };
        let room = len - size;
        (room > 0.0).then(|| ((start - origin) / room).clamp(0.0, 1.0) * max)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Offsets(pub HashMap<NodeId, (f32, f32)>);

impl Offsets {
    pub fn get(&self, node: NodeId) -> (f32, f32) {
        self.0.get(&node).copied().unwrap_or((0.0, 0.0))
    }
}

fn user_axes(s: &ComputedStyle, root: bool) -> (bool, bool) {
    let o = s.layout.overflow;
    if root {
        let free = |v: Overflow| !matches!(v, Overflow::Hidden | Overflow::Clip);
        return (free(o.x), free(o.y));
    }
    (o.x == Overflow::Scroll, o.y == Overflow::Scroll)
}

fn clips(s: &ComputedStyle) -> (bool, bool) {
    let o = s.layout.overflow;
    let hides = |v: Overflow| matches!(v, Overflow::Hidden | Overflow::Scroll);
    (
        o.x != Overflow::Visible || hides(o.y),
        o.y != Overflow::Visible || hides(o.x),
    )
}

fn clean(v: f32, max: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, max)
    } else {
        0.0
    }
}

fn fixed(styles: &StyleResult, node: NodeId) -> bool {
    styles
        .style(node)
        .is_some_and(|s| s.layout.position == taffy::Position::Fixed)
}

pub fn apply(layout: &mut LayoutResult, styles: &StyleResult, offsets: &mut Offsets) {
    let n = layout.boxes.len();
    if layout.shift.len() != n {
        layout.shift = vec![(0.0, 0.0); n];
    }
    let mut far: Vec<(f32, f32)> = vec![(f32::NEG_INFINITY, f32::NEG_INFINITY); n];
    let mut inner: Vec<(f32, f32)> = vec![(f32::NEG_INFINITY, f32::NEG_INFINITY); n];
    for &node in layout.order.iter().rev() {
        let Some(b) = layout.boxes[node].as_ref() else {
            continue;
        };
        let (sx, sy) = layout.shift[node];
        let r = b.border_box;
        let own = (r.x - sx + r.width, r.y - sy + r.height);
        let below = inner[node];
        far[node] = (own.0.max(below.0), own.1.max(below.1));
        let Some(parent) = layout.containing[node] else {
            continue;
        };
        if fixed(styles, node) {
            continue;
        }
        let (cx, cy) = styles.style(node).map_or((false, false), clips);
        let give = (
            if cx { own.0 } else { far[node].0 },
            if cy { own.1 } else { far[node].1 },
        );
        let p = &mut inner[parent];
        p.0 = p.0.max(give.0);
        p.1 = p.1.max(give.1);
    }
    let mut scrollers = Vec::new();
    let mut applied: HashMap<NodeId, (f32, f32)> = HashMap::new();
    for &node in &layout.order {
        let (Some(b), Some(s)) = (layout.boxes[node].as_ref(), styles.style(node)) else {
            continue;
        };
        if b.text.is_some() {
            continue;
        }
        let root = node == layout.root;
        let axes = user_axes(s, root);
        if !axes.0 && !axes.1 {
            continue;
        }
        let (sx, sy) = layout.shift[node];
        let port = b.padding_box();
        let base = (port.x - sx, port.y - sy);
        let content = inner[node];
        let max = (
            if axes.0 {
                (content.0 + b.padding[1] - base.0 - port.width).max(0.0)
            } else {
                0.0
            },
            if axes.1 {
                (content.1 + b.padding[2] - base.1 - port.height).max(0.0)
            } else {
                0.0
            },
        );
        let max = (clean(max.0, f32::MAX), clean(max.1, f32::MAX));
        let want = offsets.get(node);
        let offset = (clean(want.0, max.0), clean(want.1, max.1));
        if offset != (0.0, 0.0) {
            offsets.0.insert(node, offset);
            applied.insert(node, (offset.0.round(), offset.1.round()));
        } else {
            offsets.0.remove(&node);
        }
        if max.0 > 0.0 || max.1 > 0.0 {
            scrollers.push(Scroller {
                node,
                port: Rect {
                    x: base.0,
                    y: base.1,
                    width: port.width,
                    height: port.height,
                },
                offset,
                max,
                axes,
            });
        }
    }
    offsets
        .0
        .retain(|node, _| scrollers.iter().any(|s| s.node == *node));
    let mut next = vec![(0.0f32, 0.0f32); n];
    for &node in &layout.order {
        let from = layout.containing[node]
            .filter(|_| !fixed(styles, node))
            .map_or((0.0, 0.0), |p| {
                let (px, py) = next[p];
                let (ox, oy) = applied.get(&p).copied().unwrap_or((0.0, 0.0));
                (px - ox, py - oy)
            });
        next[node] = from;
        let old = layout.shift[node];
        if let Some(b) = layout.boxes[node].as_mut() {
            b.border_box.x += from.0 - old.0;
            b.border_box.y += from.1 - old.1;
        }
    }
    for s in &mut scrollers {
        let (dx, dy) = next[s.node];
        s.port.x += dx;
        s.port.y += dy;
    }
    layout.shift = next;
    layout.scrollers = scrollers;
}
