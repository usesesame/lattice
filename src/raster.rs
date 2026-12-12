use crate::glyph::{GlyphCache, SUBPIXEL_STEPS};
use crate::layout::Rect;
use crate::paint::{DisplayList, GradientStop, Item, Radii};
use crate::style::value::Rgba;
use crate::text::GlyphRun;
use crate::transform::Matrix;

#[derive(Clone, Copy, Debug, PartialEq, Default)]
struct Px([f32; 4]);

pub struct Canvas {
    pub width: usize,
    pub height: usize,
    pub scale: f32,
    pub(crate) matrix: Matrix,
    data: Vec<Px>,
    layers: Vec<Layer>,
    clips: Vec<Clip>,
    clip_floor: usize,
    pub skipped_text: usize,
    pub glyphs: GlyphCache,
    background: Rgba,
    stamp: u64,
}

static STAMPS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn next_stamp() -> u64 {
    STAMPS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelRect {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
}

struct Layer {
    below: Vec<Px>,
    x0: usize,
    y0: usize,
    x1: usize,
    y1: usize,
    opacity: f32,
    clip_depth: usize,
}

struct Clip {
    x0: usize,
    y0: usize,
    x1: usize,
    y1: usize,
    mask: Option<Vec<f32>>,
}

impl Clip {
    fn at(&self, x: usize, y: usize) -> f32 {
        if x < self.x0 || y < self.y0 || x >= self.x1 || y >= self.y1 {
            return 0.0;
        }
        self.mask.as_ref().map_or(1.0, |m| {
            m[(y - self.y0) * (self.x1 - self.x0) + (x - self.x0)]
        })
    }
}

#[derive(Clone, Copy)]
struct Area {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
}

impl Area {
    fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x0 && x <= self.x1 && y >= self.y0 && y <= self.y1
    }
}

#[derive(Clone, Copy)]
struct Shape {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: [f32; 4],
}

impl Shape {
    fn new(rect: Rect, radii: Radii, scale: f32) -> Shape {
        Shape {
            x: rect.x * scale,
            y: rect.y * scale,
            w: rect.width * scale,
            h: rect.height * scale,
            r: radii.0.map(|v| v * scale),
        }
    }

    fn sdf(&self, px: f32, py: f32) -> f32 {
        crate::paint::rounded_distance(self.x, self.y, self.w, self.h, self.r, px, py)
    }

    fn coverage(&self, px: f32, py: f32) -> f32 {
        if self.w <= 0.0 || self.h <= 0.0 {
            return 0.0;
        }
        (0.5 - self.sdf(px, py)).clamp(0.0, 1.0)
    }

    fn transformed_coverage(self, x: f32, y: f32, inv: Option<Matrix>) -> f32 {
        let Some(inv) = inv else { return 0. };
        if inv == Matrix::ID {
            return self.coverage(x, y);
        }
        if self.w <= 0. || self.h <= 0. {
            return 0.;
        }
        let [a, b, c, d, ..] = inv.0.map(|v| v as f32);
        if b == 0. && c == 0. && self.r == [0.; 4] {
            let span = |pos: f32, start: f32, len: f32, step: f32| {
                let left = (start - pos) / step.abs();
                let right = (start + len - pos) / step.abs();
                (right.min(0.5) - left.max(-0.5)).max(0.)
            };
            return span(x, self.x, self.w, a) * span(y, self.y, self.h, d);
        }
        let reach = 0.5 * (a.abs() + b.abs() + c.abs() + d.abs());
        let dist = self.sdf(x, y);
        if dist.abs() > reach {
            return if dist < 0. { 1. } else { 0. };
        }
        let mut inside = 0;
        for i in 0..4 {
            for j in 0..4 {
                let u = (i as f32 - 1.5) * 0.25;
                let v = (j as f32 - 1.5) * 0.25;
                inside += u32::from(self.sdf(x + a * u + c * v, y + b * u + d * v) <= 0.);
            }
        }
        inside as f32 / 16.
    }

    fn solid(&self) -> Area {
        let m = self.r.iter().fold(0.0f32, |a, b| a.max(*b)) + 0.5;
        Area {
            x0: self.x + m,
            y0: self.y + m,
            x1: self.x + self.w - m,
            y1: self.y + self.h - m,
        }
    }

    fn is_pixel_aligned_rect(&self) -> bool {
        self.r.iter().all(|r| *r <= 0.0)
            && [self.x, self.y, self.w, self.h]
                .iter()
                .all(|v| (v - v.round()).abs() < 1e-4)
    }

    fn bounds(&self, pad: f32) -> (f32, f32, f32, f32) {
        (
            self.x - pad,
            self.y - pad,
            self.x + self.w + pad,
            self.y + self.h + pad,
        )
    }
}

fn erf(x: f32) -> f32 {
    let t = 1.0 / (1.0 + 0.3275911 * x.abs());
    let y = 1.0
        - (((((1.061_405_4 * t - 1.453_152_1) * t) + 1.421_413_8) * t - 0.284_496_74) * t
            + 0.254_829_6)
            * t
            * (-x * x).exp();
    if x >= 0.0 { y } else { -y }
}

fn premul(c: Rgba, cov: f32) -> Px {
    let a = c.a * cov;
    Px([c.r * a, c.g * a, c.b * a, a])
}

fn over(dst: &mut Px, src: Px) {
    let k = 1.0 - src.0[3];
    for i in 0..4 {
        dst.0[i] = src.0[i] + dst.0[i] * k;
    }
}

impl Canvas {
    pub fn new(width: usize, height: usize, scale: f32, background: Rgba) -> Canvas {
        Canvas {
            width,
            height,
            scale,
            matrix: Matrix::ID,
            data: vec![premul(background, 1.0); width * height],
            layers: Vec::new(),
            clips: Vec::new(),
            clip_floor: 0,
            skipped_text: 0,
            glyphs: GlyphCache::default(),
            background,
            stamp: next_stamp(),
        }
    }

    pub fn stamp(&self) -> u64 {
        self.stamp
    }

    pub fn ensure(&mut self, width: usize, height: usize, scale: f32, background: Rgba) {
        if self.width != width
            || self.height != height
            || self.scale != scale
            || self.background != background
        {
            self.reset(width, height, scale, background);
        }
    }

    pub fn to_pixels(&self, r: Rect) -> Option<PixelRect> {
        let s = self.scale;
        let pad = 0.0;
        if ![r.x, r.y, r.width, r.height].iter().all(|v| v.is_finite()) {
            return Some(self.full());
        }
        let x0 = (r.x * s - pad).floor().max(0.0);
        let y0 = (r.y * s - pad).floor().max(0.0);
        let x1 = ((r.x + r.width) * s + pad).ceil().min(self.width as f32);
        let y1 = ((r.y + r.height) * s + pad).ceil().min(self.height as f32);
        if !(x0.is_finite() && y0.is_finite() && x1.is_finite() && y1.is_finite()) {
            return Some(self.full());
        }
        (x1 > x0 && y1 > y0).then_some(PixelRect {
            x: x0 as usize,
            y: y0 as usize,
            width: (x1 - x0) as usize,
            height: (y1 - y0) as usize,
        })
    }

    pub fn full(&self) -> PixelRect {
        PixelRect {
            x: 0,
            y: 0,
            width: self.width,
            height: self.height,
        }
    }

    pub fn redraw(&mut self, list: &DisplayList, areas: &[PixelRect]) {
        let bg = premul(self.background, 1.0);
        for a in areas {
            let x1 = (a.x + a.width).min(self.width);
            let y1 = (a.y + a.height).min(self.height);
            if a.x >= x1 || a.y >= y1 {
                continue;
            }
            for y in a.y..y1 {
                self.data[y * self.width + a.x..y * self.width + x1].fill(bg);
            }
            self.clips.push(Clip {
                x0: a.x,
                y0: a.y,
                x1,
                y1,
                mask: None,
            });
            self.clip_floor = self.clips.len();
            for item in &list.items {
                self.draw_item(item);
            }
            self.close_open();
        }
        self.stamp = next_stamp();
    }

    pub fn write_area_argb8888(&self, a: PixelRect, out: &mut Vec<u8>) {
        let c = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        out.clear();
        let x1 = (a.x + a.width).min(self.width);
        let y1 = (a.y + a.height).min(self.height);
        for y in a.y..y1.max(a.y) {
            for Px([r, g, b, al]) in &self.data[y * self.width + a.x.min(x1)..y * self.width + x1] {
                out.extend_from_slice(&[c(*b), c(*g), c(*r), c(*al)]);
            }
        }
    }

    pub fn pixel(&self, x: usize, y: usize) -> [u8; 4] {
        let Px([r, g, b, a]) = self.data[y * self.width + x];
        if a <= 0.0 {
            return [0, 0, 0, 0];
        }
        Rgba::new(r / a, g / a, b / a, a).to_u8()
    }

    fn clip_at(&self, x: usize, y: usize) -> f32 {
        self.clips.last().map_or(1.0, |c| c.at(x, y))
    }

    fn pixel_range(&self, bounds: (f32, f32, f32, f32)) -> (usize, usize, usize, usize) {
        let mut x0 = bounds.0.floor().max(0.0) as usize;
        let mut y0 = bounds.1.floor().max(0.0) as usize;
        let mut x1 = (bounds.2.ceil().max(0.0) as usize).min(self.width);
        let mut y1 = (bounds.3.ceil().max(0.0) as usize).min(self.height);
        if let Some(c) = self.clips.last() {
            x0 = x0.max(c.x0);
            y0 = y0.max(c.y0);
            x1 = x1.min(c.x1);
            y1 = y1.min(c.y1);
        }
        (x0, y0, x1.max(x0), y1.max(y0))
    }

    fn for_each(
        &mut self,
        bounds: (f32, f32, f32, f32),
        hole: Option<Area>,
        mut f: impl FnMut(f32, f32) -> Option<Px>,
    ) {
        if self.matrix == Matrix::ID {
            return self.pixels(bounds, hole, f);
        }
        let m = self.matrix.device(self.scale);
        let Some(inv) = m.inverse() else { return };
        let (x, y, right, bottom) = bounds;
        let r = m.bounds(Rect {
            x,
            y,
            width: right - x,
            height: bottom - y,
        });
        self.pixels((r.x, r.y, r.x + r.width, r.y + r.height), None, |x, y| {
            let (x, y) = inv.point(x, y);
            f(x, y)
        });
    }

    fn pixels(
        &mut self,
        bounds: (f32, f32, f32, f32),
        hole: Option<Area>,
        mut f: impl FnMut(f32, f32) -> Option<Px>,
    ) {
        let (x0, y0, x1, y1) = self.pixel_range(bounds);
        let masked = self.clips.last().is_some_and(|c| c.mask.is_some());
        for y in y0..y1 {
            let cy = y as f32 + 0.5;
            let skip = hole.filter(|h| cy >= h.y0 && cy <= h.y1).map(|h| {
                let a = ((h.x0 - 0.5).ceil().max(0.0) as usize).max(x0);
                let b = (((h.x1 - 0.5).floor() + 1.0).max(0.0) as usize).min(x1);
                (a, b.max(a))
            });
            let mut x = x0;
            while x < x1 {
                if let Some((a, b)) = skip
                    && x == a
                    && b > a
                {
                    x = b;
                    continue;
                }
                let clip = if masked { self.clip_at(x, y) } else { 1.0 };
                if clip > 0.0
                    && let Some(mut src) = f(x as f32 + 0.5, cy)
                {
                    if clip < 1.0 {
                        src.0.iter_mut().for_each(|v| *v *= clip);
                    }
                    over(&mut self.data[y * self.width + x], src);
                }
                x += 1;
            }
        }
    }

    pub fn draw(&mut self, list: &DisplayList) {
        for item in &list.items {
            self.draw_item(item);
        }
        self.close_open();
        self.stamp = next_stamp();
    }

    fn close_open(&mut self) {
        while !self.layers.is_empty() {
            self.draw_item(&Item::PopLayer);
        }
        self.clips.clear();
        self.clip_floor = 0;
        self.matrix = Matrix::ID;
    }

    fn draw_item(&mut self, item: &Item) {
        let s = self.scale;
        let m = self.matrix.device(s);
        let inv = m.inverse();
        let coverage = |shape: Shape, x: f32, y: f32| shape.transformed_coverage(x, y, inv);
        match item {
            Item::SetTransform(m) => self.matrix = *m,
            Item::Fill { rect, radii, color } => {
                let shape = Shape::new(*rect, *radii, s);
                let solid = shape.solid();
                let full = premul(*color, 1.0);
                let color = *color;
                self.for_each(shape.bounds(1.0), None, |x, y| {
                    if m == Matrix::ID && solid.contains(x, y) {
                        return Some(full);
                    }
                    let c = coverage(shape, x, y);
                    (c > 0.0).then(|| premul(color, c))
                });
            }
            Item::LinearGradient {
                rect,
                radii,
                angle_deg,
                stops,
            } => {
                let shape = Shape::new(*rect, *radii, s);
                let rad = angle_deg.to_radians();
                let (dx, dy) = (rad.sin(), -rad.cos());
                let len = (shape.w * rad.sin()).abs() + (shape.h * rad.cos()).abs();
                let (cx, cy) = (shape.x + shape.w / 2.0, shape.y + shape.h / 2.0);
                let stops = stops.clone();
                let solid = shape.solid();
                self.for_each(shape.bounds(1.0), None, |x, y| {
                    let c = if m == Matrix::ID && solid.contains(x, y) {
                        1.0
                    } else {
                        coverage(shape, x, y)
                    };
                    if c <= 0.0 {
                        return None;
                    }
                    let t = ((x - cx) * dx + (y - cy) * dy) / len.max(1e-3) + 0.5;
                    let mut p = gradient_at(&stops, t);
                    p.0.iter_mut().for_each(|v| *v *= c);
                    Some(p)
                });
            }
            Item::Border {
                rect,
                radii,
                widths,
                colors,
            } => {
                let outer = Shape::new(*rect, *radii, s);
                let w = widths.map(|v| v * s);
                let inner = Shape {
                    x: outer.x + w[3],
                    y: outer.y + w[0],
                    w: outer.w - w[1] - w[3],
                    h: outer.h - w[0] - w[2],
                    r: radii
                        .shrink(widths[0], widths[1], widths[2], widths[3])
                        .0
                        .map(|v| v * s),
                };
                let colors = *colors;
                let uniform = colors.iter().all(|c| *c == colors[0]);
                let hole = (inner.w > 0.0 && inner.h > 0.0).then(|| inner.solid());
                self.for_each(outer.bounds(1.0), hole, |x, y| {
                    let ring = coverage(outer, x, y) * (1.0 - coverage(inner, x, y));
                    if ring <= 0.0 {
                        return None;
                    }
                    let color = if uniform {
                        colors[0]
                    } else {
                        let d = [
                            (y - outer.y) / w[0].max(1e-3),
                            (outer.x + outer.w - x) / w[1].max(1e-3),
                            (outer.y + outer.h - y) / w[2].max(1e-3),
                            (x - outer.x) / w[3].max(1e-3),
                        ];
                        let side = (0..4)
                            .filter(|i| w[*i] > 0.0)
                            .min_by(|a, b| d[*a].total_cmp(&d[*b]))
                            .unwrap_or(0);
                        colors[side]
                    };
                    Some(premul(color, ring))
                });
            }
            Item::Shadow {
                rect,
                radii,
                blur,
                color,
                inset,
                clip,
                clip_radii,
            } => {
                let shape = Shape::new(*rect, *radii, s);
                let clip = Shape::new(*clip, *clip_radii, s);
                let sigma = (blur * s / 2.0).max(0.0);
                let color = *color;
                let inset = *inset;
                let soft = |x: f32, y: f32| -> f32 {
                    if shape.w <= 0.0 || shape.h <= 0.0 {
                        0.0
                    } else if sigma < 0.01 {
                        coverage(shape, x, y)
                    } else {
                        0.5 * (1.0 - erf(shape.sdf(x, y) / (sigma * std::f32::consts::SQRT_2)))
                    }
                };
                let bounds = if inset {
                    clip.bounds(1.0)
                } else {
                    shape.bounds(3.0 * sigma + 1.0)
                };
                let hole = (!inset && clip.w > 0.0 && clip.h > 0.0).then(|| clip.solid());
                self.for_each(bounds, hole, |x, y| {
                    let c = if inset {
                        (1.0 - soft(x, y)) * coverage(clip, x, y)
                    } else {
                        soft(x, y) * (1.0 - coverage(clip, x, y))
                    };
                    (c > 0.001).then(|| premul(color, c))
                });
            }
            Item::Text { .. } => self.skipped_text += 1,
            Item::Graphic(d) => self.draw_graphic(d),
            Item::Glyphs { x, y, color, runs } => {
                for run in runs {
                    self.draw_run(*x, *y, *color, run);
                }
            }
            Item::Decoration { rect, color, ink } => {
                let gaps = match ink {
                    Some(ink) if self.matrix == Matrix::ID => self.ink_gaps(*rect, ink),
                    _ => Vec::new(),
                };
                for piece in crate::decoration::segments(*rect, gaps) {
                    self.draw_item(&Item::Fill {
                        rect: piece,
                        radii: Radii::default(),
                        color: *color,
                    });
                }
            }
            Item::PushClip { rect, radii } => {
                let shape = Shape::new(*rect, *radii, s);
                let r = m.bounds(Rect {
                    x: shape.x,
                    y: shape.y,
                    width: shape.w,
                    height: shape.h,
                });
                let (x0, y0, x1, y1) = if inv.is_some() {
                    self.pixel_range((r.x, r.y, r.x + r.width, r.y + r.height))
                } else {
                    (0, 0, 0, 0)
                };
                let parent_masked = self.clips.last().is_some_and(|c| c.mask.is_some());
                let mask = (parent_masked || m != Matrix::ID || !shape.is_pixel_aligned_rect())
                    .then(|| {
                        let mut m = Vec::with_capacity((x1 - x0) * (y1 - y0));
                        for y in y0..y1 {
                            for x in x0..x1 {
                                m.push(
                                    self.clip_at(x, y)
                                        * inv.map_or(0., |i| {
                                            let (px, py) = i.point(x as f32 + 0.5, y as f32 + 0.5);
                                            coverage(shape, px, py)
                                        }),
                                );
                            }
                        }
                        m
                    });
                self.clips.push(Clip {
                    x0,
                    y0,
                    x1,
                    y1,
                    mask,
                });
            }
            Item::PopClip => {
                let floor = self
                    .layers
                    .last()
                    .map_or(self.clip_floor, |l| l.clip_depth.max(self.clip_floor));
                if self.clips.len() > floor {
                    self.clips.pop();
                }
            }
            Item::PushLayer { opacity } => {
                let (x0, y0, x1, y1) = self
                    .clips
                    .last()
                    .map_or((0, 0, self.width, self.height), |c| {
                        (c.x0, c.y0, c.x1, c.y1)
                    });
                let (x0, y0) = (x0.min(self.width), y0.min(self.height));
                let (x1, y1) = (x1.min(self.width).max(x0), y1.min(self.height).max(y0));
                let mut below = Vec::with_capacity((x1 - x0) * (y1 - y0));
                for y in y0..y1 {
                    let row = &mut self.data[y * self.width + x0..y * self.width + x1];
                    below.extend_from_slice(row);
                    row.fill(Px::default());
                }
                self.layers.push(Layer {
                    below,
                    x0,
                    y0,
                    x1,
                    y1,
                    opacity: *opacity,
                    clip_depth: self.clips.len(),
                });
            }
            Item::PopLayer => {
                if let Some(layer) = self.layers.pop() {
                    let w = layer.x1 - layer.x0;
                    for y in layer.y0..layer.y1 {
                        let row =
                            &mut self.data[y * self.width + layer.x0..y * self.width + layer.x1];
                        let saved = &layer.below[(y - layer.y0) * w..(y - layer.y0 + 1) * w];
                        for (d, b) in row.iter_mut().zip(saved) {
                            let mut src = *d;
                            src.0.iter_mut().for_each(|v| *v *= layer.opacity);
                            *d = *b;
                            over(d, src);
                        }
                    }
                }
            }
        }
    }

    fn graphic_device(&self, d: &crate::svg::Drawing) -> Matrix {
        let s = self.scale as f64;
        self.matrix
            .device(self.scale)
            .compose(Matrix([s, 0., 0., s, 0., 0.]))
            .compose(d.map)
    }

    pub fn graphic_ink(&self, d: &crate::svg::Drawing) -> Option<Rect> {
        let s = self.scale;
        if !(s.is_finite() && s > 0.0) {
            return None;
        }
        let device = self.graphic_device(d);
        let mut ink: Option<(f32, f32, f32, f32)> = None;
        for (shape, kind, _) in crate::svg::inks(d) {
            let Some(r) = crate::svg::prepare(shape, kind, device).and_then(|p| p.bounds()) else {
                continue;
            };
            ink = Some(ink.map_or(r, |i| {
                (i.0.min(r.0), i.1.min(r.1), i.2.max(r.2), i.3.max(r.3))
            }));
        }
        ink.map(|(x0, y0, x1, y1)| Rect {
            x: x0 / s,
            y: y0 / s,
            width: (x1 - x0) / s,
            height: (y1 - y0) / s,
        })
    }

    fn draw_graphic(&mut self, d: &crate::svg::Drawing) {
        let device = self.graphic_device(d);
        for (shape, kind, color) in crate::svg::inks(d) {
            let Some(prepared) = crate::svg::prepare(shape, kind, device) else {
                continue;
            };
            let Some(bounds) = prepared.bounds() else {
                continue;
            };
            let (x0, y0, x1, y1) = self.pixel_range(bounds);
            if x0 >= x1 || y0 >= y1 {
                continue;
            }
            let mask = prepared.mask(bounds);
            let (left, top) = (mask.left as f32, mask.top as f32);
            self.pixels(bounds, None, |px, py| {
                let ix = (px - left).floor();
                let iy = (py - top).floor();
                if ix < 0.0 || iy < 0.0 {
                    return None;
                }
                let (ix, iy) = (ix as usize, iy as usize);
                if ix >= mask.width || iy >= mask.height {
                    return None;
                }
                let c = mask.coverage[iy * mask.width + ix];
                (c > 0).then(|| premul(color, f32::from(c) / 255.0))
            });
        }
    }

    pub fn glyph_ink(&mut self, ox: f32, oy: f32, run: &GlyphRun) -> Option<Rect> {
        let s = self.scale;
        if !(s.is_finite() && s > 0.0) {
            return None;
        }
        let mut ink: Option<(f32, f32, f32, f32)> = None;
        for g in &run.glyphs {
            let Some((x0, y0, mask)) = self.place_glyph(ox, oy, run, g) else {
                continue;
            };
            let r = (x0, y0, x0 + mask.width as f32, y0 + mask.height as f32);
            ink = Some(ink.map_or(r, |i| {
                (i.0.min(r.0), i.1.min(r.1), i.2.max(r.2), i.3.max(r.3))
            }));
        }
        ink.map(|(x0, y0, x1, y1)| Rect {
            x: x0 / s,
            y: y0 / s,
            width: (x1 - x0) / s,
            height: (y1 - y0) / s,
        })
    }

    fn place_glyph(
        &mut self,
        ox: f32,
        oy: f32,
        run: &GlyphRun,
        g: &crate::text::PlacedGlyph,
    ) -> Option<(f32, f32, std::rc::Rc<crate::glyph::GlyphMask>)> {
        let s = self.scale;
        let gx = (ox + g.x) * s;
        let gy = (oy + g.y) * s;
        if !gx.is_finite() || !gy.is_finite() || gx.abs() > 1.0e7 || gy.abs() > 1.0e7 {
            return None;
        }
        if self.matrix != Matrix::ID {
            let mut m = self.matrix.device(s);
            m.inverse()?;
            let (x, y) = m.point(gx, gy);
            if !x.is_finite() || !y.is_finite() {
                return None;
            }
            m.0[4] = (x - x.floor()) as f64;
            m.0[5] = (y - y.floor()) as f64;
            let mask = crate::glyph::transformed(run, g.id, run.size * s, m)?;
            return Some((
                x.floor() + mask.left as f32,
                y.floor() + mask.top as f32,
                mask,
            ));
        }
        let base_x = gx.floor();
        let step = ((gx - base_x) * SUBPIXEL_STEPS)
            .floor()
            .clamp(0.0, SUBPIXEL_STEPS - 1.0) as u8;
        let base_y = gy.round();
        let mask = self.glyphs.mask(run, g.id, run.size * s, step)?;
        Some((base_x + mask.left as f32, base_y + mask.top as f32, mask))
    }

    fn ink_gaps(
        &mut self,
        rect: Rect,
        (ox, oy, runs): &(f32, f32, Vec<GlyphRun>),
    ) -> Vec<(f32, f32)> {
        let s = self.scale;
        if !(s.is_finite() && s > 0.0) {
            return Vec::new();
        }
        let top = (rect.y * s).round();
        let bottom = ((rect.y + rect.height) * s).round();
        let mut gaps = Vec::new();
        for run in runs {
            for g in &run.glyphs {
                let Some((x0, y0, mask)) = self.place_glyph(*ox, *oy, run, g) else {
                    continue;
                };
                let first = (top - y0).max(0.0) as usize;
                let last = ((bottom - y0).max(0.0) as usize).min(mask.height);
                let mut cols: Option<(usize, usize)> = None;
                for row in first..last {
                    let line = &mask.coverage[row * mask.width..(row + 1) * mask.width];
                    for (col, c) in line.iter().enumerate() {
                        if *c > 0 {
                            cols = Some(cols.map_or((col, col), |(a, b)| (a.min(col), b.max(col))));
                        }
                    }
                }
                if let Some((a, b)) = cols {
                    gaps.push(((x0 + a as f32 - s) / s, (x0 + b as f32 + 1.0 + s) / s));
                }
            }
        }
        gaps
    }

    fn draw_run(&mut self, ox: f32, oy: f32, color: Rgba, run: &GlyphRun) {
        for g in &run.glyphs {
            let Some((x0, y0, mask)) = self.place_glyph(ox, oy, run, g) else {
                continue;
            };
            let bounds = (x0, y0, x0 + mask.width as f32, y0 + mask.height as f32);
            self.pixels(bounds, None, |px, py| {
                let ix = (px - x0).floor();
                let iy = (py - y0).floor();
                if ix < 0.0 || iy < 0.0 {
                    return None;
                }
                let (ix, iy) = (ix as usize, iy as usize);
                if ix >= mask.width || iy >= mask.height {
                    return None;
                }
                let c = mask.coverage[iy * mask.width + ix];
                (c > 0).then(|| premul(color, f32::from(c) / 255.0))
            });
        }
    }

    pub fn reset(&mut self, width: usize, height: usize, scale: f32, background: Rgba) {
        self.width = width;
        self.height = height;
        self.scale = scale;
        let len = width * height;
        self.data.clear();
        if self.data.capacity() > len.saturating_mul(2) {
            self.data.shrink_to(len);
        }
        self.data.resize(len, premul(background, 1.0));
        self.layers.clear();
        self.clips.clear();
        self.skipped_text = 0;
        self.background = background;
        self.stamp = next_stamp();
    }

    pub fn write_argb8888(&self, out: &mut Vec<u8>) {
        let c = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        let len = self.data.len() * 4;
        out.clear();
        if out.capacity() > len.saturating_mul(2) {
            out.shrink_to(len);
        }
        out.reserve(len);
        for Px([r, g, b, a]) in &self.data {
            out.extend_from_slice(&[c(*b), c(*g), c(*r), c(*a)]);
        }
    }

    pub fn to_png(&self) -> Vec<u8> {
        let mut rgba = Vec::with_capacity(self.width * self.height * 4);
        for y in 0..self.height {
            for x in 0..self.width {
                rgba.extend_from_slice(&self.pixel(x, y));
            }
        }
        crate::png::encode_rgba(self.width as u32, self.height as u32, &rgba)
    }
}

fn gradient_at(stops: &[GradientStop], t: f32) -> Px {
    let first = &stops[0];
    let last = &stops[stops.len() - 1];
    if t <= first.at {
        return premul(first.color, 1.0);
    }
    if t >= last.at {
        return premul(last.color, 1.0);
    }
    for pair in stops.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        if t >= a.at && t <= b.at {
            let span = b.at - a.at;
            let k = if span <= 0.0 { 1.0 } else { (t - a.at) / span };
            let (pa, pb) = (premul(a.color, 1.0), premul(b.color, 1.0));
            return Px(std::array::from_fn(|i| pa.0[i] + (pb.0[i] - pa.0[i]) * k));
        }
    }
    premul(last.color, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect {
            x,
            y,
            width: w,
            height: h,
        }
    }

    #[test]
    fn reset_releases_memory_and_argb_output_is_premultiplied_bgra() {
        let mut c = Canvas::new(2000, 2000, 1.0, Rgba::WHITE);
        c.reset(10, 10, 1.0, Rgba::new(1.0, 0.0, 0.0, 0.5));
        assert!(c.data.capacity() <= 200, "{}", c.data.capacity());
        let mut out = Vec::with_capacity(4_000_000);
        c.write_argb8888(&mut out);
        assert_eq!(out.len(), 400);
        assert!(out.capacity() < 4_000_000);
        assert_eq!(&out[..4], &[0, 0, 128, 128]);
    }
    #[test]
    fn fills_are_exact_inside_and_absent_outside() {
        let mut c = Canvas::new(20, 20, 1.0, Rgba::WHITE);
        c.draw_item(&Item::Fill {
            rect: r(5.0, 5.0, 10.0, 10.0),
            radii: Radii::default(),
            color: Rgba::new(1.0, 0.0, 0.0, 1.0),
        });
        assert_eq!(c.pixel(10, 10), [255, 0, 0, 255]);
        assert_eq!(c.pixel(4, 10), [255, 255, 255, 255]);
        assert_eq!(c.pixel(15, 10), [255, 255, 255, 255]);
    }

    #[test]
    fn rounded_corners_cut_the_corner_pixel() {
        let mut c = Canvas::new(20, 20, 1.0, Rgba::TRANSPARENT);
        c.draw_item(&Item::Fill {
            rect: r(0.0, 0.0, 20.0, 20.0),
            radii: Radii([8.0; 4]),
            color: Rgba::BLACK,
        });
        assert_eq!(c.pixel(0, 0)[3], 0);
        assert_eq!(c.pixel(10, 10)[3], 255);
        let edge = c.pixel(1, 3)[3];
        assert!(edge > 0 && edge < 255, "{edge}");
    }

    #[test]
    fn hidpi_scales_geometry() {
        let mut c = Canvas::new(20, 20, 2.0, Rgba::TRANSPARENT);
        c.draw_item(&Item::Fill {
            rect: r(0.0, 0.0, 5.0, 5.0),
            radii: Radii::default(),
            color: Rgba::BLACK,
        });
        assert_eq!(c.pixel(9, 9)[3], 255);
        assert_eq!(c.pixel(10, 10)[3], 0);
    }

    #[test]
    fn borders_draw_a_ring_with_per_side_colours() {
        let mut c = Canvas::new(20, 20, 1.0, Rgba::TRANSPARENT);
        let red = Rgba::new(1.0, 0.0, 0.0, 1.0);
        let blue = Rgba::new(0.0, 0.0, 1.0, 1.0);
        c.draw_item(&Item::Border {
            rect: r(0.0, 0.0, 20.0, 20.0),
            radii: Radii::default(),
            widths: [2.0, 2.0, 2.0, 2.0],
            colors: [red, blue, red, blue],
        });
        assert_eq!(c.pixel(10, 0), [255, 0, 0, 255]);
        assert_eq!(c.pixel(19, 10), [0, 0, 255, 255]);
        assert_eq!(c.pixel(10, 10)[3], 0);
    }

    #[test]
    fn clips_and_layers() {
        let mut c = Canvas::new(20, 20, 1.0, Rgba::WHITE);
        c.draw_item(&Item::PushClip {
            rect: r(0.0, 0.0, 10.0, 20.0),
            radii: Radii::default(),
        });
        c.draw_item(&Item::PushLayer { opacity: 0.5 });
        c.draw_item(&Item::Fill {
            rect: r(0.0, 0.0, 20.0, 20.0),
            radii: Radii::default(),
            color: Rgba::BLACK,
        });
        c.draw_item(&Item::PopLayer);
        c.draw_item(&Item::PopClip);
        assert_eq!(c.pixel(5, 5), [128, 128, 128, 255]);
        assert_eq!(c.pixel(15, 5), [255, 255, 255, 255]);
    }

    #[test]
    fn outer_shadows_stay_outside_the_box_and_fade() {
        let mut c = Canvas::new(40, 40, 1.0, Rgba::TRANSPARENT);
        let rect = r(10.0, 10.0, 20.0, 20.0);
        c.draw_item(&Item::Shadow {
            rect,
            radii: Radii::default(),
            blur: 8.0,
            color: Rgba::BLACK,
            inset: false,
            clip: rect,
            clip_radii: Radii::default(),
        });
        assert_eq!(c.pixel(20, 20)[3], 0);
        let near = c.pixel(9, 20)[3];
        let far = c.pixel(3, 20)[3];
        assert!(near > far && far > 0, "{near} {far}");
    }

    #[test]
    fn gradients_interpolate_in_premultiplied_space() {
        let mut c = Canvas::new(10, 1, 1.0, Rgba::TRANSPARENT);
        c.draw_item(&Item::LinearGradient {
            rect: r(0.0, 0.0, 10.0, 1.0),
            radii: Radii::default(),
            angle_deg: 90.0,
            stops: vec![
                GradientStop {
                    color: Rgba::new(1.0, 0.0, 0.0, 1.0),
                    at: 0.0,
                },
                GradientStop {
                    color: Rgba::new(0.0, 0.0, 1.0, 0.0),
                    at: 1.0,
                },
            ],
        });
        let mid = c.pixel(5, 0);
        assert_eq!(mid[0], 255, "{mid:?}");
        assert_eq!(mid[2], 0, "{mid:?}");
        assert!(c.pixel(0, 0)[3] > c.pixel(9, 0)[3]);
    }

    fn reference(items: &[Item], w: usize, h: usize) -> Vec<Px> {
        let mut out = vec![Px::default(); w * h];
        let mut clip_stack: Vec<Vec<f32>> = Vec::new();
        for item in items {
            match item {
                Item::PushClip { rect, radii } => {
                    let shape = Shape::new(*rect, *radii, 1.0);
                    let mask = (0..w * h)
                        .map(|i| {
                            let parent = clip_stack.last().map_or(1.0, |m| m[i]);
                            parent * shape.coverage((i % w) as f32 + 0.5, (i / w) as f32 + 0.5)
                        })
                        .collect();
                    clip_stack.push(mask);
                }
                Item::PopClip => {
                    clip_stack.pop();
                }
                Item::Fill { rect, radii, color } => {
                    let shape = Shape::new(*rect, *radii, 1.0);
                    for (i, d) in out.iter_mut().enumerate() {
                        let clip = clip_stack.last().map_or(1.0, |m| m[i]);
                        let c = shape.coverage((i % w) as f32 + 0.5, (i / w) as f32 + 0.5) * clip;
                        if c > 0.0 {
                            over(d, premul(*color, c));
                        }
                    }
                }
                Item::Border {
                    rect,
                    radii,
                    widths,
                    colors,
                } => {
                    let outer = Shape::new(*rect, *radii, 1.0);
                    let inner = Shape {
                        x: outer.x + widths[3],
                        y: outer.y + widths[0],
                        w: outer.w - widths[1] - widths[3],
                        h: outer.h - widths[0] - widths[2],
                        r: radii.shrink(widths[0], widths[1], widths[2], widths[3]).0,
                    };
                    for (i, d) in out.iter_mut().enumerate() {
                        let (x, y) = ((i % w) as f32 + 0.5, (i / w) as f32 + 0.5);
                        let clip = clip_stack.last().map_or(1.0, |m| m[i]);
                        let ring = outer.coverage(x, y) * (1.0 - inner.coverage(x, y)) * clip;
                        if ring > 0.0 {
                            over(d, premul(colors[0], ring));
                        }
                    }
                }
                _ => unreachable!(),
            }
        }
        out
    }

    #[test]
    fn fast_paths_match_a_plain_per_pixel_reference() {
        let red = Rgba::new(0.9, 0.1, 0.2, 0.8);
        let blue = Rgba::new(0.1, 0.2, 0.9, 1.0);
        let items = vec![
            Item::Fill {
                rect: r(0.3, 0.7, 47.2, 38.9),
                radii: Radii([6.5, 0.0, 11.0, 3.0]),
                color: blue,
            },
            Item::PushClip {
                rect: r(4.0, 3.0, 40.0, 30.0),
                radii: Radii::default(),
            },
            Item::PushClip {
                rect: r(6.25, 5.5, 33.0, 26.0),
                radii: Radii([9.0; 4]),
            },
            Item::Border {
                rect: r(2.5, 2.5, 41.0, 31.0),
                radii: Radii([8.0; 4]),
                widths: [1.5, 1.5, 1.5, 1.5],
                colors: [red; 4],
            },
            Item::Fill {
                rect: r(10.4, 9.6, 20.0, 12.0),
                radii: Radii([4.0; 4]),
                color: red,
            },
            Item::PopClip,
            Item::Fill {
                rect: r(0.0, 0.0, 48.0, 6.5),
                radii: Radii::default(),
                color: red,
            },
            Item::PopClip,
            Item::Border {
                rect: r(1.0, 14.0, 4.0, 20.0),
                radii: Radii([3.7; 4]),
                widths: [1.0; 4],
                colors: [red; 4],
            },
            Item::Border {
                rect: r(6.0, 30.0, 2.0, 2.0),
                radii: Radii::default(),
                widths: [1.0; 4],
                colors: [blue; 4],
            },
            Item::Border {
                rect: r(20.0, 20.0, 27.5, 19.25),
                radii: Radii::default(),
                widths: [3.0, 1.0, 2.0, 4.0],
                colors: [blue; 4],
            },
        ];
        let (w, h) = (48, 40);
        let mut c = Canvas::new(w, h, 1.0, Rgba::TRANSPARENT);
        c.draw(&DisplayList {
            items: items.clone(),
            hits: Vec::new(),
            warnings: Vec::new(),
        });
        let want = reference(&items, w, h);
        for (i, (got, want)) in c.data.iter().zip(&want).enumerate() {
            for ch in 0..4 {
                assert!(
                    (got.0[ch] - want.0[ch]).abs() < 1e-5,
                    "pixel {} {} channel {ch}: {:?} vs {:?}",
                    i % w,
                    i / w,
                    got,
                    want
                );
            }
        }
    }
}
