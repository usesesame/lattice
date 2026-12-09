use crate::layout::Rect;
use crate::paint::{DisplayList, Item, Radii};
use std::hash::{DefaultHasher, Hash, Hasher};

const MAX_RECTS: usize = 16;
const FULL_SHARE: f32 = 0.6;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Entry {
    hash: u64,
    bounds: Option<Rect>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Summary {
    entries: Vec<Entry>,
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
        Item::LinearGradient {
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
        Item::PushLayer { opacity } => f(&mut h, *opacity),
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

fn reach(item: &Item) -> Option<Rect> {
    match item {
        Item::Fill { rect, .. }
        | Item::LinearGradient { rect, .. }
        | Item::Border { rect, .. }
        | Item::Text { rect, .. } => Some(*rect),
        Item::Shadow {
            rect,
            blur,
            inset,
            clip,
            ..
        } => Some(if *inset {
            *clip
        } else {
            grow(*rect, 1.5 * blur.max(0.0) + 2.0)
        }),
        Item::Glyphs { x, y, runs, .. } => {
            let mut out: Option<Rect> = None;
            for run in runs {
                let s = run.size.max(0.0);
                for g in &run.glyphs {
                    let r = Rect {
                        x: x + g.x - s,
                        y: y + g.y - 1.6 * s,
                        width: 3.0 * s,
                        height: 2.4 * s,
                    };
                    out = Some(match out {
                        Some(o) => union(o, r),
                        None => r,
                    });
                }
            }
            out
        }
        Item::PushClip { rect, .. } => Some(*rect),
        Item::PopClip | Item::PushLayer { .. } | Item::PopLayer => None,
    }
}

fn finite(r: Rect) -> bool {
    [r.x, r.y, r.width, r.height].iter().all(|v| v.is_finite())
}

fn intersect(a: Rect, b: Rect) -> Option<Rect> {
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

fn union(a: Rect, b: Rect) -> Rect {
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

pub fn summarize(list: &DisplayList, viewport: (f32, f32)) -> Summary {
    let screen = Rect {
        x: 0.0,
        y: 0.0,
        width: viewport.0,
        height: viewport.1,
    };
    let mut clips: Vec<Option<Rect>> = vec![Some(screen)];
    let mut layers: Vec<usize> = Vec::new();
    let mut entries: Vec<Entry> = Vec::with_capacity(list.items.len());
    for item in &list.items {
        let clip = clips.last().copied().flatten();
        let visible = match reach(item) {
            Some(r) if finite(r) => clip.and_then(|c| intersect(c, r)),
            Some(_) => clip,
            None => None,
        };
        let at = entries.len();
        entries.push(Entry {
            hash: hash_item(item),
            bounds: visible,
        });
        match item {
            Item::PushClip { .. } => clips.push(visible),
            Item::PopClip => {
                if clips.len() > 1 {
                    clips.pop();
                }
            }
            Item::PushLayer { .. } => layers.push(at),
            Item::PopLayer => {
                layers.pop();
            }
            _ => {}
        }
        if let Some(b) = visible {
            for &l in &layers {
                if l != at {
                    let e = &mut entries[l];
                    e.bounds = Some(e.bounds.map_or(b, |o| union(o, b)));
                }
            }
        }
    }
    Summary { entries }
}

pub fn diff(old: &Summary, new: &Summary, viewport: (f32, f32)) -> Damage {
    let (a, b) = (&old.entries, &new.entries);
    let mut rects: Vec<Rect> = Vec::new();
    let mut add = |e: &Entry| {
        if let Some(r) = e.bounds {
            rects.push(r);
        }
    };
    if a.len() == b.len() {
        for (x, y) in a.iter().zip(b) {
            if x != y {
                add(x);
                add(y);
            }
        }
    } else {
        let head = a.iter().zip(b).take_while(|(x, y)| x == y).count();
        let tail = a[head..]
            .iter()
            .rev()
            .zip(b[head..].iter().rev())
            .take_while(|(x, y)| x == y)
            .count();
        for e in &a[head..a.len() - tail] {
            add(e);
        }
        for e in &b[head..b.len() - tail] {
            add(e);
        }
    }
    merge(rects, viewport)
}

fn merge(mut rects: Vec<Rect>, viewport: (f32, f32)) -> Damage {
    let screen = viewport.0 * viewport.1;
    if rects.len() > 64 {
        rects = vec![rects.into_iter().reduce(union).expect("not empty")];
    }
    loop {
        let mut joined = false;
        'outer: for i in 0..rects.len() {
            for j in i + 1..rects.len() {
                if intersect(grow(rects[i], 1.0), rects[j]).is_some() {
                    rects[i] = union(rects[i], rects[j]);
                    rects.swap_remove(j);
                    joined = true;
                    break 'outer;
                }
            }
        }
        if !joined {
            break;
        }
    }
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
