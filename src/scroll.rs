use crate::dom::NodeId;
use crate::layout::{LayoutResult, Rect};
use crate::style::cascade::StyleResult;
use crate::style::computed::{ComputedStyle, ScrollbarWidth};
use std::collections::HashMap;
use taffy::Overflow;

pub const MIN_INTERSECT_FOR_REVEAL: f32 = 32.0;

pub fn reveal((start, len): (f32, f32), (port, plen): (f32, f32), enough: f32) -> f32 {
    let end = start + len;
    let shown = (end.min(port + plen) - start.max(port)).max(0.0);
    if shown >= len || shown >= enough || shown >= plen {
        0.0
    } else if shown > 0.0 {
        let bottom = (end > port + plen && len < plen) || (end < port + plen && len > plen);
        if bottom {
            end - (port + plen)
        } else {
            start - port
        }
    } else {
        start + (len - plen) / 2.0 - port
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scroller {
    pub node: NodeId,
    pub port: Rect,
    pub offset: (f32, f32),
    pub max: (f32, f32),
    pub axes: (bool, bool),
    pub bar_alpha: f32,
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

const SIDE: f32 = 2.0;
const END: f32 = 6.0;
const EDGE: f32 = 1.0;
const MIN_THUMB: f32 = 40.0;

pub fn bar_width(w: ScrollbarWidth) -> Option<f32> {
    match w {
        ScrollbarWidth::Auto | ScrollbarWidth::Thin => Some(3.0 + 2.0 * EDGE),
        ScrollbarWidth::None => None,
    }
}

pub fn edge() -> f32 {
    EDGE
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
            width + SIDE
        } else {
            0.0
        };
        let r = if vertical {
            Rect {
                x: p.x + p.width - SIDE - width,
                y: p.y,
                width,
                height: p.height - corner,
            }
        } else {
            Rect {
                x: p.x,
                y: p.y + p.height - SIDE - width,
                width: p.width - corner,
                height: width,
            }
        };
        (r.width > 0.0 && r.height > 0.0 && r.x >= p.x && r.y >= p.y).then_some(r)
    }

    fn slot(&self, vertical: bool, width: f32) -> Option<(Rect, f32, f32)> {
        let t = self.track(vertical, width)?;
        let (len, view, max, off) = if vertical {
            (t.height, self.port.height, self.max.1, self.offset.1)
        } else {
            (t.width, self.port.width, self.max.0, self.offset.0)
        };
        let size = (view * len / (view + max))
            .round()
            .clamp(MIN_THUMB.min(len), len);
        let at = (len - size) * (off / max).clamp(0.0, 1.0);
        Some((t, size, at))
    }

    pub fn thumb(&self, vertical: bool, width: f32) -> Option<Rect> {
        let (t, size, at) = self.slot(vertical, width)?;
        let drawn = size - 2.0 * END;
        if drawn <= 0.0 {
            return None;
        }
        Some(if vertical {
            Rect {
                y: t.y + at + END,
                height: drawn,
                ..t
            }
        } else {
            Rect {
                x: t.x + at + END,
                width: drawn,
                ..t
            }
        })
    }

    pub fn offset_for_thumb(&self, vertical: bool, width: f32, start: f32) -> Option<f32> {
        let (t, size, _) = self.slot(vertical, width)?;
        let (len, origin, max) = if vertical {
            (t.height, t.y, self.max.1)
        } else {
            (t.width, t.x, self.max.0)
        };
        let room = len - size;
        (room > 0.0).then(|| ((start - END - origin) / room).clamp(0.0, 1.0) * max)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Offsets(pub HashMap<NodeId, (f32, f32)>, pub HashMap<NodeId, f32>);

impl Offsets {
    pub fn get(&self, node: NodeId) -> (f32, f32) {
        self.0.get(&node).copied().unwrap_or((0.0, 0.0))
    }

    pub fn bar_alpha(&self, node: NodeId) -> f32 {
        self.1
            .get(&node)
            .copied()
            .filter(|a| a.is_finite())
            .map_or(1.0, |a| a.clamp(0.0, 1.0))
    }
}

const FADE_IN: f64 = 1.0;
const HOLD: f64 = 2.0;
const FADE_OUT: f64 = 3.0;

fn ease_out_cubic(p: f64) -> f64 {
    1.0 - (1.0 - p.clamp(0.0, 1.0)).powi(3)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarFade {
    shown: f64,
    from: f64,
}

impl BarFade {
    pub fn appeared(now: f64) -> BarFade {
        BarFade {
            shown: now,
            from: 1.0,
        }
    }

    fn fading_in(&self, now: f64) -> bool {
        self.from < 1.0 && now - self.shown < FADE_IN
    }

    fn full_at(&self) -> f64 {
        if self.from < 1.0 {
            self.shown + FADE_IN
        } else {
            self.shown
        }
    }

    pub fn alpha(&self, now: f64) -> f32 {
        if self.fading_in(now) {
            let p = (now - self.shown) / FADE_IN;
            return (self.from + (1.0 - self.from) * ease_out_cubic(p)) as f32;
        }
        let out = now - self.full_at() - HOLD;
        if out <= 0.0 {
            1.0
        } else if out >= FADE_OUT {
            0.0
        } else {
            (1.0 - ease_out_cubic(out / FADE_OUT)) as f32
        }
    }

    pub fn show(&mut self, now: f64) {
        if self.fading_in(now) {
            return;
        }
        *self = BarFade {
            shown: now,
            from: f64::from(self.alpha(now)),
        };
    }

    pub fn next_change(&self, now: f64) -> Option<f64> {
        let start = self.full_at() + HOLD;
        if self.fading_in(now) || (now >= start && now < start + FADE_OUT) {
            Some(now)
        } else if now < start {
            Some(start)
        } else {
            None
        }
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

pub(crate) fn clips(s: &ComputedStyle) -> (bool, bool) {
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

#[derive(Clone, Copy)]
struct Extent {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}
impl Extent {
    fn new(r: Rect) -> Self {
        Self {
            left: r.x,
            top: r.y,
            right: r.x + r.width,
            bottom: r.y + r.height,
        }
    }
    fn include(self, b: Self) -> Self {
        Self {
            left: self.left.min(b.left),
            top: self.top.min(b.top),
            right: self.right.max(b.right),
            bottom: self.bottom.max(b.bottom),
        }
    }
    fn mapped(self, m: crate::transform::Matrix) -> Self {
        let mut out = self;
        for x in [self.left, self.right] {
            for y in [self.top, self.bottom] {
                let (x, y) = m.point(x, y);
                out = out.include(Self {
                    left: x,
                    top: y,
                    right: x,
                    bottom: y,
                });
            }
        }
        out
    }
}

pub fn apply(layout: &mut LayoutResult, styles: &StyleResult, offsets: &mut Offsets) {
    let n = layout.boxes.len();
    if layout.shift.len() != n {
        layout.shift = vec![(0.0, 0.0); n];
    }
    let mut inner: Vec<Option<Extent>> = vec![None; n];
    for &node in layout.order.iter().rev() {
        let Some(parent) = layout.containing[node] else {
            continue;
        };
        if layout.pinned(styles, node) {
            continue;
        }
        let Some(b) = layout.get(node) else { continue };
        let (sx, sy) = layout.shift[node];
        let r = Rect {
            x: b.border_box.x - sx,
            y: b.border_box.y - sy,
            ..b.border_box
        };
        let mut extent = Extent::new(r);
        if let Some(child) = inner[node] {
            let (cx, cy) = styles.style(node).map_or((false, false), clips);
            extent = extent.include(child);
            if cx {
                extent.left = r.x;
                extent.right = r.x + r.width;
            }
            if cy {
                extent.top = r.y;
                extent.bottom = r.y + r.height;
            }
        }
        if layout.transformed[node]
            && let Some(s) = styles.style(node)
        {
            let m = s.transform.at(r, s.transform_origin);
            if m.inverse().is_some() {
                extent = extent.mapped(m);
            }
        }
        inner[parent] = Some(inner[parent].map_or(extent, |v| v.include(extent)));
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
        let content = inner[node].map_or((f32::NEG_INFINITY, f32::NEG_INFINITY), |r| {
            (r.right, r.bottom)
        });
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
                bar_alpha: offsets.bar_alpha(node),
            });
        }
    }
    offsets
        .0
        .retain(|node, _| scrollers.iter().any(|s| s.node == *node));
    let mut next = vec![(0.0f32, 0.0f32); n];
    for &node in &layout.order {
        let from = layout.containing[node]
            .filter(|_| !layout.pinned(styles, node))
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
    layout.update_matrices(styles);
}
