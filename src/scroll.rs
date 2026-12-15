use crate::dom::NodeId;
use crate::layout::{LayoutResult, Rect};
use crate::style::cascade::StyleResult;
use crate::style::computed::{ComputedStyle, ScrollbarWidth};
use std::collections::HashMap;
use std::rc::Rc;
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
        Bars::native(self, width).track(vertical)
    }

    pub fn thumb(&self, vertical: bool, width: f32) -> Option<Rect> {
        Bars::native(self, width).thumb(vertical)
    }

    pub fn offset_for_thumb(&self, vertical: bool, width: f32, start: f32) -> Option<f32> {
        Bars::native(self, width).offset_for_thumb(vertical, start)
    }

    pub(crate) fn displayed_alpha(
        &self,
        style: &ComputedStyle,
        hovered: Option<(NodeId, bool)>,
    ) -> f32 {
        if style.scrollbar_parts.is_some() || hovered.is_some_and(|(node, _)| node == self.node) {
            1.
        } else {
            self.bar_alpha
        }
    }

    pub(crate) fn bars(&self, style: &ComputedStyle) -> Option<Bars<'_>> {
        let width = bar_width(style.scrollbar_width)?;
        let Some(parts) = style.scrollbar_parts.as_deref() else {
            return Some(Bars::native(self, width));
        };
        let size = |value: taffy::Dimension| match value.expand() {
            taffy::style::ExpandedDimension::Length(px) if px.is_finite() => px.max(0.),
            _ => width,
        };
        let (width, height) = match &parts.bar {
            Some(s) if !s.visible || s.display == crate::style::computed::BoxDisplay::None => {
                return None;
            }
            Some(s) => (size(s.layout.size.width), size(s.layout.size.height)),
            None => (width, width),
        };
        Some(Bars {
            scroller: self,
            width,
            height,
            track_visible: parts
                .track
                .as_ref()
                .is_none_or(|s| s.visible && s.display != crate::style::computed::BoxDisplay::None),
            draggable: parts
                .hover
                .as_ref()
                .or(parts.thumb.as_ref())
                .is_none_or(|s| s.visible && s.display != crate::style::computed::BoxDisplay::None),
            side: 0.,
            end: 0.,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScrollbarParts {
    pub(crate) bar: Option<Rc<ComputedStyle>>,
    pub(crate) track: Option<Rc<ComputedStyle>>,
    pub(crate) thumb: Option<Rc<ComputedStyle>>,
    pub(crate) hover: Option<Rc<ComputedStyle>>,
}

pub(crate) struct Bars<'a> {
    scroller: &'a Scroller,
    width: f32,
    height: f32,
    pub(crate) track_visible: bool,
    pub(crate) draggable: bool,
    side: f32,
    end: f32,
}

impl<'a> Bars<'a> {
    fn native(scroller: &'a Scroller, width: f32) -> Self {
        Self {
            scroller,
            width,
            height: width,
            draggable: true,
            track_visible: true,
            side: SIDE,
            end: END,
        }
    }

    pub fn track(&self, vertical: bool) -> Option<Rect> {
        let width = if vertical { self.width } else { self.height };
        if width <= 0. || !width.is_finite() || !self.scroller.shows(vertical) {
            return None;
        }
        let p = self.scroller.port;
        let corner = if self.scroller.shows(!vertical) {
            (if vertical { self.height } else { self.width }) + self.side
        } else {
            0.0
        };
        let r = if vertical {
            Rect {
                x: p.x + p.width - self.side - width,
                y: p.y,
                width,
                height: p.height - corner,
            }
        } else {
            Rect {
                x: p.x,
                y: p.y + p.height - self.side - width,
                width: p.width - corner,
                height: width,
            }
        };
        (r.width > 0.0 && r.height > 0.0 && r.x >= p.x && r.y >= p.y).then_some(r)
    }

    fn slot(&self, vertical: bool) -> Option<(Rect, f32, f32)> {
        let t = self.track(vertical)?;
        let (len, view, max, off) = if vertical {
            (
                t.height,
                self.scroller.port.height,
                self.scroller.max.1,
                self.scroller.offset.1,
            )
        } else {
            (
                t.width,
                self.scroller.port.width,
                self.scroller.max.0,
                self.scroller.offset.0,
            )
        };
        let size = (view * len / (view + max))
            .round()
            .clamp(MIN_THUMB.min(len), len);
        let at = (len - size) * (off / max).clamp(0.0, 1.0);
        Some((t, size, at))
    }

    pub fn thumb(&self, vertical: bool) -> Option<Rect> {
        let (t, size, at) = self.slot(vertical)?;
        let drawn = size - 2.0 * self.end;
        if drawn <= 0.0 {
            return None;
        }
        Some(if vertical {
            Rect {
                y: t.y + at + self.end,
                height: drawn,
                ..t
            }
        } else {
            Rect {
                x: t.x + at + self.end,
                width: drawn,
                ..t
            }
        })
    }

    pub fn offset_for_thumb(&self, vertical: bool, start: f32) -> Option<f32> {
        if !self.draggable {
            return None;
        }
        let (t, size, _) = self.slot(vertical)?;
        let (len, origin, max) = if vertical {
            (t.height, t.y, self.scroller.max.1)
        } else {
            (t.width, t.x, self.scroller.max.0)
        };
        let room = len - size;
        (room > 0.0).then(|| ((start - self.end - origin) / room).clamp(0.0, 1.0) * max)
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
    apply_windows(None, layout, styles, offsets)
}

pub(crate) fn apply_windows(
    doc: Option<&crate::dom::Document>,
    layout: &mut LayoutResult,
    styles: &StyleResult,
    offsets: &mut Offsets,
) {
    let n = layout.boxes.len();
    if layout.shift.len() != n {
        layout.shift = vec![(0.0, 0.0); n];
    }
    let mut inner: HashMap<NodeId, Extent> = HashMap::new();
    let mut cached_parent: Option<(NodeId, Extent)> = None;
    for &node in layout.order.iter().rev() {
        if let Some((cp, ce)) = cached_parent
            && cp == node
        {
            inner
                .entry(cp)
                .and_modify(|v| *v = v.include(ce))
                .or_insert(ce);
            cached_parent = None;
        }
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
        if let Some(&child) = inner.get(&node) {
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
        if let Some((cp, ref mut ce)) = cached_parent {
            if cp == parent {
                *ce = ce.include(extent);
                continue;
            }
            inner
                .entry(cp)
                .and_modify(|v| *v = v.include(*ce))
                .or_insert(*ce);
        }
        cached_parent = Some((parent, extent));
    }
    if let Some((cp, ce)) = cached_parent {
        inner
            .entry(cp)
            .and_modify(|v| *v = v.include(ce))
            .or_insert(ce);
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
        let content = inner
            .get(&node)
            .map_or((f32::NEG_INFINITY, f32::NEG_INFINITY), |r| {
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
        let window = doc.and_then(|d| d.virtual_window(node));
        let height = window.filter(|_| axes.1).map_or(max.1, |w| {
            (w.height + f64::from(b.padding[0] + b.padding[2] - port.height)) as f32
        });
        let max = (clean(max.0, f32::MAX), clean(height, f32::MAX));
        let want = offsets.get(node);
        let offset = (clean(want.0, max.0), clean(want.1, max.1));
        if offset != (0.0, 0.0) {
            offsets.0.insert(node, offset);
        } else {
            offsets.0.remove(&node);
        }
        let local = window.map_or(offset.1, |w| {
            (f64::from(offset.1) + w.residual - w.prefix) as f32
        });
        if offset.0 != 0.0 || local != 0.0 {
            applied.insert(node, (offset.0.round(), local.round()));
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
    for &node in &layout.order {
        let from = layout.containing[node]
            .filter(|_| !layout.pinned(styles, node))
            .map_or((0.0, 0.0), |p| {
                let (px, py) = layout.shift[p];
                let (ox, oy) = applied.get(&p).copied().unwrap_or((0.0, 0.0));
                (px - ox, py - oy)
            });
        let old = layout.shift[node];
        if from != old {
            layout.shift[node] = from;
            if let Some(b) = layout.boxes[node].as_mut() {
                b.border_box.x += from.0 - old.0;
                b.border_box.y += from.1 - old.1;
            }
        }
    }
    for s in &mut scrollers {
        let (dx, dy) = layout.shift[s.node];
        s.port.x += dx;
        s.port.y += dy;
    }
    layout.scrollers = scrollers;
    layout.update_matrices(styles);
}

#[derive(Clone, Debug)]
pub(crate) struct Anchor {
    scroller: crate::dom::NodeRef,
    node: crate::dom::NodeRef,
    axes: (bool, bool),
    at: (f32, f32),
    want: (f32, f32),
    chain: Vec<(crate::dom::NodeRef, std::rc::Rc<ComputedStyle>)>,
}

fn in_content(layout: &LayoutResult, s: &Scroller, node: NodeId) -> Option<Rect> {
    let b = layout.get(node)?.border_box;
    Some(Rect {
        x: b.x - s.port.x + s.offset.0.round(),
        y: b.y - s.port.y + s.offset.1.round(),
        ..b
    })
}

fn excluded(s: &ComputedStyle) -> bool {
    !s.overflow_anchor
        || matches!(
            s.layout.position,
            taffy::Position::Absolute | taffy::Position::Fixed
        )
}

struct Pick<'a> {
    doc: &'a crate::dom::Document,
    styles: &'a StyleResult,
    layout: &'a LayoutResult,
    scroller: &'a Scroller,
    view: Rect,
}

impl Pick<'_> {
    fn within(&self, parent: NodeId) -> Option<NodeId> {
        for &child in self.doc.children(parent) {
            if self.styles.style(child).is_some_and(excluded) {
                continue;
            }
            let Some(r) = in_content(self.layout, self.scroller, child) else {
                match self.within(child) {
                    Some(found) => return Some(found),
                    None => continue,
                }
            };
            if r.width <= 0.0 || r.height <= 0.0 {
                continue;
            }
            let v = self.view;
            let inside = r.x >= v.x
                && r.y >= v.y
                && r.x + r.width <= v.x + v.width
                && r.y + r.height <= v.y + v.height;
            if inside {
                return Some(child);
            }
            let touches = r.x < v.x + v.width
                && v.x < r.x + r.width
                && r.y < v.y + v.height
                && v.y < r.y + r.height;
            if touches {
                let nested = self.layout.scrollers.iter().any(|s| s.node == child);
                return Some(
                    (!nested)
                        .then(|| self.within(child))
                        .flatten()
                        .unwrap_or(child),
                );
            }
        }
        None
    }
}

pub(crate) fn anchors(
    doc: &crate::dom::Document,
    styles: &StyleResult,
    layout: &LayoutResult,
    offsets: &Offsets,
) -> Vec<Anchor> {
    let mut out = Vec::new();
    for s in &layout.scrollers {
        if doc.virtual_window(s.node).is_some() {
            continue;
        }
        let Some(style) = styles.style(s.node).filter(|st| st.overflow_anchor) else {
            continue;
        };
        let want = offsets.get(s.node);
        let want = (clean(want.0, s.max.0), clean(want.1, s.max.1));
        let at = (want.0.round(), want.1.round());
        let axes = (s.axes.0 && at.0 > 0.0, s.axes.1 && at.1 > 0.0);
        if !axes.0 && !axes.1 {
            continue;
        }
        let inset = |c: crate::style::computed::Corner, len: f32| c.px + c.percent / 100.0 * len;
        let pad = style.scroll_padding;
        let (top, bottom) = (inset(pad[0], s.port.height), inset(pad[2], s.port.height));
        let (left, right) = (inset(pad[3], s.port.width), inset(pad[1], s.port.width));
        let pick = Pick {
            doc,
            styles,
            layout,
            scroller: s,
            view: Rect {
                x: at.0 + left,
                y: at.1 + top,
                width: (s.port.width - left - right).max(0.0),
                height: (s.port.height - top - bottom).max(0.0),
            },
        };
        let Some(node) = pick.within(s.node) else {
            continue;
        };
        let (Some(r), Some(scroller), Some(handle)) = (
            in_content(layout, s, node),
            doc.handle(s.node),
            doc.handle(node),
        ) else {
            continue;
        };
        let chain = std::iter::successors(Some(node), |n| doc.parent(*n))
            .take_while(|n| *n != s.node)
            .filter_map(|n| {
                let style = styles.styles.get(n)?.as_ref()?.style.clone();
                Some((doc.handle(n)?, style))
            })
            .collect();
        out.push(Anchor {
            scroller,
            node: handle,
            axes,
            at: (r.x, r.y),
            want,
            chain,
        });
    }
    out
}

fn moves(old: &std::rc::Rc<ComputedStyle>, new: &ComputedStyle) -> bool {
    if std::ptr::eq(old.as_ref(), new) {
        return false;
    }
    let (a, b) = (&old.layout, &new.layout);
    a.position != b.position
        || a.inset != b.inset
        || a.margin != b.margin
        || a.padding != b.padding
        || a.size != b.size
        || a.min_size != b.min_size
        || a.max_size != b.max_size
        || old.transform != new.transform
}

pub(crate) fn hold(
    doc: &crate::dom::Document,
    styles: &StyleResult,
    layout: &mut LayoutResult,
    offsets: &mut Offsets,
    anchors: &mut Vec<Anchor>,
) {
    let mut moved = false;
    anchors.retain_mut(|a| {
        let (Some(scroller), Some(node)) = (doc.resolve(a.scroller), doc.resolve(a.node)) else {
            return false;
        };
        let suppressed = a.chain.iter().any(|(h, old)| {
            doc.resolve(*h)
                .and_then(|n| styles.style(n))
                .is_none_or(|new| moves(old, new))
        });
        let Some(s) = layout.scrollers.iter().find(|s| s.node == scroller) else {
            return false;
        };
        let Some(r) = in_content(layout, s, node).filter(|_| !suppressed) else {
            return false;
        };
        let d = (
            if a.axes.0 { r.x - a.at.0 } else { 0.0 },
            if a.axes.1 { r.y - a.at.1 } else { 0.0 },
        );
        a.at = (r.x, r.y);
        if d != (0.0, 0.0) {
            a.want = (a.want.0 + d.0, a.want.1 + d.1);
            let o = offsets.get(scroller);
            let next = (
                if a.axes.0 { a.want.0 } else { o.0 },
                if a.axes.1 { a.want.1 } else { o.1 },
            );
            offsets.0.insert(scroller, next);
            moved = true;
        }
        true
    });
    if moved {
        apply_windows(Some(doc), layout, styles, offsets);
    }
}
