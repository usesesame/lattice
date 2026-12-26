use crate::text::GlyphRun;
use crate::transform::{Matrix, PIXEL_STEPS, quarter_pixel};
use skrifa::instance::{LocationRef, NormalizedCoord, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::{FontRef, GlyphId, MetadataProvider};
use std::collections::HashMap;
use std::rc::Rc;
use zeno::{Command, Mask, Point};

const MAX_CACHED_GLYPHS: usize = 8192;
const MAX_MOVED_GLYPHS: usize = 4096;
pub const MAX_GLYPH_PPEM: f32 = 2048.0;
pub const SUBPIXEL_STEPS: f32 = 4.0;

pub struct GlyphMask {
    pub left: i32,
    pub top: i32,
    pub width: usize,
    pub height: usize,
    pub coverage: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum FontCoords {
    Inline([i16; 4], u8),
    Heap(Box<[i16]>),
}

impl FontCoords {
    pub(crate) fn from_slice(coords: &[i16]) -> Self {
        if coords.len() <= 4 {
            let mut buf = [0i16; 4];
            buf[..coords.len()].copy_from_slice(coords);
            Self::Inline(buf, coords.len() as u8)
        } else {
            Self::Heap(coords.to_vec().into_boxed_slice())
        }
    }
}

pub(crate) fn canonical_f32_bits(v: f32) -> u32 {
    if v == 0.0 {
        0.0f32.to_bits()
    } else {
        v.to_bits()
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct GlyphKey {
    font: u64,
    index: u32,
    glyph: u32,
    ppem: u32,
    coords: FontCoords,
    skew: u32,
    embolden: bool,
    step: u8,
}

impl GlyphKey {
    fn new(run: &GlyphRun, glyph: u32, ppem: f32, step: u8) -> GlyphKey {
        GlyphKey {
            font: run.font.data.id(),
            index: run.font.index,
            glyph,
            ppem: canonical_f32_bits(ppem),
            coords: FontCoords::from_slice(&run.coords),
            skew: canonical_f32_bits(run.skew.unwrap_or(0.0)),
            embolden: run.embolden,
            step,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct MovedKey {
    glyph: GlyphKey,
    linear: [u32; 4],
    step: [u8; 2],
}

pub(crate) struct Moved {
    pub(crate) base: (f32, f32),
    pub(crate) step: [u8; 2],
    pub(crate) linear: [u32; 4],
    matrix: Matrix,
}

impl Moved {
    pub(crate) fn new(device: Matrix, x: f32, y: f32) -> Option<Moved> {
        let (x, y) = device.point(x, y);
        let (base_x, step_x) = quarter_pixel(f64::from(x))?;
        let (base_y, step_y) = quarter_pixel(f64::from(y))?;
        let mut matrix = device;
        matrix.0[4] = f64::from(step_x) / PIXEL_STEPS;
        matrix.0[5] = f64::from(step_y) / PIXEL_STEPS;
        let [a, b, c, d, ..] = device.0.map(|v| canonical_f32_bits(v as f32));
        Some(Moved {
            base: (base_x, base_y),
            step: [step_x, step_y],
            linear: [a, b, c, d],
            matrix,
        })
    }
}

#[derive(Default)]
pub struct GlyphCache {
    masks: HashMap<GlyphKey, Option<Rc<GlyphMask>>>,
    moved: HashMap<MovedKey, Option<Rc<GlyphMask>>>,
}

struct ZenoPen {
    commands: Vec<Command>,
    dx: f32,
    slant: f32,
}

impl ZenoPen {
    fn point(&self, x: f32, y: f32) -> Point {
        Point::new(x + y * self.slant + self.dx, -y)
    }
}

impl OutlinePen for ZenoPen {
    fn move_to(&mut self, x: f32, y: f32) {
        let p = self.point(x, y);
        self.commands.push(Command::MoveTo(p));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let p = self.point(x, y);
        self.commands.push(Command::LineTo(p));
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        let (c, p) = (self.point(cx0, cy0), self.point(x, y));
        self.commands.push(Command::QuadTo(c, p));
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        let (a, b, p) = (self.point(cx0, cy0), self.point(cx1, cy1), self.point(x, y));
        self.commands.push(Command::CurveTo(a, b, p));
    }

    fn close(&mut self) {
        self.commands.push(Command::Close);
    }
}

impl GlyphCache {
    pub fn clear(&mut self) {
        self.masks.clear();
        self.moved.clear();
    }

    pub(crate) fn moved_mask(
        &mut self,
        run: &GlyphRun,
        glyph: u32,
        ppem: f32,
        moved: &Moved,
    ) -> Option<Rc<GlyphMask>> {
        let key = MovedKey {
            glyph: GlyphKey::new(run, glyph, ppem, 0),
            linear: moved.linear,
            step: moved.step,
        };
        if let Some(found) = self.moved.get(&key) {
            return found.clone();
        }
        if self.moved.len() >= MAX_MOVED_GLYPHS {
            self.moved.clear();
        }
        let mask = transformed(run, glyph, ppem, moved.matrix);
        self.moved.insert(key, mask.clone());
        mask
    }

    pub fn mask(
        &mut self,
        run: &GlyphRun,
        glyph: u32,
        ppem: f32,
        step: u8,
    ) -> Option<Rc<GlyphMask>> {
        if !ppem.is_finite() || ppem <= 0.0 || ppem > MAX_GLYPH_PPEM {
            return None;
        }
        let key = GlyphKey::new(run, glyph, ppem, step);
        if let Some(found) = self.masks.get(&key) {
            return found.clone();
        }
        if self.masks.len() >= MAX_CACHED_GLYPHS {
            self.masks.clear();
        }
        let mask = rasterize(run, glyph, ppem, f32::from(step) / SUBPIXEL_STEPS, None).map(Rc::new);
        self.masks.insert(key, mask.clone());
        mask
    }
}

fn transformed(run: &GlyphRun, glyph: u32, ppem: f32, m: Matrix) -> Option<Rc<GlyphMask>> {
    let [a, b, c, d, e, f] = m.0.map(|v| v as f32);
    let extent = ppem * (a.abs() + c.abs()).max(b.abs() + d.abs());
    if !extent.is_finite() || extent <= 0. || extent > MAX_GLYPH_PPEM || ppem > MAX_GLYPH_PPEM {
        return None;
    }
    rasterize(
        run,
        glyph,
        ppem,
        0.,
        Some(zeno::Transform::new(a, b, c, d, e, f)),
    )
    .map(Rc::new)
}
fn rasterize(
    run: &GlyphRun,
    glyph: u32,
    ppem: f32,
    dx: f32,
    transform: Option<zeno::Transform>,
) -> Option<GlyphMask> {
    let font = FontRef::from_index(run.font.data.data(), run.font.index).ok()?;
    let outline = font.outline_glyphs().get(GlyphId::new(glyph))?;
    let coords: Vec<NormalizedCoord> = run
        .coords
        .iter()
        .map(|c| NormalizedCoord::from_bits(*c))
        .collect();
    let slant = run
        .skew
        .filter(|s| s.is_finite())
        .map_or(0.0, |s| s.clamp(-45.0, 45.0).to_radians().tan());
    let mut pen = ZenoPen {
        commands: Vec::new(),
        dx,
        slant,
    };
    outline
        .draw(
            DrawSettings::unhinted(Size::new(ppem), LocationRef::new(&coords)),
            &mut pen,
        )
        .ok()?;
    if pen.commands.is_empty() {
        return None;
    }
    let (coverage, placement) = Mask::new(&pen.commands).transform(transform).render();
    let (width, height) = (placement.width as usize, placement.height as usize);
    if width == 0 || height == 0 {
        return None;
    }
    let mut mask = GlyphMask {
        left: placement.left,
        top: placement.top,
        width,
        height,
        coverage,
    };
    if run.embolden {
        embolden(&mut mask, (ppem / 24.0).round().max(1.0) as usize);
    }
    Some(mask)
}

fn embolden(mask: &mut GlyphMask, by: usize) {
    let width = mask.width + by;
    let mut out = vec![0u8; width * mask.height];
    for y in 0..mask.height {
        for x in 0..mask.width {
            let c = mask.coverage[y * mask.width + x];
            for k in 0..=by {
                let o = &mut out[y * width + x + k];
                *o = (*o).max(c);
            }
        }
    }
    mask.width = width;
    mask.coverage = out;
}

pub(crate) struct LineMetrics {
    pub ascent: f32,
    pub underline: Option<f32>,
}

pub(crate) fn line_metrics(run: &GlyphRun) -> Option<LineMetrics> {
    if !run.size.is_finite() || run.size <= 0.0 || run.size > MAX_GLYPH_PPEM {
        return None;
    }
    let font = FontRef::from_index(run.font.data.data(), run.font.index).ok()?;
    let coords: Vec<NormalizedCoord> = run
        .coords
        .iter()
        .map(|c| NormalizedCoord::from_bits(*c))
        .collect();
    let m = font.metrics(Size::new(run.size), LocationRef::new(&coords));
    Some(LineMetrics {
        ascent: m.ascent,
        underline: m.underline.map(|d| d.thickness),
    })
}
