use crate::css::token::{Tok, split_commas, words};
use crate::decoration;
use crate::dom::NodeId;
use crate::layout::{LayoutBox, LayoutResult, Rect, TextMeasure};
use crate::style::cascade::StyleResult;
use crate::style::computed::{BorderStyle, ComputedStyle, Corner};
use crate::style::value::MAX_PX;
use crate::style::value::{Rgba, color_token, length_px};
use crate::text::{GlyphRun, transform_text};
use std::collections::HashMap;
use std::rc::Rc;
use taffy::{Display, Overflow, Position};

const ELLIPSIS: &str = "\u{2026}";

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Radii(pub [f32; 4]);

impl Radii {
    pub fn is_zero(&self) -> bool {
        self.0.iter().all(|r| *r <= 0.0)
    }

    pub fn shrink(&self, top: f32, right: f32, bottom: f32, left: f32) -> Radii {
        let [tl, tr, br, bl] = self.0;
        Radii([
            (tl - top.max(left)).max(0.0),
            (tr - top.max(right)).max(0.0),
            (br - bottom.max(right)).max(0.0),
            (bl - bottom.max(left)).max(0.0),
        ])
    }

    pub fn grow(&self, by: f32) -> Radii {
        Radii(self.0.map(|r| if r > 0.0 { (r + by).max(0.0) } else { r }))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct GradientStop {
    pub color: Rgba,
    pub at: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    SetTransform(crate::transform::Matrix),
    Fill {
        rect: Rect,
        radii: Radii,
        color: Rgba,
    },
    LinearGradient {
        rect: Rect,
        radii: Radii,
        angle_deg: f32,
        stops: Vec<GradientStop>,
    },
    Border {
        rect: Rect,
        radii: Radii,
        widths: [f32; 4],
        colors: [Rgba; 4],
    },
    Shadow {
        rect: Rect,
        radii: Radii,
        blur: f32,
        color: Rgba,
        inset: bool,
        clip: Rect,
        clip_radii: Radii,
    },
    Glyphs {
        x: f32,
        y: f32,
        color: Rgba,
        runs: Vec<GlyphRun>,
    },
    Decoration {
        rect: Rect,
        color: Rgba,
        ink: Option<Box<(f32, f32, Vec<GlyphRun>)>>,
    },
    Text {
        rect: Rect,
        text: String,
        color: Rgba,
        font_size: f32,
        font_weight: f32,
        font_family: Vec<String>,
    },
    PushClip {
        rect: Rect,
        radii: Radii,
    },
    PopClip,
    PushLayer {
        opacity: f32,
    },
    PopLayer,
    Graphic(Box<crate::svg::Drawing>),
}

const SELECTION: Rgba = Rgba::new(0.21, 0.52, 0.89, 0.4);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FieldPaint {
    pub text: String,
    pub placeholder: bool,
    pub caret: Option<usize>,
    pub selection: Option<(usize, usize)>,
    pub scroll: f32,
    pub underline: Option<(usize, usize)>,
    pub caret_dim: f32,
}

pub(crate) fn field_scroll(scroll: f32, caret_x: Option<f32>, full: f32, width: f32) -> f32 {
    let mut scroll = if scroll.is_finite() { scroll } else { 0.0 };
    if let Some(cx) = caret_x {
        if cx - scroll > width - 1.0 {
            scroll = cx - width + 1.0;
        }
        if cx - scroll < 0.0 {
            scroll = cx;
        }
    }
    let full = if full.is_finite() { full } else { 0.0 };
    scroll.clamp(0.0, (full + 1.0 - width).max(0.0))
}

pub(crate) fn field_line(content: Rect, s: &ComputedStyle) -> (f32, f32) {
    let line = s.line_height_px().min(MAX_PX);
    (content.y + (content.height - line) / 2.0, line)
}

#[derive(Debug, Default)]
pub struct DisplayList {
    pub items: Vec<Item>,
    pub hits: Vec<Hit>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClipShape {
    pub matrix: crate::transform::Matrix,
    pub rect: Rect,
    pub radii: Radii,
}

pub type Clips = Rc<[ClipShape]>;

#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub matrix: crate::transform::Matrix,
    pub node: NodeId,
    pub rect: Rect,
    pub radii: Radii,
    pub clip: Clips,
}

impl DisplayList {
    pub fn hit_test(&self, x: f32, y: f32) -> Option<NodeId> {
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        self.hits
            .iter()
            .rev()
            .find(|h| {
                h.matrix.inverse().is_some_and(|m| {
                    let (x, y) = m.point(x, y);
                    inside_rounded(h.rect, h.radii, x, y)
                }) && h.clip.iter().all(|c| {
                    c.matrix.inverse().is_some_and(|m| {
                        let (x, y) = m.point(x, y);
                        inside_rounded(c.rect, c.radii, x, y)
                    })
                })
            })
            .map(|h| h.node)
    }
}

pub fn inside_rounded(rect: Rect, radii: Radii, x: f32, y: f32) -> bool {
    rect.width > 0.0
        && rect.height > 0.0
        && rounded_distance(rect.x, rect.y, rect.width, rect.height, radii.0, x, y) <= 0.0
}

pub fn rounded_distance(x0: f32, y0: f32, w: f32, h: f32, r: [f32; 4], px: f32, py: f32) -> f32 {
    let (hx, hy) = (w / 2.0, h / 2.0);
    let (dx, dy) = (px - (x0 + hx), py - (y0 + hy));
    if r.iter().all(|v| *v <= hx.min(hy)) {
        let k = match (dx >= 0.0, dy >= 0.0) {
            (false, false) => r[0],
            (true, false) => r[1],
            (true, true) => r[2],
            (false, true) => r[3],
        }
        .min(hx.max(0.0))
        .min(hy.max(0.0));
        let qx = dx.abs() - hx + k;
        let qy = dy.abs() - hy + k;
        let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
        let inside = qx.max(qy).min(0.0);
        return outside + inside - k;
    }
    let (x1, y1) = (x0 + w, y0 + h);
    let ox = (x0 - px).max(px - x1);
    let oy = (y0 - py).max(py - y1);
    let mut d = if ox > 0.0 && oy > 0.0 {
        (ox * ox + oy * oy).sqrt()
    } else {
        ox.max(oy)
    };
    let corners = [
        (x0 + r[0], y0 + r[0], r[0], px < x0 + r[0] && py < y0 + r[0]),
        (x1 - r[1], y0 + r[1], r[1], px > x1 - r[1] && py < y0 + r[1]),
        (x1 - r[2], y1 - r[2], r[2], px > x1 - r[2] && py > y1 - r[2]),
        (x0 + r[3], y1 - r[3], r[3], px < x0 + r[3] && py > y1 - r[3]),
    ];
    for (cx, cy, k, near) in corners {
        if k > 0.0 && near {
            let (ex, ey) = (px - cx, py - cy);
            d = d.max((ex * ex + ey * ey).sqrt() - k);
        }
    }
    d
}

pub fn resolve_radii(corners: &[Corner; 4], rect: Rect) -> Radii {
    let r = corners.map(|c| c.px + c.percent / 100.0 * rect.width.min(rect.height));
    let [tl, tr, br, bl] = r;
    let mut f = 1.0f32;
    for (sum, side) in [
        (tl + tr, rect.width),
        (bl + br, rect.width),
        (tl + bl, rect.height),
        (tr + br, rect.height),
    ] {
        if sum > side && sum > 0.0 {
            f = f.min(side / sum);
        }
    }
    Radii(r.map(|v| (v * f).max(0.0)))
}

pub(crate) fn is_valid_linear_gradient(toks: &[Tok]) -> bool {
    parse_linear_gradient(
        toks,
        Rgba::BLACK,
        Rect {
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 100.0,
        },
    )
    .is_some()
}

fn parse_linear_gradient(
    toks: &[Tok],
    current: Rgba,
    rect: Rect,
) -> Option<(f32, Vec<GradientStop>)> {
    let (name, args) = match words(toks).as_slice() {
        [Tok::Func(n, a)] => (n.clone(), a.clone()),
        _ => return None,
    };
    if name != "linear-gradient" {
        return None;
    }
    let mut parts = split_commas(&args);
    if parts.is_empty() {
        return None;
    }
    let mut angle = 180.0;
    let first = words(&parts[0]).into_iter().cloned().collect::<Vec<_>>();
    let direction = match first.as_slice() {
        [Tok::Dim(v, u)] if u == "deg" => Some(*v),
        [Tok::Dim(v, u)] if u == "turn" => Some(v * 360.0),
        [Tok::Ident(to), rest @ ..] if to == "to" && !rest.is_empty() => {
            let names: Vec<&str> = rest
                .iter()
                .filter_map(|t| {
                    if let Tok::Ident(i) = t {
                        Some(i.as_str())
                    } else {
                        None
                    }
                })
                .collect();
            if names.len() != rest.len() {
                return None;
            }
            let has = |n: &str| names.contains(&n);
            let (dx, dy): (f32, f32) = (
                if has("right") {
                    1.0
                } else if has("left") {
                    -1.0
                } else {
                    0.0
                },
                if has("bottom") {
                    1.0
                } else if has("top") {
                    -1.0
                } else {
                    0.0
                },
            );
            Some(if dx != 0.0 && dy != 0.0 {
                (dx * rect.height).atan2(-dy * rect.width).to_degrees()
            } else {
                dx.atan2(-dy).to_degrees()
            })
        }
        _ => None,
    };
    if let Some(a) = direction {
        angle = a;
        parts.remove(0);
    }
    if parts.len() < 2 {
        return None;
    }
    let length = {
        let rad = angle.to_radians();
        (rect.width * rad.sin()).abs() + (rect.height * rad.cos()).abs()
    };
    let mut stops: Vec<(Rgba, Option<f32>)> = Vec::new();
    for p in &parts {
        let w = words(p);
        let (color, positions): (&Tok, Vec<&Tok>) = match w.as_slice() {
            [c, rest @ ..] if rest.len() <= 2 => (*c, rest.to_vec()),
            _ => return None,
        };
        let color = color_token(color, current)?;
        if positions.is_empty() {
            stops.push((color, None));
        }
        for pos in positions {
            let at = match pos {
                Tok::Percent(v) => v / 100.0,
                other => length_px(other)? / length.max(1e-3),
            };
            stops.push((color, Some(at)));
        }
    }
    let n = stops.len();
    if stops[0].1.is_none() {
        stops[0].1 = Some(0.0);
    }
    if stops[n - 1].1.is_none() {
        stops[n - 1].1 = Some(1.0);
    }
    let mut last = 0.0f32;
    for s in stops.iter_mut() {
        if let Some(v) = s.1.as_mut() {
            *v = v.max(last);
            last = *v;
        }
    }
    let mut i = 0;
    while i < n {
        if stops[i].1.is_none() {
            let start = i - 1;
            let mut end = i;
            while stops[end].1.is_none() {
                end += 1;
            }
            let (a, b) = (stops[start].1.unwrap_or(0.0), stops[end].1.unwrap_or(1.0));
            for (k, s) in stops[start + 1..end].iter_mut().enumerate() {
                s.1 = Some(a + (b - a) * (k + 1) as f32 / (end - start) as f32);
            }
            i = end;
        }
        i += 1;
    }
    Some((
        angle,
        stops
            .into_iter()
            .map(|(color, at)| GradientStop {
                color,
                at: at.unwrap_or(0.0),
            })
            .collect(),
    ))
}

struct Painter<'a> {
    styles: &'a StyleResult,
    layout: &'a LayoutResult,
    measure: &'a mut dyn TextMeasure,
    fields: &'a HashMap<NodeId, FieldPaint>,
    field_scrolls: Vec<(NodeId, f32)>,
    out: DisplayList,
    matrix: crate::transform::Matrix,
    clips: Vec<ClipShape>,
    clip_snapshot: Option<Clips>,
    clip_starts: Vec<(usize, crate::transform::Matrix)>,
}

struct Deferred {
    z: i32,
    order: usize,
    node: NodeId,
    context: bool,
    clips: Clips,
    abs_clips: Clips,
}

fn is_positioned(s: &ComputedStyle) -> bool {
    s.layout.position != Position::Static
}

fn lays_out_items(s: &ComputedStyle) -> bool {
    matches!(s.layout.display, Display::Flex | Display::Grid)
}

fn z_of(s: &ComputedStyle, parent: &ComputedStyle) -> Option<i32> {
    if is_positioned(s) || lays_out_items(parent) {
        s.z_index
    } else {
        None
    }
}

fn makes_context(s: &ComputedStyle, parent: &ComputedStyle) -> bool {
    z_of(s, parent).is_some() || s.opacity < 1.0 || s.layout.position == Position::Fixed
}

fn hides(o: Overflow) -> bool {
    matches!(o, Overflow::Hidden | Overflow::Scroll)
}

fn overflow_clip(b: &LayoutBox, s: &ComputedStyle, layout: &LayoutResult) -> Option<ClipShape> {
    let (x, y) = (s.layout.overflow.x, s.layout.overflow.y);
    let clip_x = x != Overflow::Visible || hides(y);
    let clip_y = y != Overflow::Visible || hides(x);
    if b.node == layout.root || !(clip_x || clip_y) {
        return None;
    }
    let mut rect = b.padding_box();
    if !clip_x {
        rect.x = -MAX_PX;
        rect.width = 2.0 * MAX_PX;
    }
    if !clip_y {
        rect.y = -MAX_PX;
        rect.height = 2.0 * MAX_PX;
    }
    let w = s.used_border_widths();
    let radii = if clip_x && clip_y {
        resolve_radii(&s.radii, b.border_box).shrink(w[0], w[1], w[2], w[3])
    } else {
        Radii::default()
    };
    Some(ClipShape {
        rect,
        radii,
        matrix: layout.matrix(b.node),
    })
}

fn with_clip(clips: &Clips, own: Option<ClipShape>) -> Clips {
    match own {
        Some(c) => clips.iter().copied().chain(std::iter::once(c)).collect(),
        None => clips.clone(),
    }
}

impl<'a> Painter<'a> {
    fn record_hit(&mut self, node: NodeId, b: &LayoutBox, s: &ComputedStyle) {
        if s.visible && s.pointer_events {
            let clip = match &self.clip_snapshot {
                Some(c) => c.clone(),
                None => {
                    let c: Clips = self.clips.as_slice().into();
                    self.clip_snapshot = Some(c.clone());
                    c
                }
            };
            self.out.hits.push(Hit {
                matrix: self.matrix,
                node: self.styles.real(node),
                rect: b.border_box,
                radii: resolve_radii(&s.radii, b.border_box),
                clip,
            });
        }
    }

    fn record_text_hit(&mut self, parent: NodeId, text: &LayoutBox, s: &ComputedStyle) {
        if s.visible && s.pointer_events {
            let rect = text.border_box;
            let saved = self.out.hits.len();
            self.record_hit(parent, text, s);
            if let Some(h) = self.out.hits.get_mut(saved) {
                h.rect = rect;
                h.radii = Radii::default();
            }
        }
    }

    fn push_clip(&mut self, shape: ClipShape) {
        self.clip_starts.push((self.out.items.len(), self.matrix));
        if shape.matrix != self.matrix {
            self.out.items.push(Item::SetTransform(shape.matrix));
        }
        self.out.items.push(Item::PushClip {
            rect: shape.rect,
            radii: shape.radii,
        });
        if shape.matrix != self.matrix {
            self.out.items.push(Item::SetTransform(self.matrix));
        }
        self.clips.push(shape);
        self.clip_snapshot = None;
    }

    fn pop_clip(&mut self) {
        let empty = self.clip_starts.pop().filter(|(start, matrix)| {
            *matrix == self.matrix
                && self.out.items[*start..].iter().all(|i| {
                    matches!(
                        i,
                        Item::SetTransform(_) | Item::PushClip { .. } | Item::PopClip
                    )
                })
        });
        match empty {
            Some((start, _)) => self.out.items.truncate(start),
            None => self.out.items.push(Item::PopClip),
        }
        self.clips.pop();
        self.clip_snapshot = None;
    }

    fn within(&mut self, clips: &Clips, f: impl FnOnce(&mut Self)) {
        let saved = std::mem::take(&mut self.clips);
        self.clip_snapshot = None;
        for c in clips.iter() {
            self.push_clip(*c);
        }
        f(self);
        for _ in clips.iter() {
            self.pop_clip();
        }
        self.clips = saved;
        self.clip_snapshot = None;
    }

    fn fixed_clips(&self, mut n: NodeId) -> Clips {
        let mut chain = Vec::new();
        loop {
            if let (Some(b), Some(s)) = (self.layout.get(n), self.styles.style(n))
                && let Some(c) = overflow_clip(b, s, self.layout)
            {
                chain.push(c);
            }
            if self.layout.pinned(self.styles, n) {
                break;
            }
            let Some(p) = self.layout.containing_block(n) else {
                break;
            };
            n = p;
        }
        chain.reverse();
        chain.into()
    }
    fn skipped_culled(&self, b: &LayoutBox, s: &ComputedStyle, clips: &[ClipShape]) -> bool {
        if self.matrix != crate::transform::Matrix::ID
            || clips.is_empty()
            || !b.children.is_empty()
            || !s.background_image.is_empty()
            || self.layout.transformed[b.node]
            || !self.layout.skipped.contains_key(&b.node)
        {
            return false;
        }
        let r = b.border_box;
        let mut x0 = r.x;
        let mut y0 = r.y;
        let mut x1 = r.x + r.width;
        let mut y1 = r.y + r.height;
        for sh in &s.box_shadow {
            if sh.inset {
                continue;
            }
            let pad = sh.spread + sh.blur.max(0.0) * 3.0 + 2.0;
            x0 = x0.min(r.x + sh.x - pad);
            y0 = y0.min(r.y + sh.y - pad);
            x1 = x1.max(r.x + sh.x + r.width + pad);
            y1 = y1.max(r.y + sh.y + r.height + pad);
        }
        if s.outline_style.draws() && s.outline_width > 0.0 {
            let grow = (s.outline_offset + s.outline_width).max(0.0) + 1.0;
            x0 -= grow;
            y0 -= grow;
            x1 += grow;
            y1 += grow;
        }
        x0 -= 1.0;
        y0 -= 1.0;
        x1 += 1.0;
        y1 += 1.0;
        if !(x0.is_finite() && y0.is_finite() && x1.is_finite() && y1.is_finite()) {
            return false;
        }
        clips.iter().any(|c| {
            c.matrix == crate::transform::Matrix::ID
                && (c.rect.width <= 0.0
                    || c.rect.height <= 0.0
                    || x1 <= c.rect.x
                    || x0 >= c.rect.x + c.rect.width
                    || y1 <= c.rect.y
                    || y0 >= c.rect.y + c.rect.height)
        })
    }

    fn collect(&self, node: NodeId, content: &Clips, abs: &Clips, out: &mut Vec<Deferred>) {
        let (Some(b), Some(parent)) = (self.layout.get(node), self.styles.style(node)) else {
            return;
        };
        for &child in &b.children {
            let (Some(cb), Some(cs)) = (self.layout.get(child), self.styles.style(child)) else {
                continue;
            };
            if cb.text.is_some() {
                continue;
            }
            let clips_slice: Option<&[ClipShape]> = match cs.layout.position {
                Position::Absolute => Some(abs),
                Position::Fixed => None,
                _ => Some(content),
            };
            if let Some(cs_clips) = clips_slice
                && self.skipped_culled(cb, cs, cs_clips)
            {
                continue;
            }
            let clips = match cs.layout.position {
                Position::Absolute => abs.clone(),
                Position::Fixed => self
                    .layout
                    .containing_block(child)
                    .filter(|p| self.layout.transformed[*p])
                    .map_or_else(|| Clips::from([]), |p| self.fixed_clips(p)),
                _ => content.clone(),
            };
            if clips_slice.is_none() && self.skipped_culled(cb, cs, &clips) {
                continue;
            }
            let inner = with_clip(&clips, overflow_clip(cb, cs, self.layout));
            let inner_abs = if self.layout.transformed[child] || is_positioned(cs) {
                inner.clone()
            } else {
                abs.clone()
            };
            let context = self.layout.transformed[child] || makes_context(cs, parent);
            if context || is_positioned(cs) {
                out.push(Deferred {
                    z: if context {
                        z_of(cs, parent).unwrap_or(0)
                    } else {
                        0
                    },
                    order: out.len(),
                    node: child,
                    context,
                    clips,
                    abs_clips: inner_abs.clone(),
                });
            }
            if !context {
                self.collect(child, &inner, &inner_abs, out);
            }
        }
    }

    fn paint_box_decorations(&mut self, b: &LayoutBox, s: &ComputedStyle) {
        let rect = b.border_box;
        let radii = resolve_radii(&s.radii, rect);
        for sh in s.box_shadow.iter().rev().filter(|sh| !sh.inset) {
            let color = sh.color.unwrap_or(s.color);
            if color.is_transparent() {
                continue;
            }
            let r = Rect {
                x: rect.x + sh.x - sh.spread,
                y: rect.y + sh.y - sh.spread,
                width: (rect.width + 2.0 * sh.spread).max(0.0),
                height: (rect.height + 2.0 * sh.spread).max(0.0),
            };
            self.out.items.push(Item::Shadow {
                rect: r,
                radii: radii.grow(sh.spread),
                blur: sh.blur,
                color,
                inset: false,
                clip: rect,
                clip_radii: radii,
            });
        }
        if !s.background_color.is_transparent() {
            self.out.items.push(Item::Fill {
                rect,
                radii,
                color: s.background_color,
            });
        }
        if !s.background_image.is_empty() {
            match parse_linear_gradient(&s.background_image, s.color, rect) {
                Some((angle_deg, stops)) => self.out.items.push(Item::LinearGradient {
                    rect,
                    radii,
                    angle_deg,
                    stops,
                }),
                None => self.out.warnings.push(format!(
                    "background-image not painted: {}",
                    crate::css::token::serialize(&s.background_image)
                )),
            }
        }
        let pad = b.padding_box();
        let w = s.used_border_widths();
        let inner_radii = radii.shrink(w[0], w[1], w[2], w[3]);
        for sh in s.box_shadow.iter().rev().filter(|sh| sh.inset) {
            let color = sh.color.unwrap_or(s.color);
            if color.is_transparent() {
                continue;
            }
            let r = Rect {
                x: pad.x + sh.x + sh.spread,
                y: pad.y + sh.y + sh.spread,
                width: (pad.width - 2.0 * sh.spread).max(0.0),
                height: (pad.height - 2.0 * sh.spread).max(0.0),
            };
            self.out.items.push(Item::Shadow {
                rect: r,
                radii: inner_radii.grow(-sh.spread),
                blur: sh.blur,
                color,
                inset: true,
                clip: pad,
                clip_radii: inner_radii,
            });
        }
        if w.iter().any(|v| *v > 0.0) {
            for (i, st) in s.border_styles.iter().enumerate() {
                if !matches!(
                    st,
                    BorderStyle::None | BorderStyle::Hidden | BorderStyle::Solid
                ) && w[i] > 0.0
                {
                    self.out
                        .warnings
                        .push(format!("border style {st:?} painted as solid"));
                }
            }
            self.out.items.push(Item::Border {
                rect,
                radii,
                widths: w,
                colors: std::array::from_fn(|i| s.border_color(i)),
            });
        }
    }

    fn paint_end(&mut self, b: &LayoutBox, s: &ComputedStyle) {
        self.paint_scrollbars(b, s);
        self.paint_outline(b, s);
    }

    fn paint_scrollbars(&mut self, b: &LayoutBox, s: &ComputedStyle) {
        let Some(width) = crate::scroll::bar_width(s.scrollbar_width) else {
            return;
        };
        let Some(sc) = self.layout.scrollers.iter().find(|sc| sc.node == b.node) else {
            return;
        };
        let alpha = sc.bar_alpha;
        let fade = |c: Rgba| c.with_alpha(c.a * alpha);
        let (thumb, track) = match s.scrollbar_color {
            Some((thumb, track)) => (thumb.unwrap_or(s.color), track.unwrap_or(s.color)),
            None => (s.color.with_alpha(s.color.a * 0.4), Rgba::TRANSPARENT),
        };
        let (thumb, track) = (fade(thumb), fade(track));
        let edge = fade(if self.styles.dark {
            Rgba::new(0.0, 0.0, 0.0, 0.2)
        } else {
            Rgba::new(1.0, 1.0, 1.0, 0.4)
        });
        let inset = crate::scroll::edge();
        for vertical in [true, false] {
            if !track.is_transparent()
                && let Some(rect) = sc.track(vertical, width)
            {
                self.out.items.push(Item::Fill {
                    rect,
                    radii: Radii([width / 2.0; 4]),
                    color: track,
                });
            }
            if thumb.is_transparent() {
                continue;
            }
            let Some(rect) = sc.thumb(vertical, width) else {
                continue;
            };
            self.out.items.push(Item::Fill {
                rect,
                radii: Radii([width / 2.0; 4]),
                color: edge,
            });
            let core = Rect {
                x: rect.x + inset,
                y: rect.y + inset,
                width: (rect.width - 2.0 * inset).max(0.0),
                height: (rect.height - 2.0 * inset).max(0.0),
            };
            self.out.items.push(Item::Fill {
                rect: core,
                radii: Radii([width / 2.0 - inset; 4]),
                color: thumb,
            });
        }
    }

    fn paint_outline(&mut self, b: &LayoutBox, s: &ComputedStyle) {
        if !s.outline_style.draws() || s.outline_width <= 0.0 {
            return;
        }
        let grow = s.outline_offset + s.outline_width;
        let rect = Rect {
            x: b.border_box.x - grow,
            y: b.border_box.y - grow,
            width: b.border_box.width + 2.0 * grow,
            height: b.border_box.height + 2.0 * grow,
        };
        let radii = resolve_radii(&s.radii, b.border_box).grow(grow);
        let color = s.outline_color.unwrap_or(s.color);
        self.out.items.push(Item::Border {
            rect,
            radii,
            widths: [s.outline_width; 4],
            colors: [color; 4],
        });
    }

    fn paint_text(&mut self, b: &LayoutBox, s: &ComputedStyle) {
        if let Some(text) = &b.text
            && s.visible
            && !s.color.is_transparent()
        {
            let shaped = match self.layout.flow_runs.get(&b.node) {
                Some(runs) => Some((
                    runs.clone(),
                    b.border_box.x + b.border_box.width,
                    self.layout
                        .fragments
                        .get(&b.node)
                        .cloned()
                        .unwrap_or_default(),
                )),
                None => {
                    let width = self
                        .layout
                        .exact_content_width(b.node)
                        .unwrap_or(b.border_box.width);
                    self.measure
                        .shape(text, s, width)
                        .map(|shaped| (shaped.runs, b.border_box.x + shaped.width, shaped.lines))
                }
            };
            if let Some((mut runs, end, lines)) = shaped {
                let mut right = None;
                if let Some(limit) = self.ellipsis_limit(b.node, end) {
                    runs = self.ellipsize(runs, s, b.border_box.x, end, limit);
                    right = Some(limit);
                }
                let origin = (
                    b.border_box.x,
                    b.border_box.y + self.layout.exact_offset_y(b.node),
                );
                let lines = decoration::Lines {
                    origin,
                    runs: &runs,
                    lines: &lines,
                    right,
                };
                let (under, through) = decoration::items(s, &lines);
                self.out.items.extend(under);
                self.out.items.push(Item::Glyphs {
                    x: origin.0,
                    y: origin.1,
                    color: s.color,
                    runs,
                });
                self.out.items.extend(through);
                return;
            }
            self.out.items.push(Item::Text {
                rect: b.border_box,
                text: transform_text(text, s.text_transform),
                color: s.color,
                font_size: s.font_size,
                font_weight: s.font_weight,
                font_family: s.font_family.clone(),
            });
        }
    }

    fn ellipsis_limit(&self, text: NodeId, end: f32) -> Option<f32> {
        let container = self.layout.containing_block(text)?;
        let style = self.styles.style(container)?;
        if !style.text_overflow_ellipsis || style.layout.overflow.x == Overflow::Visible {
            return None;
        }
        let content = self.layout.get(container)?.content_box();
        let width = self
            .layout
            .exact_content_width(container)
            .unwrap_or(content.width);
        let right = content.x + width;
        (end > right + 0.01).then_some(right)
    }

    fn ellipsize(
        &mut self,
        runs: Vec<GlyphRun>,
        s: &ComputedStyle,
        x: f32,
        end: f32,
        limit: f32,
    ) -> Vec<GlyphRun> {
        let Some(dots) = self.measure.shape(ELLIPSIS, s, f32::INFINITY) else {
            return runs;
        };
        let Some(baseline) = runs.iter().find_map(|r| r.glyphs.first()).map(|g| g.y) else {
            return runs;
        };
        let starts: Vec<f32> = runs
            .iter()
            .flat_map(|r| r.glyphs.iter().map(|g| x + g.x))
            .collect();
        let room = limit - dots.width + 0.01;
        let mut keep = 0;
        let mut edge = x;
        for i in 0..starts.len() {
            let right = starts.get(i + 1).copied().unwrap_or(end);
            if right > room {
                break;
            }
            keep = i + 1;
            edge = right;
        }
        let mut out = Vec::new();
        let mut left = keep;
        for mut run in runs {
            if left == 0 {
                break;
            }
            let n = run.glyphs.len().min(left);
            run.glyphs.truncate(n);
            left -= n;
            out.push(run);
        }
        let dot_baseline = dots
            .runs
            .iter()
            .find_map(|r| r.glyphs.first())
            .map_or(0.0, |g| g.y);
        for mut run in dots.runs {
            for g in &mut run.glyphs {
                g.x += edge - x;
                g.y += baseline - dot_baseline;
            }
            out.push(run);
        }
        out
    }

    fn paint_icon(&mut self, b: &LayoutBox, s: &ComputedStyle) {
        let Some(graphic) = self.layout.graphics.get(&b.node) else {
            return;
        };
        if !s.visible {
            return;
        }
        let content = b.content_box();
        let Some(drawing) = crate::svg::resolve(graphic, s, content) else {
            return;
        };
        if drawing
            .paints
            .iter()
            .all(|p| p.fill.is_none() && p.stroke.is_none())
        {
            return;
        }
        let clip =
            s.layout.overflow.x != Overflow::Visible || s.layout.overflow.y != Overflow::Visible;
        if clip {
            self.push_clip(ClipShape {
                matrix: self.matrix,
                rect: content,
                radii: Radii::default(),
            });
        }
        self.out.items.push(Item::Graphic(Box::new(drawing)));
        if clip {
            self.pop_clip();
        }
    }

    fn paint_field(&mut self, b: &LayoutBox, s: &ComputedStyle) {
        let Some(f) = self.fields.get(&b.node) else {
            return;
        };
        let content = b.content_box();
        if !s.visible || content.width <= 0.0 || content.height <= 0.0 {
            return;
        }
        let shown: &str = if f.placeholder { "" } else { &f.text };
        let mut at: Vec<usize> = f.caret.into_iter().collect();
        let base = at.len();
        if let Some((a, z)) = f.selection {
            at.extend([a, z]);
        }
        let under = at.len();
        if let Some((a, z)) = f.underline {
            at.extend([a, z]);
        }
        let xs = self.measure.caret_xs(shown, s, &at);
        let x_of = |i: usize| xs.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        let full = self.measure.measure(shown, s, None).0;
        let full = if full.is_finite() { full } else { 0.0 };
        let scroll = field_scroll(f.scroll, f.caret.map(|_| x_of(0)), full, content.width);
        self.field_scrolls.push((b.node, scroll));
        let (top, line) = field_line(content, s);
        let left = content.x - scroll;
        self.push_clip(ClipShape {
            matrix: self.matrix,
            rect: content,
            radii: Radii::default(),
        });
        if f.selection.is_some() {
            let (x0, x1) = (x_of(base), x_of(base + 1));
            if x0 != x1 {
                self.out.items.push(Item::Fill {
                    rect: Rect {
                        x: left + x0.min(x1),
                        y: top,
                        width: (x1 - x0).abs(),
                        height: line,
                    },
                    radii: Radii::default(),
                    color: SELECTION,
                });
            }
        }
        if !f.text.is_empty() {
            let color = if f.placeholder {
                s.color.with_alpha(s.color.a * 0.54)
            } else {
                s.color
            };
            if !color.is_transparent() {
                match self.measure.shape(&f.text, s, f32::INFINITY) {
                    Some(shaped) => self.out.items.push(Item::Glyphs {
                        x: left,
                        y: content.y + (content.height - shaped.height) / 2.0,
                        color,
                        runs: shaped.runs,
                    }),
                    None => self.out.items.push(Item::Text {
                        rect: Rect {
                            x: left,
                            y: top,
                            width: full.max(content.width),
                            height: line,
                        },
                        text: f.text.clone(),
                        color,
                        font_size: s.font_size,
                        font_weight: s.font_weight,
                        font_family: s.font_family.clone(),
                    }),
                }
            }
        }
        if f.underline.is_some() && !s.color.is_transparent() {
            let (x0, x1) = (x_of(under), x_of(under + 1));
            let thickness = (s.font_size / 16.0).clamp(1.0, 4.0);
            self.out.items.push(Item::Fill {
                rect: Rect {
                    x: left + x0.min(x1),
                    y: top + (line + s.font_size.min(line)) / 2.0 - thickness,
                    width: (x1 - x0).abs(),
                    height: thickness,
                },
                radii: Radii::default(),
                color: s.color,
            });
        }
        if f.caret.is_some() {
            let color = s.caret_color.unwrap_or(s.color);
            let dim = if f.caret_dim.is_finite() {
                f.caret_dim.clamp(0.0, 1.0)
            } else {
                0.0
            };
            let color = color.with_alpha(color.a * (1.0 - dim));
            if !color.is_transparent() {
                self.out.items.push(Item::Fill {
                    rect: Rect {
                        x: left + x_of(0),
                        y: top,
                        width: 1.0,
                        height: line,
                    },
                    radii: Radii::default(),
                    color,
                });
            }
        }
        self.pop_clip();
    }

    fn paint_context(&mut self, node: NodeId, clips: Clips, abs: Clips) {
        let (Some(b), Some(s)) = (self.layout.get(node), self.styles.style(node)) else {
            return;
        };
        let previous = self.matrix;
        self.matrix = self.layout.matrix(node);
        if self.matrix != previous {
            self.out.items.push(Item::SetTransform(self.matrix));
        }
        let layer = s.opacity < 1.0;
        let layer_start = self.out.items.len();
        if layer {
            self.out.items.push(Item::PushLayer { opacity: s.opacity });
        }
        self.within(&clips, |p| {
            if s.visible {
                p.paint_box_decorations(b, s);
            }
            p.record_hit(node, b, s);
        });
        let inner = with_clip(&clips, overflow_clip(b, s, self.layout));
        let inner_abs = if self.layout.transformed[node] || is_positioned(s) {
            inner.clone()
        } else {
            abs
        };
        let mut deferred = Vec::new();
        self.collect(node, &inner, &inner_abs, &mut deferred);
        deferred.sort_by_key(|d| (d.z, d.order));
        let split = deferred.partition_point(|d| d.z < 0);
        let rest = deferred.split_off(split);
        for d in deferred {
            self.paint_deferred(d);
        }
        self.within(&clips, |p| p.paint_flow(b, s));
        for d in rest {
            self.paint_deferred(d);
        }
        if s.visible {
            self.within(&clips, |p| p.paint_end(b, s));
        }
        if layer {
            let drew_anything = s.opacity > 0.0
                && self.out.items[layer_start + 1..].iter().any(|item| {
                    !matches!(
                        item,
                        Item::PushClip { .. } | Item::PopClip | Item::SetTransform(_)
                    )
                });
            if drew_anything {
                self.out.items.push(Item::PopLayer);
            } else {
                self.out.items.truncate(layer_start);
            }
        }
        if self.matrix != previous {
            self.out.items.push(Item::SetTransform(previous));
            self.matrix = previous;
        }
    }

    fn paint_deferred(&mut self, d: Deferred) {
        if d.context {
            self.paint_context(d.node, d.clips, d.abs_clips);
            return;
        }
        let (Some(b), Some(s)) = (self.layout.get(d.node), self.styles.style(d.node)) else {
            return;
        };
        self.within(&d.clips, |p| {
            if s.visible {
                p.paint_box_decorations(b, s);
            }
            p.record_hit(d.node, b, s);
            p.paint_flow(b, s);
            if s.visible {
                p.paint_end(b, s);
            }
        });
    }

    fn paint_flow(&mut self, b: &LayoutBox, s: &ComputedStyle) {
        if lays_out_items(s) {
            self.paint_items(b, s);
        } else {
            self.flow_backgrounds(b, s);
            self.flow_content(b, s);
        }
    }

    fn paint_items(&mut self, b: &LayoutBox, s: &ComputedStyle) {
        self.paint_field(b, s);
        self.paint_icon(b, s);
        let own = overflow_clip(b, s, self.layout);
        if let Some(c) = own {
            self.push_clip(c);
        }
        for &child in &b.children {
            let (Some(cb), Some(cs)) = (self.layout.get(child), self.styles.style(child)) else {
                continue;
            };
            if cb.text.is_some() {
                if self.styles.pseudo(cb.node).is_some() {
                    if cs.visible {
                        self.paint_box_decorations(cb, cs);
                    }
                    self.record_hit(cb.node, cb, cs);
                } else {
                    self.record_text_hit(b.node, cb, cs);
                }
                self.paint_text(cb, cs);
                continue;
            }
            if self.layout.transformed[cb.node]
                || makes_context(cs, s)
                || is_positioned(cs)
                || self.skipped_culled(cb, cs, &self.clips)
            {
                continue;
            }
            if cs.visible {
                self.paint_box_decorations(cb, cs);
            }
            self.record_hit(cb.node, cb, cs);
            self.paint_flow(cb, cs);
            if cs.visible {
                self.paint_end(cb, cs);
            }
        }
        if own.is_some() {
            self.pop_clip();
        }
    }

    fn flow_backgrounds(&mut self, b: &LayoutBox, s: &ComputedStyle) {
        let own = overflow_clip(b, s, self.layout);
        if let Some(c) = own {
            self.push_clip(c);
        }
        for &child in &b.children {
            let (Some(cb), Some(cs)) = (self.layout.get(child), self.styles.style(child)) else {
                continue;
            };
            if cb.text.is_some()
                || self.layout.transformed[cb.node]
                || makes_context(cs, s)
                || is_positioned(cs)
                || self.skipped_culled(cb, cs, &self.clips)
            {
                continue;
            }
            if cs.visible {
                self.paint_box_decorations(cb, cs);
            }
            self.record_hit(cb.node, cb, cs);
            if !lays_out_items(cs) {
                self.flow_backgrounds(cb, cs);
            }
        }
        if own.is_some() {
            self.pop_clip();
        }
    }

    fn flow_content(&mut self, b: &LayoutBox, s: &ComputedStyle) {
        self.paint_field(b, s);
        self.paint_icon(b, s);
        let own = overflow_clip(b, s, self.layout);
        if let Some(c) = own {
            self.push_clip(c);
        }
        for &child in &b.children {
            let (Some(cb), Some(cs)) = (self.layout.get(child), self.styles.style(child)) else {
                continue;
            };
            if cb.text.is_some() {
                if self.styles.pseudo(cb.node).is_some() {
                    if cs.visible {
                        self.paint_box_decorations(cb, cs);
                    }
                    self.record_hit(cb.node, cb, cs);
                } else {
                    self.record_text_hit(b.node, cb, cs);
                }
                self.paint_text(cb, cs);
                continue;
            }
            if self.layout.transformed[cb.node]
                || makes_context(cs, s)
                || is_positioned(cs)
                || self.skipped_culled(cb, cs, &self.clips)
            {
                continue;
            }
            if lays_out_items(cs) {
                self.paint_items(cb, cs);
            } else {
                self.flow_content(cb, cs);
            }
            if cs.visible {
                self.paint_end(cb, cs);
            }
        }
        if own.is_some() {
            self.pop_clip();
        }
    }
}

pub fn paint(
    styles: &StyleResult,
    layout: &LayoutResult,
    measure: &mut dyn TextMeasure,
) -> DisplayList {
    paint_with_fields(styles, layout, measure, &HashMap::new()).0
}

pub fn paint_with_fields(
    styles: &StyleResult,
    layout: &LayoutResult,
    measure: &mut dyn TextMeasure,
    fields: &HashMap<NodeId, FieldPaint>,
) -> (DisplayList, Vec<(NodeId, f32)>) {
    let mut p = Painter {
        styles,
        layout,
        measure,
        fields,
        field_scrolls: Vec::new(),
        out: DisplayList::default(),
        matrix: crate::transform::Matrix::ID,
        clips: Vec::new(),
        clip_snapshot: None,
        clip_starts: Vec::new(),
    };
    let none: Clips = Rc::from(Vec::new());
    p.paint_context(layout.root, none.clone(), none);
    p.out.warnings.sort();
    p.out.warnings.dedup();
    (p.out, p.field_scrolls)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::css::token::parse_str;

    #[test]
    fn radii_scale_down_when_they_overlap() {
        let r = resolve_radii(
            &[Corner {
                px: 80.0,
                percent: 0.0,
            }; 4],
            Rect {
                x: 0.0,
                y: 0.0,
                width: 100.0,
                height: 40.0,
            },
        );
        assert_eq!(r.0, [20.0; 4]);
        let pill = resolve_radii(
            &[Corner {
                px: 0.0,
                percent: 50.0,
            }; 4],
            Rect {
                x: 0.0,
                y: 0.0,
                width: 30.0,
                height: 30.0,
            },
        );
        assert_eq!(pill.0, [15.0; 4]);
    }

    #[test]
    fn linear_gradient_stops_are_filled_in() {
        let rect = Rect {
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 50.0,
        };
        let (angle, stops) = parse_linear_gradient(
            &parse_str("linear-gradient(to right, red, blue 40%, white)"),
            Rgba::BLACK,
            rect,
        )
        .expect("gradient");
        assert_eq!(angle, 90.0);
        assert_eq!(
            stops.iter().map(|s| s.at).collect::<Vec<_>>(),
            [0.0, 0.4, 1.0]
        );
        let (angle, _) = parse_linear_gradient(
            &parse_str("linear-gradient(rgba(0, 0, 0, .06), rgba(0, 0, 0, .06))"),
            Rgba::BLACK,
            rect,
        )
        .expect("gradient");
        assert_eq!(angle, 180.0);
        let square = Rect {
            width: 50.0,
            ..rect
        };
        let (angle, _) = parse_linear_gradient(
            &parse_str("linear-gradient(to bottom right, red, blue)"),
            Rgba::BLACK,
            square,
        )
        .expect("gradient");
        assert!((angle - 135.0).abs() < 1e-3, "{angle}");
        assert!(
            parse_linear_gradient(&parse_str("conic-gradient(red, blue)"), Rgba::BLACK, rect)
                .is_none()
        );
        assert!(
            parse_linear_gradient(&parse_str("linear-gradient(red)"), Rgba::BLACK, rect).is_none()
        );
    }

    #[test]
    fn capitalize_upper_cases_word_starts() {
        assert_eq!(
            transform_text(
                "hello  wide world",
                crate::style::computed::TextTransform::Capitalize
            ),
            "Hello  Wide World"
        );
    }
}
