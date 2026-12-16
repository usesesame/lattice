use crate::layout::Rect;
use crate::paint::{DisplayList, Item, Radii};
use crate::raster::{InkMetrics, SurfaceInfo};
use crate::transform::Matrix;
use std::hash::{DefaultHasher, Hash, Hasher};

const MAX_RECTS: usize = 16;
const FULL_SHARE: f32 = 0.6;
const MAX_EDITS: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Entry {
    hash: u64,
    bounds: Option<Rect>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Summary {
    entries: Vec<Entry>,
    backdrop: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Damage {
    Full,
    Rects(Vec<Rect>),
}

impl Damage {
    pub fn is_empty(&self) -> bool {
        matches!(self, Damage::Rects(r) if r.is_empty())
    }
}

fn f(h: &mut DefaultHasher, v: f32) {
    v.to_bits().hash(h);
}

fn rect(h: &mut DefaultHasher, r: &Rect) {
    for v in [r.x, r.y, r.width, r.height] {
        f(h, v);
    }
}

fn radii(h: &mut DefaultHasher, r: &Radii) {
    for v in r.0 {
        f(h, v);
    }
}

fn color(h: &mut DefaultHasher, c: &crate::style::value::Rgba) {
    for v in [c.r, c.g, c.b, c.a] {
        f(h, v);
    }
}

fn hash_item(item: &Item) -> u64 {
    let mut h = DefaultHasher::new();
    std::mem::discriminant(item).hash(&mut h);
    match item {
        Item::Fill {
            rect: r,
            radii: q,
            color: c,
        } => {
            rect(&mut h, r);
            radii(&mut h, q);
            color(&mut h, c);
        }
        Item::ConicGradient {
            rect: r,
            radii: q,
            angle_deg,
            stops,
        }
        | Item::LinearGradient {
            rect: r,
            radii: q,
            angle_deg,
            stops,
        } => {
            rect(&mut h, r);
            radii(&mut h, q);
            f(&mut h, *angle_deg);
            for s in stops {
                color(&mut h, &s.color);
                f(&mut h, s.at);
            }
        }
        Item::Border {
            rect: r,
            radii: q,
            widths,
            colors,
        } => {
            rect(&mut h, r);
            radii(&mut h, q);
            for w in widths {
                f(&mut h, *w);
            }
            for c in colors {
                color(&mut h, c);
            }
        }
        Item::Shadow {
            rect: r,
            radii: q,
            blur,
            color: c,
            inset,
            clip,
            clip_radii,
        } => {
            rect(&mut h, r);
            radii(&mut h, q);
            f(&mut h, *blur);
            color(&mut h, c);
            inset.hash(&mut h);
            rect(&mut h, clip);
            radii(&mut h, clip_radii);
        }
        Item::Glyphs {
            x,
            y,
            color: c,
            runs,
        } => {
            f(&mut h, *x);
            f(&mut h, *y);
            color(&mut h, c);
            for run in runs {
                run.font.data.id().hash(&mut h);
                run.font.index.hash(&mut h);
                f(&mut h, run.size);
                run.coords.hash(&mut h);
                run.skew.map(f32::to_bits).hash(&mut h);
                run.embolden.hash(&mut h);
                for g in &run.glyphs {
                    g.id.hash(&mut h);
                    f(&mut h, g.x);
                    f(&mut h, g.y);
                }
            }
        }
        Item::Decoration {
            rect: r,
            color: c,
            ink,
        } => {
            rect(&mut h, r);
            color(&mut h, c);
            if let Some(ink) = ink {
                let (x, y, runs) = ink.as_ref();
                f(&mut h, *x);
                f(&mut h, *y);
                for run in runs {
                    run.font.data.id().hash(&mut h);
                    run.font.index.hash(&mut h);
                    f(&mut h, run.size);
                    run.coords.hash(&mut h);
                    run.skew.map(f32::to_bits).hash(&mut h);
                    run.embolden.hash(&mut h);
                    for g in &run.glyphs {
                        g.id.hash(&mut h);
                        f(&mut h, g.x);
                        f(&mut h, g.y);
                    }
                }
            }
        }
        Item::Text {
            rect: r,
            text,
            color: c,
            font_size,
            font_weight,
            font_family,
        } => {
            rect(&mut h, r);
            text.hash(&mut h);
            color(&mut h, c);
            f(&mut h, *font_size);
            f(&mut h, *font_weight);
            font_family.hash(&mut h);
        }
        Item::PushClip { rect: r, radii: q } => {
            rect(&mut h, r);
            radii(&mut h, q);
        }
        Item::Backdrop {
            rect: r,
            radii: q,
            sigma,
            own_layer,
        } => {
            rect(&mut h, r);
            radii(&mut h, q);
            f(&mut h, *sigma);
            own_layer.hash(&mut h);
        }
        Item::PushEffect { opacity, effect } => {
            f(&mut h, *opacity);
            f(&mut h, effect.brightness);
            effect.u.map(f32::to_bits).hash(&mut h);
            effect.v.map(f32::to_bits).hash(&mut h);
            effect.axis.map(f32::to_bits).hash(&mut h);
            for stop in &effect.stops {
                stop.map(f32::to_bits).hash(&mut h);
            }
        }
        Item::PushLayer { opacity } => f(&mut h, *opacity),
        Item::SetTransform(m) => m.0.map(f64::to_bits).hash(&mut h),
        Item::Graphic(d) => {
            d.graphic.fingerprint().hash(&mut h);
            d.map.0.map(f64::to_bits).hash(&mut h);
            for p in &d.paints {
                p.fill.is_some().hash(&mut h);
                if let Some(c) = &p.fill {
                    color(&mut h, c);
                }
                p.stroke.is_some().hash(&mut h);
                if let Some(s) = &p.stroke {
                    color(&mut h, &s.color);
                    f(&mut h, s.width);
                    s.cap.hash(&mut h);
                    s.join.hash(&mut h);
                }
            }
        }
        Item::PopClip | Item::PopLayer => {}
    }
    h.finish()
}

fn grow(r: Rect, by: f32) -> Rect {
    Rect {
        x: r.x - by,
        y: r.y - by,
        width: r.width + 2.0 * by,
        height: r.height + 2.0 * by,
    }
}

fn reach(item: &Item, scale: f32, m: Matrix, metrics: &mut InkMetrics<'_>) -> Option<Rect> {
    m.inverse()?;
    match item {
        Item::SetTransform(_) => None,
        Item::Backdrop { rect, radii, .. }
        | Item::Fill { rect, radii, .. }
        | Item::LinearGradient { rect, radii, .. }
        | Item::ConicGradient { rect, radii, .. }
        | Item::Border { rect, radii, .. }
        | Item::PushClip { rect, radii } => Some(m.rounded_bounds(*rect, *radii)),
        Item::Text { rect, .. } | Item::Decoration { rect, .. } => Some(m.bounds(*rect)),

        Item::Shadow {
            rect,
            blur,
            inset,
            clip,
            ..
        } => Some(m.bounds(if *inset {
            *clip
        } else {
            grow(*rect, 1.5 * blur.max(0.0) + 2.0)
        })),
        Item::Glyphs { x, y, runs, .. } => runs
            .iter()
            .filter_map(|run| metrics.glyph_ink(scale, m, *x, *y, run))
            .reduce(union),
        Item::Graphic(d) => metrics.graphic_ink(scale, m, d),

        Item::PopClip | Item::PushLayer { .. } | Item::PushEffect { .. } | Item::PopLayer => None,
    }
}

fn finite(r: Rect) -> bool {
    [r.x, r.y, r.width, r.height].iter().all(|v| v.is_finite())
}

pub(crate) fn intersect(a: Rect, b: Rect) -> Option<Rect> {
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = (a.x + a.width).min(b.x + b.width);
    let y1 = (a.y + a.height).min(b.y + b.height);
    (x1 > x0 && y1 > y0).then_some(Rect {
        x: x0,
        y: y0,
        width: x1 - x0,
        height: y1 - y0,
    })
}

pub(crate) fn union(a: Rect, b: Rect) -> Rect {
    let x0 = a.x.min(b.x);
    let y0 = a.y.min(b.y);
    let x1 = (a.x + a.width).max(b.x + b.width);
    let y1 = (a.y + a.height).max(b.y + b.height);
    Rect {
        x: x0,
        y: y0,
        width: x1 - x0,
        height: y1 - y0,
    }
}

fn area(r: Rect) -> f32 {
    r.width * r.height
}

fn mix(a: u64, b: u64) -> u64 {
    let mut h = DefaultHasher::new();
    a.hash(&mut h);
    b.hash(&mut h);
    h.finish()
}

pub fn area_of(surface: SurfaceInfo) -> (f32, f32) {
    surface.logical_size()
}

pub fn summarize(
    list: &DisplayList,
    surface: SurfaceInfo,
    metrics: &mut InkMetrics<'_>,
) -> Summary {
    let viewport = area_of(surface);
    let screen = Rect {
        x: 0.0,
        y: 0.0,
        width: viewport.0,
        height: viewport.1,
    };
    let mut matrix = Matrix::ID;
    let mut context: Vec<u64> = vec![0];
    let mut clips: Vec<Option<Rect>> = vec![Some(screen)];
    let mut layers: Vec<usize> = Vec::new();
    let mut entries: Vec<Entry> = Vec::with_capacity(list.items.len());
    for item in &list.items {
        if let Item::SetTransform(m) = item {
            matrix = *m;
            continue;
        }
        let clip = clips.last().copied().flatten();
        let visible = match reach(item, surface.scale, matrix, metrics) {
            Some(r)
                if finite(r)
                    && matches!(item, Item::PushClip { .. })
                    && surface.scale.is_finite()
                    && surface.scale > 0. =>
            {
                surface.to_pixels(r).and_then(|p| {
                    let scale = surface.scale;
                    let bounds = Rect {
                        x: p.x as f32 / scale,
                        y: p.y as f32 / scale,
                        width: p.width as f32 / scale,
                        height: p.height as f32 / scale,
                    };
                    intersect(clip?, bounds)
                })
            }
            Some(r) if finite(r) => clip.and_then(|c| intersect(c, r)),
            Some(_) => clip,
            None => None,
        };
        let at = entries.len();
        let own = mix(hash_item(item), hash_item(&Item::SetTransform(matrix)));
        let around = *context.last().unwrap_or(&0);
        let paints = !matches!(item, Item::PushClip { .. });
        let painted = visible.filter(|_| paints);
        entries.push(Entry {
            hash: mix(own, around),
            bounds: painted,
        });
        match item {
            Item::PushClip { .. } => {
                clips.push(visible);
                context.push(mix(around, own));
            }
            Item::PopClip => {
                if clips.len() > 1 {
                    clips.pop();
                    context.pop();
                }
            }
            Item::PushLayer { .. } | Item::PushEffect { .. } => {
                layers.push(at);
                context.push(mix(around, own));
            }
            Item::PopLayer if layers.pop().is_some() => {
                context.pop();
            }
            _ => {}
        }
        if let Some(b) = painted {
            for &l in &layers {
                if l != at {
                    let e = &mut entries[l];
                    e.bounds = Some(e.bounds.map_or(b, |o| union(o, b)));
                }
            }
        }
    }
    Summary {
        entries,
        backdrop: list
            .items
            .iter()
            .any(|i| matches!(i, Item::Backdrop { .. })),
    }
}

pub fn diff(old: &Summary, new: &Summary, viewport: (f32, f32)) -> Damage {
    if (old.backdrop || new.backdrop) && old != new {
        return Damage::Full;
    }
    let (a, b) = (&old.entries, &new.entries);
    let head = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let tail = a[head..]
        .iter()
        .rev()
        .zip(b[head..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let (a, b) = (&a[head..a.len() - tail], &b[head..b.len() - tail]);
    let mut rects: Vec<Rect> = Vec::new();
    let mut add = |e: &Entry| {
        if let Some(r) = e.bounds {
            rects.push(r);
        }
    };
    if a.is_empty() || b.is_empty() {
        a.iter().chain(b).for_each(add);
    } else if let Some((gone, came)) = edits(a, b, MAX_EDITS) {
        a.iter()
            .zip(gone)
            .filter(|(_, g)| *g)
            .for_each(|(e, _)| add(e));
        b.iter()
            .zip(came)
            .filter(|(_, c)| *c)
            .for_each(|(e, _)| add(e));
    } else if a.len() == b.len() {
        for (x, y) in a.iter().zip(b) {
            if x != y {
                add(x);
                add(y);
            }
        }
    } else {
        a.iter().chain(b).for_each(add);
    }
    merge(rects, viewport)
}

fn edits(a: &[Entry], b: &[Entry], limit: usize) -> Option<(Vec<bool>, Vec<bool>)> {
    let (n, m) = (a.len() as isize, b.len() as isize);
    let max = limit.min(a.len() + b.len()) as isize;
    let at = |k: isize| (k + max + 1) as usize;
    let mut v = vec![0isize; 2 * max as usize + 3];
    let mut trace: Vec<Vec<isize>> = Vec::new();
    for d in 0..=max {
        trace.push(v.clone());
        for k in (-d..=d).step_by(2) {
            let down = k == -d || (k != d && v[at(k - 1)] < v[at(k + 1)]);
            let mut x = if down { v[at(k + 1)] } else { v[at(k - 1)] + 1 };
            let mut y = x - k;
            while x < n && y < m && a[x as usize] == b[y as usize] {
                x += 1;
                y += 1;
            }
            v[at(k)] = x;
            if x >= n && y >= m {
                return Some(walk_back(&trace, n, m, at));
            }
        }
    }
    None
}

fn walk_back(
    trace: &[Vec<isize>],
    n: isize,
    m: isize,
    at: impl Fn(isize) -> usize,
) -> (Vec<bool>, Vec<bool>) {
    let mut gone = vec![false; n as usize];
    let mut came = vec![false; m as usize];
    let (mut x, mut y) = (n, m);
    for d in (1..trace.len() as isize).rev() {
        let v = &trace[d as usize];
        let k = x - y;
        let down = k == -d || (k != d && v[at(k - 1)] < v[at(k + 1)]);
        let pk = if down { k + 1 } else { k - 1 };
        let px = v[at(pk)];
        let py = px - pk;
        if down {
            came[py as usize] = true;
        } else {
            gone[px as usize] = true;
        }
        x = px;
        y = py;
    }
    (gone, came)
}

fn merge(rects: Vec<Rect>, viewport: (f32, f32)) -> Damage {
    let screen = viewport.0 * viewport.1;
    let mut merged: Vec<Rect> = Vec::new();
    for mut r in rects {
        while let Some(i) = merged
            .iter()
            .position(|m| intersect(grow(*m, 1.0), r).is_some())
        {
            r = union(merged.swap_remove(i), r);
        }
        merged.push(r);
        if merged.len() > 64 {
            merged = vec![merged.into_iter().reduce(union).expect("not empty")];
        }
    }
    let mut rects = merged;
    while rects.len() > MAX_RECTS {
        let mut best = (0, 1, f32::INFINITY);
        for i in 0..rects.len() {
            for j in i + 1..rects.len() {
                let u = union(rects[i], rects[j]);
                let cost = area(u) - area(rects[i]) - area(rects[j]);
                if cost < best.2 {
                    best = (i, j, cost);
                }
            }
        }
        rects[best.0] = union(rects[best.0], rects[best.1]);
        rects.swap_remove(best.1);
    }
    let covered: f32 = rects.iter().map(|r| area(*r)).sum();
    if screen > 0.0 && covered > FULL_SHARE * screen {
        Damage::Full
    } else {
        Damage::Rects(rects)
    }
}
