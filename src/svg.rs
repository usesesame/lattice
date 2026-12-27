pub mod data;
mod picture;
use crate::layout::Rect;
use crate::style::computed::ComputedStyle;
use crate::style::value::Rgba;
use crate::transform::Matrix;
pub use picture::MAX_PICTURE_SIDE;
pub(crate) use picture::{Picture, Placed};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;
use zeno::{ArcSize, ArcSweep, Command, Mask, PathBuilder, Point, Transform};

pub const MAX_PATH_BYTES: usize = 8192;
pub const MAX_SEGMENTS: usize = 1024;
pub const MAX_SHAPES: usize = 64;
pub const MAX_COORD: f32 = 100_000.0;
pub const MAX_STROKE_WIDTH: f32 = 100_000.0;
pub const MAX_EXTENT: f32 = 2048.0;
const MAX_DEVICE_COORD: f32 = 1_000_000.0;
const STROKE_UNITS_PER_PIXEL: f32 = 64.0;
const DOT: f32 = 0.02;
const MITER_LIMIT: f32 = 4.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SvgError {
    Syntax(usize),
    TooLong,
    TooManySegments,
    TooManyShapes,
    OutOfRange,
    Negative,
    ViewBox,
    Picture,
}

impl std::fmt::Display for SvgError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SvgError::Syntax(at) => write!(f, "invalid path data at byte {at}"),
            SvgError::TooLong => write!(f, "path data is longer than {MAX_PATH_BYTES} bytes"),
            SvgError::TooManySegments => write!(f, "path has more than {MAX_SEGMENTS} segments"),
            SvgError::TooManyShapes => write!(f, "graphic has more than {MAX_SHAPES} shapes"),
            SvgError::OutOfRange => write!(f, "a coordinate is not finite or exceeds {MAX_COORD}"),
            SvgError::Negative => f.write_str("a size or radius is negative"),
            SvgError::ViewBox => f.write_str("the view box needs a finite positive size"),
            SvgError::Picture => write!(
                f,
                "a picture needs sides from 1 to {MAX_PICTURE_SIDE} and four bytes for each pixel"
            ),
        }
    }
}

impl std::error::Error for SvgError {}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Segment {
    Move(f32, f32),
    Line(f32, f32),
    Quad([f32; 4]),
    Cubic([f32; 6]),
    Arc {
        rx: f32,
        ry: f32,
        rotation: f32,
        large: bool,
        sweep: bool,
        x: f32,
        y: f32,
    },
    Close,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Path {
    segments: Vec<Segment>,
}

impl Path {
    pub fn parse(data: &str) -> Result<Path, SvgError> {
        if data.len() > MAX_PATH_BYTES {
            return Err(SvgError::TooLong);
        }
        Parser::new(data).run().map(|segments| Path { segments })
    }

    pub fn segments(&self) -> &[Segment] {
        &self.segments
    }
}

fn coord(v: f32) -> Result<f32, SvgError> {
    if v.is_finite() && v.abs() <= MAX_COORD {
        Ok(v)
    } else {
        Err(SvgError::OutOfRange)
    }
}

struct Parser<'a> {
    src: &'a [u8],
    at: usize,
    out: Vec<Segment>,
    current: (f32, f32),
    start: (f32, f32),
    last_cubic: Option<(f32, f32)>,
    last_quad: Option<(f32, f32)>,
}

impl<'a> Parser<'a> {
    fn new(data: &'a str) -> Self {
        Parser {
            src: data.as_bytes(),
            at: 0,
            out: Vec::new(),
            current: (0.0, 0.0),
            start: (0.0, 0.0),
            last_cubic: None,
            last_quad: None,
        }
    }

    fn peek(&self) -> Option<u8> {
        self.src.get(self.at).copied()
    }

    fn skip_space(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r' | b'\x0c')) {
            self.at += 1;
        }
    }

    fn separator(&mut self) {
        self.skip_space();
        if self.peek() == Some(b',') {
            self.at += 1;
            self.skip_space();
        }
    }

    fn starts_number(&self) -> bool {
        matches!(self.peek(), Some(b'0'..=b'9' | b'.' | b'-' | b'+'))
    }

    fn digits(&mut self) -> usize {
        let from = self.at;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.at += 1;
        }
        self.at - from
    }

    fn number(&mut self) -> Result<f32, SvgError> {
        let from = self.at;
        if matches!(self.peek(), Some(b'-' | b'+')) {
            self.at += 1;
        }
        let whole = self.digits();
        let mut fraction = 0;
        if self.peek() == Some(b'.') {
            self.at += 1;
            fraction = self.digits();
        }
        if whole == 0 && fraction == 0 {
            return Err(SvgError::Syntax(from));
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            let mark = self.at;
            self.at += 1;
            if matches!(self.peek(), Some(b'-' | b'+')) {
                self.at += 1;
            }
            if self.digits() == 0 {
                return Err(SvgError::Syntax(mark));
            }
        }
        let text =
            std::str::from_utf8(&self.src[from..self.at]).map_err(|_| SvgError::Syntax(from))?;
        let value: f32 = text.parse().map_err(|_| SvgError::Syntax(from))?;
        if !value.is_finite() {
            return Err(SvgError::OutOfRange);
        }
        Ok(value)
    }

    fn arg(&mut self, first: bool) -> Result<f32, SvgError> {
        if !first {
            self.separator();
        }
        self.number()
    }

    fn flag(&mut self) -> Result<bool, SvgError> {
        self.separator();
        let at = self.at;
        match self.peek() {
            Some(b'0') => {
                self.at += 1;
                Ok(false)
            }
            Some(b'1') => {
                self.at += 1;
                Ok(true)
            }
            _ => Err(SvgError::Syntax(at)),
        }
    }

    fn point(&mut self, relative: bool, first: bool) -> Result<(f32, f32), SvgError> {
        let x = self.arg(first)?;
        let y = self.arg(false)?;
        let (x, y) = if relative {
            (self.current.0 + x, self.current.1 + y)
        } else {
            (x, y)
        };
        Ok((coord(x)?, coord(y)?))
    }

    fn push(&mut self, s: Segment) -> Result<(), SvgError> {
        if self.out.len() >= MAX_SEGMENTS {
            return Err(SvgError::TooManySegments);
        }
        self.out.push(s);
        Ok(())
    }

    fn run(mut self) -> Result<Vec<Segment>, SvgError> {
        self.skip_space();
        if !matches!(self.peek(), Some(b'M' | b'm')) {
            return Err(SvgError::Syntax(self.at));
        }
        while let Some(letter) = self.peek() {
            let at = self.at;
            self.at += 1;
            self.skip_space();
            let relative = letter.is_ascii_lowercase();
            match letter.to_ascii_uppercase() {
                b'Z' => {
                    self.push(Segment::Close)?;
                    self.current = self.start;
                    self.last_cubic = None;
                    self.last_quad = None;
                }
                b'M' | b'L' | b'H' | b'V' | b'C' | b'S' | b'Q' | b'T' | b'A' => {
                    let mut kind = letter.to_ascii_uppercase();
                    let mut first = true;
                    loop {
                        self.segment(kind, relative, first)?;
                        if kind == b'M' {
                            kind = b'L';
                        }
                        first = false;
                        let mark = self.at;
                        self.separator();
                        let comma = self.src[mark..self.at].contains(&b',');
                        if !self.starts_number() {
                            if comma {
                                return Err(SvgError::Syntax(mark));
                            }
                            break;
                        }
                    }
                }
                _ => return Err(SvgError::Syntax(at)),
            }
            self.skip_space();
        }
        Ok(self.out)
    }

    fn segment(&mut self, kind: u8, relative: bool, first: bool) -> Result<(), SvgError> {
        let (cx, cy) = self.current;
        let segment = match kind {
            b'M' => {
                let p = self.point(relative, first)?;
                self.start = p;
                Segment::Move(p.0, p.1)
            }
            b'L' => {
                let p = self.point(relative, first)?;
                Segment::Line(p.0, p.1)
            }
            b'H' => {
                let x = self.arg(first)?;
                Segment::Line(coord(if relative { cx + x } else { x })?, cy)
            }
            b'V' => {
                let y = self.arg(first)?;
                Segment::Line(cx, coord(if relative { cy + y } else { y })?)
            }
            b'C' => {
                let a = self.point(relative, first)?;
                let b = self.point(relative, false)?;
                let p = self.point(relative, false)?;
                Segment::Cubic([a.0, a.1, b.0, b.1, p.0, p.1])
            }
            b'S' => {
                let a = self
                    .last_cubic
                    .map_or((cx, cy), |(x, y)| (2.0 * cx - x, 2.0 * cy - y));
                let b = self.point(relative, first)?;
                let p = self.point(relative, false)?;
                Segment::Cubic([coord(a.0)?, coord(a.1)?, b.0, b.1, p.0, p.1])
            }
            b'Q' => {
                let a = self.point(relative, first)?;
                let p = self.point(relative, false)?;
                Segment::Quad([a.0, a.1, p.0, p.1])
            }
            b'T' => {
                let a = self
                    .last_quad
                    .map_or((cx, cy), |(x, y)| (2.0 * cx - x, 2.0 * cy - y));
                let p = self.point(relative, first)?;
                Segment::Quad([coord(a.0)?, coord(a.1)?, p.0, p.1])
            }
            _ => {
                let rx = coord(self.arg(first)?.abs())?;
                let ry = coord(self.arg(false)?.abs())?;
                let rotation = self.arg(false)?;
                let large = self.flag()?;
                let sweep = self.flag()?;
                let p = self.point(relative, false)?;
                if rx == 0.0 || ry == 0.0 {
                    Segment::Line(p.0, p.1)
                } else {
                    Segment::Arc {
                        rx,
                        ry,
                        rotation: rotation % 360.0,
                        large,
                        sweep,
                        x: p.0,
                        y: p.1,
                    }
                }
            }
        };
        self.last_cubic = None;
        self.last_quad = None;
        match segment {
            Segment::Move(x, y) | Segment::Line(x, y) | Segment::Arc { x, y, .. } => {
                self.current = (x, y)
            }
            Segment::Cubic([_, _, bx, by, x, y]) => {
                self.last_cubic = Some((bx, by));
                self.current = (x, y);
            }
            Segment::Quad([ax, ay, x, y]) => {
                self.last_quad = Some((ax, ay));
                self.current = (x, y);
            }
            Segment::Close => {}
        }
        self.push(segment)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Paint {
    None,
    CurrentColor,
    Color(Rgba),
}

impl Paint {
    fn resolve(self, current: Rgba) -> Option<Rgba> {
        match self {
            Paint::None => None,
            Paint::CurrentColor => Some(current),
            Paint::Color(c) => Some(c),
        }
        .filter(|c| !c.is_transparent())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
pub enum LineCap {
    #[default]
    Butt,
    Round,
    Square,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
pub enum LineJoin {
    #[default]
    Miter,
    Round,
    Bevel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
pub enum ShapeRendering {
    #[default]
    Auto,
    GeometricPrecision,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewBox {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

impl ViewBox {
    pub fn new(x: f32, y: f32, width: f32, height: f32) -> Result<ViewBox, SvgError> {
        let ok = |v: f32| v.is_finite() && v.abs() <= MAX_COORD;
        if !(ok(x) && ok(y) && ok(width) && ok(height) && width > 0.0 && height > 0.0) {
            return Err(SvgError::ViewBox);
        }
        Ok(ViewBox {
            x,
            y,
            width,
            height,
        })
    }

    pub fn rect(&self) -> Rect {
        Rect {
            x: self.x,
            y: self.y,
            width: self.width,
            height: self.height,
        }
    }

    pub fn ratio(&self) -> f32 {
        self.width / self.height
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Fit {
    #[default]
    Meet,
    Stretch,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Geometry {
    Path(Path),
    Circle {
        cx: f32,
        cy: f32,
        r: f32,
    },
    Rect {
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        rx: f32,
        ry: f32,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    geometry: Geometry,
    fill: Option<Paint>,
    stroke: Option<Paint>,
}

impl Shape {
    fn new(geometry: Geometry) -> Shape {
        Shape {
            geometry,
            fill: None,
            stroke: None,
        }
    }

    pub fn path(data: &str) -> Result<Shape, SvgError> {
        Path::parse(data).map(|p| Shape::new(Geometry::Path(p)))
    }

    pub fn circle(cx: f32, cy: f32, r: f32) -> Result<Shape, SvgError> {
        let (cx, cy, r) = (coord(cx)?, coord(cy)?, coord(r)?);
        if r < 0.0 {
            return Err(SvgError::Negative);
        }
        Ok(Shape::new(Geometry::Circle { cx, cy, r }))
    }

    pub fn rect(
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        rx: Option<f32>,
        ry: Option<f32>,
    ) -> Result<Shape, SvgError> {
        let (x, y, width, height) = (coord(x)?, coord(y)?, coord(width)?, coord(height)?);
        let rx = rx.map(coord).transpose()?;
        let ry = ry.map(coord).transpose()?;
        if width < 0.0 || height < 0.0 || rx.is_some_and(|r| r < 0.0) || ry.is_some_and(|r| r < 0.0)
        {
            return Err(SvgError::Negative);
        }
        let (rx, ry) = match (rx, ry) {
            (Some(a), Some(b)) => (a, b),
            (Some(a), None) | (None, Some(a)) => (a, a),
            (None, None) => (0.0, 0.0),
        };
        Ok(Shape::new(Geometry::Rect {
            x,
            y,
            width,
            height,
            rx: rx.min(width / 2.0),
            ry: ry.min(height / 2.0),
        }))
    }

    pub fn fill(mut self, paint: Paint) -> Shape {
        self.fill = Some(paint);
        self
    }

    pub fn stroke(mut self, paint: Paint) -> Shape {
        self.stroke = Some(paint);
        self
    }

    pub fn geometry(&self) -> &Geometry {
        &self.geometry
    }

    pub fn own_fill(&self) -> Option<Paint> {
        self.fill
    }

    pub fn own_stroke(&self) -> Option<Paint> {
        self.stroke
    }

    fn hash_into(&self, h: &mut DefaultHasher) {
        let f = |h: &mut DefaultHasher, v: f32| {
            let v = if v == 0.0 { 0.0f32 } else { v };
            v.to_bits().hash(h);
        };
        let paint = |h: &mut DefaultHasher, p: Option<Paint>| match p {
            None => 0u8.hash(h),
            Some(Paint::None) => 1u8.hash(h),
            Some(Paint::CurrentColor) => 2u8.hash(h),
            Some(Paint::Color(c)) => {
                3u8.hash(h);
                for v in [c.r, c.g, c.b, c.a] {
                    f(h, v);
                }
            }
        };
        paint(h, self.fill);
        paint(h, self.stroke);
        match &self.geometry {
            Geometry::Circle { cx, cy, r } => {
                0u8.hash(h);
                for v in [*cx, *cy, *r] {
                    f(h, v);
                }
            }
            Geometry::Rect {
                x,
                y,
                width,
                height,
                rx,
                ry,
            } => {
                1u8.hash(h);
                for v in [*x, *y, *width, *height, *rx, *ry] {
                    f(h, v);
                }
            }
            Geometry::Path(p) => {
                2u8.hash(h);
                for s in &p.segments {
                    std::mem::discriminant(s).hash(h);
                    match *s {
                        Segment::Move(x, y) | Segment::Line(x, y) => {
                            f(h, x);
                            f(h, y);
                        }
                        Segment::Quad(v) => v.iter().for_each(|v| f(h, *v)),
                        Segment::Cubic(v) => v.iter().for_each(|v| f(h, *v)),
                        Segment::Arc {
                            rx,
                            ry,
                            rotation,
                            large,
                            sweep,
                            x,
                            y,
                        } => {
                            for v in [rx, ry, rotation, x, y] {
                                f(h, v);
                            }
                            large.hash(h);
                            sweep.hash(h);
                        }
                        Segment::Close => {}
                    }
                }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Graphic {
    view_box: ViewBox,
    fit: Fit,
    picture: Option<Arc<Picture>>,
    shapes: Vec<Shape>,
    fingerprint: u64,
}

impl Graphic {
    fn named(mut self) -> Graphic {
        let mut h = DefaultHasher::new();
        let b = self.view_box;
        for v in [b.x, b.y, b.width, b.height] {
            let bits = if v == 0.0 {
                0.0f32.to_bits()
            } else {
                v.to_bits()
            };
            bits.hash(&mut h);
        }
        (self.fit == Fit::Meet).hash(&mut h);
        self.picture.as_ref().map(|p| p.fingerprint()).hash(&mut h);
        for s in &self.shapes {
            s.hash_into(&mut h);
        }
        self.fingerprint = h.finish();
        self
    }

    pub fn new(view_box: ViewBox) -> Graphic {
        Graphic {
            view_box,
            fit: Fit::Meet,
            picture: None,
            shapes: Vec::new(),
            fingerprint: 0,
        }
        .named()
    }

    pub fn picture(width: u32, height: u32, rgba: &[u8]) -> Result<Graphic, SvgError> {
        let picture = Picture::new(width, height, rgba)?;
        let mut graphic = Graphic::new(ViewBox::new(0.0, 0.0, width as f32, height as f32)?);
        graphic.picture = Some(Arc::new(picture));
        Ok(graphic.named())
    }

    pub fn fit(mut self, fit: Fit) -> Graphic {
        self.fit = fit;
        self.named()
    }

    pub fn with(mut self, shape: Shape) -> Result<Graphic, SvgError> {
        if self.shapes.len() >= MAX_SHAPES {
            return Err(SvgError::TooManyShapes);
        }
        self.shapes.push(shape);
        Ok(self.named())
    }

    pub fn path(self, data: &str) -> Result<Graphic, SvgError> {
        self.with(Shape::path(data)?)
    }

    pub fn circle(self, cx: f32, cy: f32, r: f32) -> Result<Graphic, SvgError> {
        self.with(Shape::circle(cx, cy, r)?)
    }

    pub fn rect(
        self,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        rx: f32,
    ) -> Result<Graphic, SvgError> {
        self.with(Shape::rect(x, y, width, height, Some(rx), None)?)
    }

    pub fn view_box(&self) -> ViewBox {
        self.view_box
    }

    pub fn fitting(&self) -> Fit {
        self.fit
    }

    pub fn shapes(&self) -> &[Shape] {
        &self.shapes
    }

    pub fn fingerprint(&self) -> u64 {
        self.fingerprint
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StrokePaint {
    pub color: Rgba,
    pub width: f32,
    pub cap: LineCap,
    pub join: LineJoin,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShapePaint {
    pub fill: Option<Rgba>,
    pub stroke: Option<StrokePaint>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Drawing {
    pub graphic: Arc<Graphic>,
    pub map: Matrix,
    pub paints: Vec<ShapePaint>,
}

impl Drawing {
    pub fn is_blank(&self) -> bool {
        self.graphic.picture.is_none()
            && self
                .paints
                .iter()
                .all(|p| p.fill.is_none() && p.stroke.is_none())
    }

    pub(crate) fn placed_picture(&self, device: Matrix) -> Option<(&Picture, Placed)> {
        let picture = self.graphic.picture.as_deref()?;
        Some((picture, picture.place(device)?))
    }
}

pub fn viewport_map(view_box: ViewBox, fit: Fit, content: Rect) -> Option<Matrix> {
    if !(content.width > 0.0 && content.height > 0.0)
        || ![content.x, content.y, content.width, content.height]
            .iter()
            .all(|v| v.is_finite())
    {
        return None;
    }
    let sx = content.width as f64 / view_box.width as f64;
    let sy = content.height as f64 / view_box.height as f64;
    let (sx, sy) = match fit {
        Fit::Meet => (sx.min(sy), sx.min(sy)),
        Fit::Stretch => (sx, sy),
    };
    let tx = content.x as f64 + (content.width as f64 - view_box.width as f64 * sx) / 2.0
        - view_box.x as f64 * sx;
    let ty = content.y as f64 + (content.height as f64 - view_box.height as f64 * sy) / 2.0
        - view_box.y as f64 * sy;
    Some(Matrix([sx, 0.0, 0.0, sy, tx, ty]))
}

pub fn resolve(graphic: &Arc<Graphic>, style: &ComputedStyle, content: Rect) -> Option<Drawing> {
    let map = viewport_map(
        graphic.view_box,
        style.object_fit.unwrap_or(graphic.fit),
        content,
    )?;
    let width = if style.stroke_width.is_finite() {
        style.stroke_width.clamp(0.0, MAX_STROKE_WIDTH)
    } else {
        0.0
    };
    let paints = graphic
        .shapes
        .iter()
        .map(|shape| ShapePaint {
            fill: shape.fill.unwrap_or(style.fill).resolve(style.color),
            stroke: shape
                .stroke
                .unwrap_or(style.stroke)
                .resolve(style.color)
                .filter(|_| width > 0.0)
                .map(|color| StrokePaint {
                    color,
                    width,
                    cap: style.stroke_linecap,
                    join: style.stroke_linejoin,
                }),
        })
        .collect();
    Some(Drawing {
        graphic: graphic.clone(),
        map,
        paints,
    })
}

#[derive(Clone, Copy)]
pub(crate) enum Ink {
    Fill,
    Stroke(StrokePaint),
}

pub(crate) struct InkMask {
    pub left: i32,
    pub top: i32,
    pub width: usize,
    pub height: usize,
    pub coverage: Vec<u8>,
}

pub(crate) struct Prepared {
    commands: Vec<Command>,
    transform: Transform,
    stroke: Option<StrokePaint>,
    scale: f32,
}

impl Prepared {
    fn style(&self) -> zeno::Style<'static> {
        match self.stroke {
            None => zeno::Fill::NonZero.into(),
            Some(s) => {
                let mut st = zeno::Stroke::new(s.width * self.scale);
                st.cap(match s.cap {
                    LineCap::Butt => zeno::Cap::Butt,
                    LineCap::Round => zeno::Cap::Round,
                    LineCap::Square => zeno::Cap::Square,
                })
                .join(match s.join {
                    LineJoin::Miter => zeno::Join::Miter,
                    LineJoin::Round => zeno::Join::Round,
                    LineJoin::Bevel => zeno::Join::Bevel,
                })
                .miter_limit(MITER_LIMIT);
                st.into()
            }
        }
    }

    fn exact_bounds(&self) -> Option<(f32, f32, f32, f32)> {
        let b = zeno::bounds(&self.commands, self.style(), Some(self.transform));
        let r = (b.min.x, b.min.y, b.max.x, b.max.y);
        [r.0, r.1, r.2, r.3]
            .iter()
            .all(|v| v.is_finite() && v.abs() <= MAX_DEVICE_COORD)
            .then_some(r)
    }

    pub(crate) fn bounds(&self) -> Option<(f32, f32, f32, f32)> {
        let (x0, y0, x1, y1) = self.exact_bounds()?;
        let (x0, y0, x1, y1) = (x0.floor(), y0.floor(), x1.ceil(), y1.ceil());
        (x1 > x0 && y1 > y0 && x1 - x0 <= MAX_EXTENT && y1 - y0 <= MAX_EXTENT)
            .then_some((x0, y0, x1, y1))
    }

    pub(crate) fn mask(&self, bounds: (f32, f32, f32, f32)) -> InkMask {
        let (x0, y0, x1, y1) = bounds;
        let (width, height) = ((x1 - x0) as usize, (y1 - y0) as usize);
        let mut coverage = vec![0u8; width * height];
        Mask::new(&self.commands)
            .style(self.style())
            .transform(Some(self.transform))
            .size(width as u32, height as u32)
            .offset(zeno::Vector::new(-x0, -y0))
            .render_into(&mut coverage, None);
        InkMask {
            left: x0 as i32,
            top: y0 as i32,
            width,
            height,
            coverage,
        }
    }
}

fn subpath_is_dot(commands: &[Command]) -> Option<Point> {
    if commands.len() < 2 {
        return None;
    }
    let mut points = commands.iter().flat_map(|c| match *c {
        Command::MoveTo(p) | Command::LineTo(p) => vec![p],
        Command::QuadTo(a, p) => vec![a, p],
        Command::CurveTo(a, b, p) => vec![a, b, p],
        Command::Close => vec![],
    });
    let first = points.next()?;
    let (mut x0, mut y0, mut x1, mut y1) = (first.x, first.y, first.x, first.y);
    for p in points {
        x0 = x0.min(p.x);
        y0 = y0.min(p.y);
        x1 = x1.max(p.x);
        y1 = y1.max(p.y);
    }
    (x1 - x0 < DOT && y1 - y0 < DOT).then_some(first)
}

fn outline(geometry: &Geometry, k: f32, dots: bool) -> Vec<Command> {
    let mut out: Vec<Command> = Vec::new();
    let p = |x: f32, y: f32| Point::new(x * k, y * k);
    match geometry {
        Geometry::Circle { cx, cy, r } => {
            if *r > 0.0 {
                out.add_circle(p(*cx, *cy), r * k);
            }
        }
        Geometry::Rect {
            x,
            y,
            width,
            height,
            rx,
            ry,
        } => {
            if *width > 0.0 && *height > 0.0 {
                if *rx > 0.0 && *ry > 0.0 {
                    out.add_round_rect(p(*x, *y), width * k, height * k, rx * k, ry * k);
                } else {
                    out.add_rect(p(*x, *y), width * k, height * k);
                }
            }
        }
        Geometry::Path(path) => {
            let mut start = 0;
            for s in &path.segments {
                match *s {
                    Segment::Move(x, y) => {
                        finish_subpath(&mut out, start, dots);
                        start = out.len();
                        out.move_to(p(x, y));
                    }
                    Segment::Line(x, y) => {
                        out.line_to(p(x, y));
                    }
                    Segment::Quad([a, b, x, y]) => {
                        out.quad_to(p(a, b), p(x, y));
                    }
                    Segment::Cubic([a, b, c, d, x, y]) => {
                        out.curve_to(p(a, b), p(c, d), p(x, y));
                    }
                    Segment::Arc {
                        rx,
                        ry,
                        rotation,
                        large,
                        sweep,
                        x,
                        y,
                    } => {
                        out.arc_to(
                            rx * k,
                            ry * k,
                            zeno::Angle::from_degrees(rotation),
                            if large {
                                ArcSize::Large
                            } else {
                                ArcSize::Small
                            },
                            if sweep {
                                ArcSweep::Positive
                            } else {
                                ArcSweep::Negative
                            },
                            p(x, y),
                        );
                    }
                    Segment::Close => {
                        out.close();
                    }
                }
            }
            finish_subpath(&mut out, start, dots);
        }
    }
    out
}

fn finish_subpath(out: &mut Vec<Command>, start: usize, dots: bool) {
    if !dots || start >= out.len() {
        return;
    }
    if let Some(at) = subpath_is_dot(&out[start..]) {
        out.truncate(start);
        out.push(Command::MoveTo(at));
        out.push(Command::LineTo(Point::new(at.x + DOT, at.y)));
    }
}

pub(crate) fn prepare(shape: &Shape, ink: Ink, device: Matrix) -> Option<Prepared> {
    device.inverse()?;
    let [a, b, c, d, e, f] = device.0;
    let scale = ((a * d - b * c).abs().sqrt() as f32) * STROKE_UNITS_PER_PIXEL;
    if !(scale.is_finite() && scale > 0.0) {
        return None;
    }
    let stroke = match ink {
        Ink::Fill => None,
        Ink::Stroke(s) => Some(s),
    };
    let dots = stroke.is_some_and(|s| s.cap != LineCap::Butt);
    let commands = outline(&shape.geometry, scale, dots);
    if commands.is_empty() {
        return None;
    }
    let k = scale as f64;
    let transform = Transform::new(
        (a / k) as f32,
        (b / k) as f32,
        (c / k) as f32,
        (d / k) as f32,
        e as f32,
        f as f32,
    );
    Some(Prepared {
        commands,
        transform,
        stroke,
        scale,
    })
}

pub(crate) fn indexed_inks(drawing: &Drawing) -> impl Iterator<Item = (usize, &Shape, Ink, Rgba)> {
    drawing
        .graphic
        .shapes
        .iter()
        .zip(&drawing.paints)
        .enumerate()
        .flat_map(|(shape_index, (shape, paint))| {
            let fill = paint.fill.map(|c| (shape_index, shape, Ink::Fill, c));
            let stroke = paint
                .stroke
                .map(|s| (shape_index, shape, Ink::Stroke(s), s.color));
            fill.into_iter().chain(stroke)
        })
}

pub(crate) fn inks(drawing: &Drawing) -> impl Iterator<Item = (&Shape, Ink, Rgba)> {
    indexed_inks(drawing).map(|(_, shape, kind, color)| (shape, kind, color))
}

pub fn local_ink(drawing: &Drawing) -> Option<Rect> {
    let mut ink = drawing.graphic.picture.as_ref().map(|picture| {
        let r = drawing.map.bounds(picture.area());
        (r.x, r.y, r.x + r.width, r.y + r.height)
    });
    for (shape, kind, _) in inks(drawing) {
        let Some(r) = prepare(shape, kind, drawing.map).and_then(|p| p.exact_bounds()) else {
            continue;
        };
        ink = Some(ink.map_or(r, |i| {
            (i.0.min(r.0), i.1.min(r.1), i.2.max(r.2), i.3.max(r.3))
        }));
    }
    ink.map(|(x0, y0, x1, y1)| Rect {
        x: x0,
        y: y0,
        width: x1 - x0,
        height: y1 - y0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(d: &str) -> Result<Vec<Segment>, SvgError> {
        Path::parse(d).map(|p| p.segments)
    }

    #[test]
    fn relative_commands_and_implicit_repeats_become_absolute() {
        assert_eq!(
            parse("m9 5 7 7-7 7").unwrap(),
            [
                Segment::Move(9.0, 5.0),
                Segment::Line(16.0, 12.0),
                Segment::Line(9.0, 19.0)
            ]
        );
        assert_eq!(
            parse("M8 14h.01M12 14h.01").unwrap(),
            [
                Segment::Move(8.0, 14.0),
                Segment::Line(8.01, 14.0),
                Segment::Move(12.0, 14.0),
                Segment::Line(12.01, 14.0)
            ]
        );
        assert_eq!(
            parse("M1.5.5.5-1e1").unwrap(),
            [Segment::Move(1.5, 0.5), Segment::Line(0.5, -10.0)]
        );
    }

    #[test]
    fn closing_returns_to_the_subpath_start_for_relative_moves() {
        assert_eq!(
            parse("M4 8.5h16v11H4zm-1-4h18").unwrap(),
            [
                Segment::Move(4.0, 8.5),
                Segment::Line(20.0, 8.5),
                Segment::Line(20.0, 19.5),
                Segment::Line(4.0, 19.5),
                Segment::Close,
                Segment::Move(3.0, 4.5),
                Segment::Line(21.0, 4.5)
            ]
        );
    }

    #[test]
    fn smooth_curves_reflect_only_after_curves() {
        let s = parse("M2.7 12s3.2-5.5 9.3-5.5S21.3 12 21.3 12").unwrap();
        assert_eq!(s[1], Segment::Cubic([2.7, 12.0, 5.9, 6.5, 12.0, 6.5]));
        assert_eq!(s[2], Segment::Cubic([18.1, 6.5, 21.3, 12.0, 21.3, 12.0]));
    }

    #[test]
    fn arcs_keep_their_parameters_and_packed_flags() {
        let s = parse("M12 3.5a13.5 13.5 0 0 1 0 17A2 2 0 1016 6").unwrap();
        assert_eq!(
            s[1],
            Segment::Arc {
                rx: 13.5,
                ry: 13.5,
                rotation: 0.0,
                large: false,
                sweep: true,
                x: 12.0,
                y: 20.5
            }
        );
        assert_eq!(
            s[2],
            Segment::Arc {
                rx: 2.0,
                ry: 2.0,
                rotation: 0.0,
                large: true,
                sweep: false,
                x: 16.0,
                y: 6.0
            }
        );
        assert_eq!(
            parse("M0 0a0 2 0 0 1 4 4").unwrap()[1],
            Segment::Line(4.0, 4.0)
        );
    }

    #[test]
    fn malformed_paths_are_rejected_whole_with_an_offset_only() {
        for (d, at) in [
            ("", 0),
            ("L5 5", 0),
            ("M1 2 L3", 7),
            ("M1 2 C1 2 3", 11),
            ("M1 2 3", 6),
            ("M1 2,", 4),
            ("M1 2 x", 5),
            ("M1 2a1 1 0 2 1 3 3", 11),
            ("M,1 2", 1),
            ("M1e 2", 2),
            ("M1 2z3 4", 5),
            ("M- 2", 1),
        ] {
            assert_eq!(parse(d), Err(SvgError::Syntax(at)), "{d:?}");
        }
        assert_eq!(parse("M1e39 0"), Err(SvgError::OutOfRange));
        assert_eq!(parse("M100001 0"), Err(SvgError::OutOfRange));
        assert_eq!(parse("M99999 0h2"), Err(SvgError::OutOfRange));
        let long = format!("M0 0{}", "h1".repeat(MAX_SEGMENTS));
        assert_eq!(parse(&long), Err(SvgError::TooManySegments));
        assert_eq!(
            parse(&" ".repeat(MAX_PATH_BYTES + 1)),
            Err(SvgError::TooLong)
        );
        let message = SvgError::Syntax(7).to_string();
        assert!(!message.contains("L3"), "{message}");
    }

    #[test]
    fn view_boxes_and_shapes_reject_bad_sizes() {
        for (x, y, w, h) in [
            (0.0, 0.0, 0.0, 24.0),
            (0.0, 0.0, 24.0, -1.0),
            (f32::NAN, 0.0, 24.0, 24.0),
            (0.0, 0.0, f32::INFINITY, 24.0),
        ] {
            assert_eq!(ViewBox::new(x, y, w, h), Err(SvgError::ViewBox));
        }
        assert_eq!(Shape::circle(0.0, 0.0, -1.0), Err(SvgError::Negative));
        assert_eq!(
            Shape::rect(0.0, 0.0, -1.0, 2.0, None, None),
            Err(SvgError::Negative)
        );
        assert_eq!(Shape::circle(f32::NAN, 0.0, 1.0), Err(SvgError::OutOfRange));
        let mut g = Graphic::new(ViewBox::new(0.0, 0.0, 24.0, 24.0).unwrap());
        for _ in 0..MAX_SHAPES {
            g = g.circle(1.0, 1.0, 1.0).unwrap();
        }
        assert_eq!(g.circle(1.0, 1.0, 1.0), Err(SvgError::TooManyShapes));
    }

    #[test]
    fn meet_centres_the_view_box_and_stretch_fills_it() {
        let vb = ViewBox::new(0.0, 0.0, 24.0, 12.0).unwrap();
        let content = Rect {
            x: 10.0,
            y: 20.0,
            width: 18.0,
            height: 18.0,
        };
        let m = viewport_map(vb, Fit::Meet, content).unwrap();
        assert_eq!(m.point(0.0, 0.0), (10.0, 24.5));
        assert_eq!(m.point(24.0, 12.0), (28.0, 33.5));
        let s = viewport_map(vb, Fit::Stretch, content).unwrap();
        assert_eq!(s.point(24.0, 12.0), (28.0, 38.0));
        assert!(
            viewport_map(
                vb,
                Fit::Meet,
                Rect {
                    width: 0.0,
                    ..content
                }
            )
            .is_none()
        );
    }
}
