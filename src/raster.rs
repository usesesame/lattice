use crate::glyph::{GlyphCache, Moved, SUBPIXEL_STEPS};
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
    pub skipped_effects: usize,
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfaceInfo {
    pub width: usize,
    pub height: usize,
    pub scale: f32,
    pub background: Rgba,
}

impl SurfaceInfo {
    pub fn new(width: usize, height: usize, scale: f32, background: Rgba) -> SurfaceInfo {
        SurfaceInfo {
            width,
            height,
            scale,
            background,
        }
    }

    pub fn logical_size(&self) -> (f32, f32) {
        let s = if self.scale.is_finite() && self.scale > 0.0 {
            self.scale
        } else {
            1.0
        };
        (self.width as f32 / s, self.height as f32 / s)
    }

    pub fn full(&self) -> PixelRect {
        PixelRect {
            x: 0,
            y: 0,
            width: self.width,
            height: self.height,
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
}

fn graphic_ink_bounds(scale: f32, matrix: Matrix, d: &crate::svg::Drawing) -> Option<Rect> {
    if !(scale.is_finite() && scale > 0.0) {
        return None;
    }
    let device = InkMetrics::graphic_device(scale, matrix, d);
    let mut ink = d.placed_picture(device).map(|(_, placed)| placed.bounds());
    for (shape, kind, _) in crate::svg::inks(d) {
        let Some(r) = crate::svg::prepare(shape, kind, device).and_then(|p| p.bounds()) else {
            continue;
        };
        ink = Some(ink.map_or(r, |i| {
            (i.0.min(r.0), i.1.min(r.1), i.2.max(r.2), i.3.max(r.3))
        }));
    }
    ink.map(|(x0, y0, x1, y1)| Rect {
        x: x0 / scale,
        y: y0 / scale,
        width: (x1 - x0) / scale,
        height: (y1 - y0) / scale,
    })
}

pub struct InkMetrics<'a> {
    glyphs: &'a mut GlyphCache,
}

impl<'a> InkMetrics<'a> {
    pub fn new(glyphs: &'a mut GlyphCache) -> InkMetrics<'a> {
        InkMetrics { glyphs }
    }

    pub(crate) fn graphic_device(scale: f32, matrix: Matrix, d: &crate::svg::Drawing) -> Matrix {
        let s = scale as f64;
        let device = matrix
            .device(scale)
            .compose(Matrix([s, 0., 0., s, 0., 0.]))
            .compose(d.map);
        if matrix == Matrix::ID {
            device
        } else {
            device.on_quarter_pixels()
        }
    }

    pub fn graphic_ink(&self, scale: f32, matrix: Matrix, d: &crate::svg::Drawing) -> Option<Rect> {
        graphic_ink_bounds(scale, matrix, d)
    }

    pub(crate) fn place_glyph(
        &mut self,
        scale: f32,
        matrix: Matrix,
        ox: f32,
        oy: f32,
        run: &GlyphRun,
        g: &crate::text::PlacedGlyph,
    ) -> Option<(f32, f32, std::rc::Rc<crate::glyph::GlyphMask>)> {
        let gx = (ox + g.x) * scale;
        let gy = (oy + g.y) * scale;
        if !gx.is_finite() || !gy.is_finite() || gx.abs() > 1.0e7 || gy.abs() > 1.0e7 {
            return None;
        }
        if matrix != Matrix::ID {
            let device = matrix.device(scale);
            device.inverse()?;
            let moved = Moved::new(device, gx, gy)?;
            let mask = self
                .glyphs
                .moved_mask(run, g.id, run.size * scale, &moved)?;
            return Some((
                moved.base.0 + mask.left as f32,
                moved.base.1 + mask.top as f32,
                mask,
            ));
        }
        let base_x = gx.floor();
        let step = ((gx - base_x) * SUBPIXEL_STEPS)
            .floor()
            .clamp(0.0, SUBPIXEL_STEPS - 1.0) as u8;
        let base_y = gy.round();
        let mask = self.glyphs.mask(run, g.id, run.size * scale, step)?;
        Some((base_x + mask.left as f32, base_y + mask.top as f32, mask))
    }

    pub fn glyph_ink(
        &mut self,
        scale: f32,
        matrix: Matrix,
        ox: f32,
        oy: f32,
        run: &GlyphRun,
    ) -> Option<Rect> {
        if !(scale.is_finite() && scale > 0.0) {
            return None;
        }
        let mut ink: Option<(f32, f32, f32, f32)> = None;
        for g in &run.glyphs {
            let Some((x0, y0, mask)) = self.place_glyph(scale, matrix, ox, oy, run, g) else {
                continue;
            };
            let r = (x0, y0, x0 + mask.width as f32, y0 + mask.height as f32);
            ink = Some(ink.map_or(r, |i| {
                (i.0.min(r.0), i.1.min(r.1), i.2.max(r.2), i.3.max(r.3))
            }));
        }
        ink.map(|(x0, y0, x1, y1)| Rect {
            x: x0 / scale,
            y: y0 / scale,
            width: (x1 - x0) / scale,
            height: (y1 - y0) / scale,
        })
    }

    pub(crate) fn ink_gaps(
        &mut self,
        scale: f32,
        matrix: Matrix,
        rect: Rect,
        (ox, oy, runs): &(f32, f32, Vec<GlyphRun>),
    ) -> Vec<(f32, f32)> {
        if !(scale.is_finite() && scale > 0.0) {
            return Vec::new();
        }
        let top = (rect.y * scale).round();
        let bottom = ((rect.y + rect.height) * scale).round();
        let mut gaps = Vec::new();
        for run in runs {
            for g in &run.glyphs {
                let Some((x0, y0, mask)) = self.place_glyph(scale, matrix, *ox, *oy, run, g) else {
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
                    gaps.push((
                        (x0 + a as f32 - scale) / scale,
                        (x0 + b as f32 + 1.0 + scale) / scale,
                    ));
                }
            }
        }
        gaps
    }
}

type Span = (usize, usize, usize, usize);

fn is_empty((x0, y0, x1, y1): Span) -> bool {
    x0 >= x1 || y0 >= y1
}

fn join(a: Span, b: Span) -> Span {
    if is_empty(a) {
        b
    } else if is_empty(b) {
        a
    } else {
        (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3))
    }
}

struct Layer {
    below: Vec<Px>,
    effect: Option<Box<crate::paint::Effect>>,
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
    solid_x0: usize,
    solid_y0: usize,
    solid_x1: usize,
    solid_y1: usize,
    shapes: Vec<Shape>,
    mask: Option<Vec<f32>>,
}

impl Clip {
    fn rect(x0: usize, y0: usize, x1: usize, y1: usize) -> Clip {
        Clip {
            x0,
            y0,
            x1,
            y1,
            solid_x0: x0,
            solid_y0: y0,
            solid_x1: x1,
            solid_y1: y1,
            shapes: Vec::new(),
            mask: None,
        }
    }

    fn is_masked(&self) -> bool {
        self.mask.is_some() || !self.shapes.is_empty()
    }

    fn at(&self, x: usize, y: usize) -> f32 {
        if x < self.x0 || y < self.y0 || x >= self.x1 || y >= self.y1 {
            return 0.0;
        }
        if let Some(m) = &self.mask {
            return m[(y - self.y0) * (self.x1 - self.x0) + (x - self.x0)];
        }
        if x >= self.solid_x0 && x < self.solid_x1 && y >= self.solid_y0 && y < self.solid_y1 {
            return 1.0;
        }
        let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
        let mut cov = 1.0;
        for shape in &self.shapes {
            cov *= shape.coverage(px, py);
            if cov <= 0.0 {
                return 0.0;
            }
        }
        cov
    }
}

fn area_to_solid_pixels(a: Area) -> (usize, usize, usize, usize) {
    if a.x1 < a.x0 || a.y1 < a.y0 || a.x1 < 0.5 || a.y1 < 0.5 {
        return (0, 0, 0, 0);
    }
    let sx0 = (a.x0 - 0.5).ceil().max(0.0) as usize;
    let sy0 = (a.y0 - 0.5).ceil().max(0.0) as usize;
    let sx1 = ((a.x1 - 0.5).floor() + 1.0).max(0.0) as usize;
    let sy1 = ((a.y1 - 0.5).floor() + 1.0).max(0.0) as usize;
    if sx1 <= sx0 || sy1 <= sy0 {
        (0, 0, 0, 0)
    } else {
        (sx0, sy0, sx1, sy1)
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
        if a == 1. && b == 0. && c == 0. && d == 1. {
            return self.coverage(x, y);
        }
        if b == 0. && c == 0. && self.r == [0.; 4] {
            let span = |pos: f32, start: f32, len: f32, step: f32| {
                let abs_step = step.abs();
                if abs_step <= 1e-12 {
                    return if pos >= start && pos <= start + len {
                        1.
                    } else {
                        0.
                    };
                }
                let left = (start - pos) / abs_step;
                let right = (start + len - pos) / abs_step;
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

    fn has_flat_span(&self) -> bool {
        self.w > self.h && self.h > 0. && self.r == [self.r[0]; 4] && self.r[0] <= self.h * 0.5
    }

    fn in_flat_span(&self, x: f32) -> bool {
        let half = self.w * 0.5;
        (x - (self.x + half)).abs() - half <= -self.h * 0.5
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

    fn solid_pixels(&self) -> (usize, usize, usize, usize) {
        if self.w <= 0.0 || self.h <= 0.0 {
            return (0, 0, 0, 0);
        }
        if self.is_pixel_aligned_rect() {
            let x0 = self.x.round().max(0.0) as usize;
            let y0 = self.y.round().max(0.0) as usize;
            let x1 = (self.x + self.w).round().max(0.0) as usize;
            let y1 = (self.y + self.h).round().max(0.0) as usize;
            return if x1 <= x0 || y1 <= y0 {
                (0, 0, 0, 0)
            } else {
                (x0, y0, x1, y1)
            };
        }
        area_to_solid_pixels(self.solid())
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

fn convolve(weights: &[f32], at: usize, len: usize, sample: impl Fn(usize) -> Px) -> Px {
    let mirror = |i: isize| {
        let p = i.rem_euclid(2 * len as isize) as usize;
        p.min(2 * len - 1 - p)
    };
    let mut out = sample(at).0.map(|c| c * weights[0]);
    for (d, &weight) in weights.iter().enumerate().skip(1) {
        let a = sample(mirror(at as isize - d as isize));
        let b = sample(mirror(at as isize + d as isize));
        for (i, c) in out.iter_mut().enumerate() {
            *c += (a.0[i] + b.0[i]) * weight;
        }
    }
    Px(out)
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
            skipped_effects: 0,
            glyphs: GlyphCache::default(),
            background,
            stamp: next_stamp(),
        }
    }

    pub fn stamp(&self) -> u64 {
        self.stamp
    }

    pub fn surface_info(&self) -> SurfaceInfo {
        SurfaceInfo::new(self.width, self.height, self.scale, self.background)
    }

    pub fn ink_metrics(&mut self) -> InkMetrics<'_> {
        InkMetrics::new(&mut self.glyphs)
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
        self.surface_info().to_pixels(r)
    }

    pub fn full(&self) -> PixelRect {
        self.surface_info().full()
    }

    pub fn redraw(&mut self, list: &DisplayList, areas: &[PixelRect]) {
        let bg = premul(self.background, 1.0);
        let reach = (areas.len() > 1).then(|| self.reach_of_each(&list.items));
        for a in areas {
            let x1 = (a.x + a.width).min(self.width);
            let y1 = (a.y + a.height).min(self.height);
            if a.x >= x1 || a.y >= y1 {
                continue;
            }
            for y in a.y..y1 {
                self.data[y * self.width + a.x..y * self.width + x1].fill(bg);
            }
            self.clips.push(Clip::rect(a.x, a.y, x1, y1));
            self.clip_floor = self.clips.len();
            self.draw_list(&list.items, reach.as_deref());
            self.close_open();
        }
        self.stamp = next_stamp();
    }

    pub fn write_area_argb8888(&self, a: PixelRect, out: &mut Vec<u8>) {
        let c = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        out.clear();
        let x1 = (a.x + a.width).min(self.width);
        let y1 = (a.y + a.height).min(self.height);
        let x0 = a.x.min(x1);
        let y0 = a.y.min(y1);
        out.reserve((y1 - y0) * (x1 - x0) * 4);
        for y in y0..y1 {
            for Px([r, g, b, al]) in &self.data[y * self.width + x0..y * self.width + x1] {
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

    fn transformed_pixel_range(
        &self,
        matrix: Matrix,
        bounds: (f32, f32, f32, f32),
    ) -> (usize, usize, usize, usize) {
        if matrix == Matrix::ID {
            return self.pixel_range(bounds);
        }
        let m = matrix.device(self.scale);
        if m.inverse().is_none() {
            return (0, 0, 0, 0);
        }
        let (x, y, right, bottom) = bounds;
        let r = m.bounds(Rect {
            x,
            y,
            width: right - x,
            height: bottom - y,
        });
        self.pixel_range((r.x, r.y, r.x + r.width, r.y + r.height))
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
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let masked = self.clips.last().is_some_and(Clip::is_masked);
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
        self.draw_list(&list.items, None);
        self.close_open();
        self.stamp = next_stamp();
    }

    fn draw_list(&mut self, items: &[Item], reach: Option<&[Option<Span>]>) {
        let mut i = 0;
        while i < items.len() {
            if let Some(span) = reach.and_then(|reach| reach[i])
                && is_empty(self.clipped(span))
            {
                i += 1;
                continue;
            }
            if let Item::PushLayer { opacity } | Item::PushEffect { opacity, .. } = items[i]
                && let Some(end) = find_matching_pop_layer(items, i + 1)
            {
                if opacity <= 0.0 {
                    for item in &items[i + 1..end] {
                        if let Item::SetTransform(m) = item {
                            self.matrix = *m;
                        }
                    }
                    i = end + 1;
                    continue;
                }
                let inside = i + 1..end;
                let (span, end_matrix) =
                    self.layer_pixel_bounds(&items[inside.clone()], reach.map(|r| &r[inside]));
                let (lx0, ly0, lx1, ly1) = span;
                if is_empty(span) {
                    self.matrix = end_matrix;
                    i = end + 1;
                    continue;
                }
                let pixels = (lx1 - lx0).saturating_mul(ly1 - ly0);
                if (matches!(items[i], Item::PushEffect { .. })
                    || self.layers.iter().any(|l| l.effect.is_some()))
                    && (self.layers.len() >= 16
                        || self
                            .layers
                            .iter()
                            .fold(pixels, |n, l| n.saturating_add(l.below.len()))
                            > 16 * 1024 * 1024)
                {
                    self.skipped_effects += 1;
                    self.matrix = end_matrix;
                    i = end + 1;
                    continue;
                }
                self.push_layer_rect(lx0, ly0, lx1, ly1, opacity);
                if let Item::PushEffect { effect, .. } = &items[i] {
                    self.layers.last_mut().unwrap().effect = Some(effect.clone());
                }
                i += 1;
                continue;
            }
            self.draw_item(&items[i]);
            i += 1;
        }
    }

    fn push_layer_rect(&mut self, x0: usize, y0: usize, x1: usize, y1: usize, opacity: f32) {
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
            effect: None,
            x0,
            y0,
            x1,
            y1,
            opacity,
            clip_depth: self.clips.len(),
        });
    }

    fn clipped(&self, (x0, y0, x1, y1): Span) -> Span {
        self.clips.last().map_or((x0, y0, x1, y1), |c| {
            (x0.max(c.x0), y0.max(c.y0), x1.min(c.x1), y1.min(c.y1))
        })
    }

    fn reach(&mut self, item: &Item, matrix: Matrix) -> Option<Span> {
        let s = self.scale;
        let bounds = match item {
            Item::Backdrop { rect, radii, .. }
            | Item::Fill { rect, radii, .. }
            | Item::LinearGradient { rect, radii, .. }
            | Item::ConicGradient { rect, radii, .. }
            | Item::Border { rect, radii, .. } => Shape::new(*rect, *radii, s).bounds(1.0),
            Item::Decoration { rect, .. } => Shape::new(*rect, Radii::default(), s).bounds(1.0),
            Item::Shadow {
                rect,
                radii,
                blur,
                inset,
                clip,
                clip_radii,
                ..
            } => {
                if *inset {
                    Shape::new(*clip, *clip_radii, s).bounds(1.0)
                } else {
                    let sigma = (blur * s / 2.0).max(0.0);
                    Shape::new(*rect, *radii, s).bounds(3.0 * sigma + 1.0)
                }
            }
            Item::Glyphs { x, y, runs, .. } => {
                let previous = std::mem::replace(&mut self.matrix, matrix);
                let mut span = Span::default();
                for run in runs {
                    for g in &run.glyphs {
                        if let Some((gx0, gy0, mask)) = self.place_glyph(*x, *y, run, g) {
                            let (gx1, gy1) = (gx0 + mask.width as f32, gy0 + mask.height as f32);
                            span = join(span, self.pixel_range((gx0, gy0, gx1, gy1)));
                        }
                    }
                }
                self.matrix = previous;
                return Some(span);
            }
            Item::Graphic(d) => {
                let device = InkMetrics::graphic_device(s, matrix, d);
                let mut span = d
                    .placed_picture(device)
                    .map_or(Span::default(), |(_, placed)| {
                        self.pixel_range(placed.bounds())
                    });
                for (shape, kind, _) in crate::svg::inks(d) {
                    if let Some(bounds) =
                        crate::svg::prepare(shape, kind, device).and_then(|p| p.bounds())
                    {
                        span = join(span, self.pixel_range(bounds));
                    }
                }
                return Some(span);
            }
            Item::SetTransform(_)
            | Item::PushClip { .. }
            | Item::PopClip
            | Item::PushLayer { .. }
            | Item::PushEffect { .. }
            | Item::PopLayer
            | Item::Text { .. } => return None,
        };
        Some(self.transformed_pixel_range(matrix, bounds))
    }

    fn reach_of_each(&mut self, items: &[Item]) -> Vec<Option<Span>> {
        let mut matrix = self.matrix;
        items
            .iter()
            .map(|item| {
                if let Item::SetTransform(m) = item {
                    matrix = *m;
                }
                self.reach(item, matrix)
            })
            .collect()
    }

    fn layer_pixel_bounds(
        &mut self,
        items: &[Item],
        reach: Option<&[Option<Span>]>,
    ) -> (Span, Matrix) {
        let mut matrix = self.matrix;
        let mut span = Span::default();
        for (i, item) in items.iter().enumerate() {
            if let Item::SetTransform(m) = item {
                matrix = *m;
            }
            let reached = match reach {
                Some(reach) => reach[i].map(|known| self.clipped(known)),
                None => self.reach(item, matrix),
            };
            span = join(span, reached.unwrap_or_default());
        }
        (span, matrix)
    }

    fn close_open(&mut self) {
        while !self.layers.is_empty() {
            self.draw_item(&Item::PopLayer);
        }
        self.clips.clear();
        self.clip_floor = 0;
        self.matrix = Matrix::ID;
    }

    fn backdrop(&mut self, rect: Rect, radii: Radii, sigma: f32, own_layer: bool) {
        let shape = Shape::new(rect, radii, self.scale);
        let (x0, y0, x1, y1) = self.transformed_pixel_range(self.matrix, shape.bounds(0.));
        let (w, h) = (x1 - x0, y1 - y0);
        if w == 0 || h == 0 {
            return;
        }
        if w.saturating_mul(h) > crate::paint::MAX_BLUR_PIXELS {
            self.skipped_effects += 1;
            return;
        }
        let weights = crate::paint::blur_weights(sigma * self.scale);
        let source = self.layers.last().filter(|_| own_layer);
        let mut scratch = Vec::with_capacity(w * h);
        for y in y0..y1 {
            let row = if let Some(l) = source {
                if x0 < l.x0 || x1 > l.x1 || y < l.y0 || y >= l.y1 {
                    return;
                }
                let start = (y - l.y0) * (l.x1 - l.x0) + x0 - l.x0;
                &l.below[start..start + w]
            } else {
                &self.data[y * self.width + x0..y * self.width + x1]
            };
            for x in 0..w {
                scratch.push(convolve(&weights, x, w, |i| row[i]));
            }
        }
        let Some(inv) = self.matrix.device(self.scale).inverse() else {
            return;
        };
        for y in y0..y1 {
            for x in x0..x1 {
                let (px, py) = inv.point(x as f32 + 0.5, y as f32 + 0.5);
                if self.clip_at(x, y) < 0.5 || shape.transformed_coverage(px, py, Some(inv)) < 0.5 {
                    continue;
                }
                let color = convolve(&weights, y - y0, h, |i| scratch[i * w + x - x0]);
                self.data[y * self.width + x] = color;
            }
        }
    }

    fn draw_item(&mut self, item: &Item) {
        let s = self.scale;
        let m = self.matrix.device(s);
        let inv = m.inverse();
        let coverage = |shape: Shape, x: f32, y: f32| shape.transformed_coverage(x, y, inv);
        match item {
            Item::Backdrop {
                rect,
                radii,
                sigma,
                own_layer,
            } => self.backdrop(*rect, *radii, *sigma, *own_layer),
            Item::SetTransform(m) => self.matrix = *m,
            Item::Fill { rect, radii, color } => {
                if color.a <= 0.0 {
                    return;
                }
                let shape = Shape::new(*rect, *radii, s);
                let full = premul(*color, 1.0);
                let color = *color;
                if m == Matrix::ID {
                    let (x0, y0, x1, y1) = self.pixel_range(shape.bounds(1.0));
                    if x0 >= x1 || y0 >= y1 {
                        return;
                    }
                    let (mut sx0, mut sy0, mut sx1, mut sy1) = shape.solid_pixels();
                    sx0 = sx0.max(x0);
                    sy0 = sy0.max(y0);
                    sx1 = sx1.min(x1);
                    sy1 = sy1.min(y1);
                    if let Some(c) = self.clips.last() {
                        if c.mask.is_some() {
                            sx0 = 0;
                            sy0 = 0;
                            sx1 = 0;
                            sy1 = 0;
                        } else {
                            sx0 = sx0.max(c.solid_x0);
                            sy0 = sy0.max(c.solid_y0);
                            sx1 = sx1.min(c.solid_x1);
                            sy1 = sy1.min(c.solid_y1);
                        }
                    }
                    let has_solid = sx0 < sx1 && sy0 < sy1;
                    let opaque = full.0[3] >= 1.0;
                    let active_clip = self.clips.last();
                    let masked = active_clip.is_some_and(Clip::is_masked);
                    let solid = shape.solid();
                    let width = self.width;
                    let data = &mut self.data;
                    for y in y0..y1 {
                        let cy = y as f32 + 0.5;
                        let row_base = y * width;
                        let blend_range = |data: &mut [Px], start: usize, end: usize| {
                            for x in start..end {
                                let clip = if masked {
                                    active_clip.map_or(1.0, |c| c.at(x, y))
                                } else {
                                    1.0
                                };
                                if clip <= 0.0 {
                                    continue;
                                }
                                let px = x as f32 + 0.5;
                                let mut src = if solid.contains(px, cy) {
                                    full
                                } else {
                                    let c = shape.coverage(px, cy);
                                    if c <= 0.0 {
                                        continue;
                                    }
                                    premul(color, c)
                                };
                                if clip < 1.0 {
                                    src.0.iter_mut().for_each(|v| *v *= clip);
                                }
                                over(&mut data[row_base + x], src);
                            }
                        };
                        if has_solid && y >= sy0 && y < sy1 {
                            blend_range(data, x0, sx0);
                            let span = &mut data[row_base + sx0..row_base + sx1];
                            if opaque {
                                span.fill(full);
                            } else {
                                for dst in span {
                                    over(dst, full);
                                }
                            }
                            blend_range(data, sx1, x1);
                        } else {
                            blend_range(data, x0, x1);
                        }
                    }
                } else {
                    self.for_each(shape.bounds(1.0), None, |x, y| {
                        let c = coverage(shape, x, y);
                        (c > 0.0).then(|| premul(color, c))
                    });
                }
            }
            Item::ConicGradient {
                rect,
                radii,
                angle_deg,
                stops,
            }
            | Item::LinearGradient {
                rect,
                radii,
                angle_deg,
                stops,
            } => {
                if stops.is_empty() {
                    return;
                }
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
                    let t = if matches!(item, Item::ConicGradient { .. }) {
                        ((x - cx).atan2(cy - y).to_degrees() - angle_deg).rem_euclid(360.) / 360.
                    } else {
                        ((x - cx) * dx + (y - cy) * dy) / len.max(1e-3) + 0.5
                    };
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
                let hole = if !inset && clip.w > 0.0 && clip.h > 0.0 {
                    Some(clip.solid())
                } else if inset && shape.w > 0.0 && shape.h > 0.0 {
                    let max_r = shape.r.iter().fold(0.0f32, |a, b| a.max(*b));
                    let pad = max_r + if sigma < 0.01 { 0.5 } else { 3.2 * sigma + 0.5 };
                    let a = Area {
                        x0: shape.x + pad,
                        y0: shape.y + pad,
                        x1: shape.x + shape.w - pad,
                        y1: shape.y + shape.h - pad,
                    };
                    (a.x1 > a.x0 && a.y1 > a.y0).then_some(a)
                } else {
                    None
                };
                let sample = |x, y| {
                    let c = if inset {
                        (1.0 - soft(x, y)) * coverage(clip, x, y)
                    } else {
                        soft(x, y) * (1.0 - coverage(clip, x, y))
                    };
                    (c > 0.001).then(|| premul(color, c))
                };
                if m == Matrix::ID && shape.has_flat_span() && clip.has_flat_span() {
                    let mut row = None;
                    self.pixels(bounds, hole, |x, y| {
                        if !shape.in_flat_span(x) || !clip.in_flat_span(x) {
                            return sample(x, y);
                        }
                        if let Some((last, value)) = row
                            && last == y
                        {
                            return value;
                        }
                        let value = sample(x, y);
                        row = Some((y, value));
                        value
                    });
                } else {
                    self.for_each(bounds, hole, sample);
                }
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
                if x0 >= x1 || y0 >= y1 {
                    self.clips.push(Clip::rect(0, 0, 0, 0));
                    return;
                }
                let parent_has_mask = self.clips.last().is_some_and(|c| c.mask.is_some());
                if parent_has_mask || m != Matrix::ID {
                    let mut mask = Vec::with_capacity((x1 - x0) * (y1 - y0));
                    for y in y0..y1 {
                        for x in x0..x1 {
                            mask.push(
                                self.clip_at(x, y)
                                    * inv.map_or(0., |i| {
                                        let (px, py) = i.point(x as f32 + 0.5, y as f32 + 0.5);
                                        coverage(shape, px, py)
                                    }),
                            );
                        }
                    }
                    self.clips.push(Clip {
                        x0,
                        y0,
                        x1,
                        y1,
                        solid_x0: 0,
                        solid_y0: 0,
                        solid_x1: 0,
                        solid_y1: 0,
                        shapes: Vec::new(),
                        mask: Some(mask),
                    });
                } else {
                    let (mut sx0, mut sy0, mut sx1, mut sy1) = (x0, y0, x1, y1);
                    let mut shapes = Vec::new();
                    if let Some(parent) = self.clips.last() {
                        for &ps in &parent.shapes {
                            let (psx0, psy0, psx1, psy1) = ps.solid_pixels();
                            if !(psx0 <= x0 && psx1 >= x1 && psy0 <= y0 && psy1 >= y1) {
                                shapes.push(ps);
                                sx0 = sx0.max(psx0);
                                sy0 = sy0.max(psy0);
                                sx1 = sx1.min(psx1);
                                sy1 = sy1.min(psy1);
                            }
                        }
                    }
                    if !shape.is_pixel_aligned_rect() {
                        let (nsx0, nsy0, nsx1, nsy1) = shape.solid_pixels();
                        if !(nsx0 <= x0 && nsx1 >= x1 && nsy0 <= y0 && nsy1 >= y1) {
                            shapes.push(shape);
                            sx0 = sx0.max(nsx0);
                            sy0 = sy0.max(nsy0);
                            sx1 = sx1.min(nsx1);
                            sy1 = sy1.min(nsy1);
                        }
                    }
                    if sx1 <= sx0 || sy1 <= sy0 {
                        sx0 = 0;
                        sy0 = 0;
                        sx1 = 0;
                        sy1 = 0;
                    }
                    self.clips.push(Clip {
                        x0,
                        y0,
                        x1,
                        y1,
                        solid_x0: sx0,
                        solid_y0: sy0,
                        solid_x1: sx1,
                        solid_y1: sy1,
                        shapes,
                        mask: None,
                    });
                }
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
            Item::PushLayer { opacity } | Item::PushEffect { opacity, .. } => {
                let (x0, y0, x1, y1) = self
                    .clips
                    .last()
                    .map_or((0, 0, self.width, self.height), |c| {
                        (c.x0, c.y0, c.x1, c.y1)
                    });
                self.push_layer_rect(x0, y0, x1, y1, *opacity);
                if let Item::PushEffect { effect, .. } = item {
                    self.layers.last_mut().unwrap().effect = Some(effect.clone());
                }
            }
            Item::PopLayer => {
                if let Some(layer) = self.layers.pop() {
                    self.clips.truncate(layer.clip_depth);
                    let w = layer.x1 - layer.x0;
                    for y in layer.y0..layer.y1 {
                        let row =
                            &mut self.data[y * self.width + layer.x0..y * self.width + layer.x1];
                        let saved = &layer.below[(y - layer.y0) * w..(y - layer.y0 + 1) * w];
                        for (i, (d, b)) in row.iter_mut().zip(saved).enumerate() {
                            let mut src = *d;
                            if let Some(effect) = &layer.effect {
                                let alpha = effect.alpha(
                                    ((layer.x0 + i) as f32 + 0.5) / self.scale,
                                    (y as f32 + 0.5) / self.scale,
                                );
                                let a = src.0[3];
                                for channel in &mut src.0[..3] {
                                    *channel = (*channel * effect.brightness).min(a);
                                }
                                src.0.iter_mut().for_each(|v| *v *= alpha);
                            }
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
        InkMetrics::graphic_device(self.scale, self.matrix, d)
    }

    pub fn graphic_ink(&self, d: &crate::svg::Drawing) -> Option<Rect> {
        graphic_ink_bounds(self.scale, self.matrix, d)
    }

    fn draw_graphic(&mut self, d: &crate::svg::Drawing) {
        let device = self.graphic_device(d);
        if let Some((picture, placed)) = d.placed_picture(device) {
            let bounds = placed.bounds();
            let (x0, y0, x1, y1) = self.pixel_range(bounds);
            if x0 < x1 && y0 < y1 {
                let drawn = picture.draw(&placed);
                self.pixels(bounds, None, |px, py| {
                    let (x, y) = ((px - bounds.0) as usize, (py - bounds.1) as usize);
                    let pixel = drawn.get(y * placed.width + x)?;
                    (pixel[3] > 0).then(|| Px(pixel.map(|v| f32::from(v) / 255.0)))
                });
            }
        }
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
        let scale = self.scale;
        let matrix = self.matrix;
        InkMetrics::new(&mut self.glyphs).glyph_ink(scale, matrix, ox, oy, run)
    }

    fn place_glyph(
        &mut self,
        ox: f32,
        oy: f32,
        run: &GlyphRun,
        g: &crate::text::PlacedGlyph,
    ) -> Option<(f32, f32, std::rc::Rc<crate::glyph::GlyphMask>)> {
        let scale = self.scale;
        let matrix = self.matrix;
        InkMetrics::new(&mut self.glyphs).place_glyph(scale, matrix, ox, oy, run, g)
    }

    fn ink_gaps(&mut self, rect: Rect, ink: &(f32, f32, Vec<GlyphRun>)) -> Vec<(f32, f32)> {
        let scale = self.scale;
        let matrix = self.matrix;
        InkMetrics::new(&mut self.glyphs).ink_gaps(scale, matrix, rect, ink)
    }

    fn draw_run(&mut self, ox: f32, oy: f32, color: Rgba, run: &GlyphRun) {
        if color.a <= 0.0 {
            return;
        }
        let a_scale = color.a / 255.0;
        for g in &run.glyphs {
            let Some((x0, y0, mask)) = self.place_glyph(ox, oy, run, g) else {
                continue;
            };
            let bounds = (x0, y0, x0 + mask.width as f32, y0 + mask.height as f32);
            let (px0, py0, px1, py1) = self.pixel_range(bounds);
            if px0 >= px1 || py0 >= py1 {
                continue;
            }
            let clip_solid = self.clips.last().is_none_or(|c| {
                c.mask.is_none()
                    && px0 >= c.solid_x0
                    && px1 <= c.solid_x1
                    && py0 >= c.solid_y0
                    && py1 <= c.solid_y1
            });
            if clip_solid && x0.fract() == 0.0 && y0.fract() == 0.0 {
                let ox_i = x0 as isize;
                let oy_i = y0 as isize;
                let rx0 = px0.max(ox_i.max(0) as usize);
                let rx1 = px1.min((ox_i + mask.width as isize).max(0) as usize);
                if rx0 < rx1 {
                    let ix_start = (rx0 as isize - ox_i) as usize;
                    let span_len = rx1 - rx0;
                    for y in py0..py1 {
                        let iy = y as isize - oy_i;
                        if iy < 0 || iy as usize >= mask.height {
                            continue;
                        }
                        let mask_start = iy as usize * mask.width + ix_start;
                        let mask_slice = &mask.coverage[mask_start..mask_start + span_len];
                        let dst_start = y * self.width + rx0;
                        let dst_slice = &mut self.data[dst_start..dst_start + span_len];
                        for (dst, &c) in dst_slice.iter_mut().zip(mask_slice) {
                            if c != 0 {
                                let a = f32::from(c) * a_scale;
                                over(dst, Px([color.r * a, color.g * a, color.b * a, a]));
                            }
                        }
                    }
                }
            } else {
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
        self.skipped_effects = 0;
        self.background = background;
        self.stamp = next_stamp();
    }

    #[cfg(any(target_os = "windows", target_os = "macos", test))]
    pub(crate) fn write_xrgb8888(&self, out: &mut [u32]) {
        let channel = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
        for (pixel, Px([r, g, b, _])) in out.iter_mut().zip(&self.data) {
            *pixel = channel(*r) << 16 | channel(*g) << 8 | channel(*b);
        }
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

fn find_matching_pop_layer(items: &[Item], start: usize) -> Option<usize> {
    let mut depth = 1usize;
    for (idx, item) in items.iter().enumerate().skip(start) {
        match item {
            Item::PushLayer { .. } | Item::PushEffect { .. } => depth += 1,
            Item::PopLayer => {
                depth -= 1;
                if depth == 0 {
                    return Some(idx);
                }
            }
            _ => {}
        }
    }
    None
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
    fn desktop_buffer_uses_opaque_rgb_with_zero_high_byte() {
        let canvas = Canvas::new(2, 1, 1.0, Rgba::new(1.0, 0.5, 0.25, 1.0));
        let mut pixels = [u32::MAX; 2];
        canvas.write_xrgb8888(&mut pixels);
        assert_eq!(pixels, [0x00ff8040; 2]);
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

    #[test]
    fn inset_shadow_hole_matches_no_hole_per_pixel_reference() {
        let (w, h) = (64, 48);
        let color = Rgba::new(0.1, 0.2, 0.3, 0.65);
        for (blur, radii) in [
            (0.0f32, Radii([0.0; 4])),
            (4.0, Radii([6.0; 4])),
            (10.0, Radii([8.0, 4.0, 8.0, 4.0])),
        ] {
            let rect = r(4.0, 4.0, 56.0, 40.0);
            let item = Item::Shadow {
                rect,
                radii,
                blur,
                color,
                inset: true,
                clip: rect,
                clip_radii: radii,
            };
            let mut fast = Canvas::new(w, h, 1.0, Rgba::WHITE);
            fast.draw(&DisplayList {
                items: vec![item],
                hits: Vec::new(),
                warnings: Vec::new(),
            });
            let mut ref_c = Canvas::new(w, h, 1.0, Rgba::WHITE);
            let shape = Shape::new(rect, radii, 1.0);
            let clip = Shape::new(rect, radii, 1.0);
            let sigma = (blur / 2.0).max(0.0);
            ref_c.pixels(clip.bounds(1.0), None, |x, y| {
                let soft = if sigma < 0.01 {
                    shape.coverage(x, y)
                } else {
                    0.5 * (1.0 - erf(shape.sdf(x, y) / (sigma * std::f32::consts::SQRT_2)))
                };
                let c = (1.0 - soft) * clip.coverage(x, y);
                (c > 0.001).then(|| premul(color, c))
            });
            for y in 0..h {
                for x in 0..w {
                    assert_eq!(
                        fast.pixel(x, y),
                        ref_c.pixel(x, y),
                        "blur {blur} at {x},{y}"
                    );
                }
            }
        }
    }

    #[test]
    fn bounded_layers_and_analytical_nested_clips_match_full_clip_reference() {
        let (w, h) = (80, 60);
        let items = vec![
            Item::PushClip {
                rect: r(4.0, 4.0, 72.0, 52.0),
                radii: Radii([12.0; 4]),
            },
            Item::Fill {
                rect: r(0.0, 0.0, 80.0, 60.0),
                radii: Radii::default(),
                color: Rgba::new(0.95, 0.95, 0.98, 1.0),
            },
            Item::PushClip {
                rect: r(18.0, 18.0, 44.0, 24.0),
                radii: Radii::default(),
            },
            Item::PushLayer { opacity: 0.5 },
            Item::Fill {
                rect: r(22.0, 20.0, 18.0, 14.0),
                radii: Radii([4.0; 4]),
                color: Rgba::new(0.2, 0.4, 0.9, 1.0),
            },
            Item::PushLayer { opacity: 0.5 },
            Item::Fill {
                rect: r(28.0, 24.0, 16.0, 12.0),
                radii: Radii::default(),
                color: Rgba::new(0.9, 0.1, 0.1, 1.0),
            },
            Item::PopLayer,
            Item::PopLayer,
            Item::PushLayer { opacity: 0.0 },
            Item::Fill {
                rect: r(0.0, 0.0, 80.0, 60.0),
                radii: Radii::default(),
                color: Rgba::BLACK,
            },
            Item::PopLayer,
            Item::PopClip,
            Item::PushLayer { opacity: 0.6 },
            Item::SetTransform(Matrix([1.0, 0.0, 0.0, 1.0, 10.0, 5.0])),
            Item::Fill {
                rect: r(50.0, 35.0, 16.0, 12.0),
                radii: Radii([3.0; 4]),
                color: Rgba::new(0.1, 0.7, 0.3, 1.0),
            },
            Item::SetTransform(Matrix::ID),
            Item::PopLayer,
            Item::PopClip,
        ];
        let mut fast = Canvas::new(w, h, 1.0, Rgba::WHITE);
        fast.draw(&DisplayList {
            items: items.clone(),
            hits: Vec::new(),
            warnings: Vec::new(),
        });
        let mut full = Canvas::new(w, h, 1.0, Rgba::WHITE);
        for item in &items {
            full.draw_item(item);
        }
        full.close_open();
        for y in 0..h {
            for x in 0..w {
                assert_eq!(fast.pixel(x, y), full.pixel(x, y), "at {x},{y}");
            }
        }
    }
}
