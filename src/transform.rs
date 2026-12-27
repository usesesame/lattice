use crate::css::token::{Tok, comma_slices, words};
use crate::layout::Rect;
use crate::style::calc::CalcExpr;

pub(crate) const PIXEL_STEPS: f64 = 4.0;

pub(crate) fn quarter_pixel(v: f64) -> Option<(f32, u8)> {
    let quarters = (v * PIXEL_STEPS).round();
    let whole = (quarters / PIXEL_STEPS).floor();
    quarters
        .is_finite()
        .then_some((whole as f32, (quarters - whole * PIXEL_STEPS) as u8))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Matrix(pub [f64; 6]);

impl Matrix {
    pub const ID: Self = Self([1., 0., 0., 1., 0., 0.]);
    pub(crate) fn translate(x: f64, y: f64) -> Self {
        Self([1., 0., 0., 1., x, y])
    }
    fn rotate(deg: f64) -> Self {
        let (s, c) = (deg % 360.).to_radians().sin_cos();
        let snap = |v: f64| if v.abs() < 1e-15 { 0. } else { v };
        Self([snap(c), snap(s), -snap(s), snap(c), 0., 0.])
    }
    pub fn compose(self, child: Self) -> Self {
        let [a, b, c, d, e, f] = self.0;
        let [g, h, i, j, k, l] = child.0;
        Self([
            a * g + c * h,
            b * g + d * h,
            a * i + c * j,
            b * i + d * j,
            a * k + c * l + e,
            b * k + d * l + f,
        ])
    }
    pub fn device(mut self, s: f32) -> Self {
        self.0[4] *= s as f64;
        self.0[5] *= s as f64;
        self
    }
    pub fn inverse(self) -> Option<Self> {
        let [a, b, c, d, e, f] = self.0;
        let det = a * d - b * c;
        if det.abs() <= 8. * f64::EPSILON * ((a * d).abs() + (b * c).abs())
            || !det.is_finite()
            || self.0.iter().any(|v| !v.is_finite() || v.abs() > 1e15)
        {
            return None;
        }
        let m = Self([d, -b, -c, a, c * f - d * e, b * e - a * f].map(|v| v / det));
        m.0.iter().all(|v| v.is_finite()).then_some(m)
    }
    pub(crate) fn on_quarter_pixels(mut self) -> Self {
        for shift in &mut self.0[4..] {
            let quarters = (*shift * PIXEL_STEPS).round();
            if quarters.is_finite() {
                *shift = quarters / PIXEL_STEPS;
            }
        }
        self
    }
    pub fn point(self, x: f32, y: f32) -> (f32, f32) {
        let [a, b, c, d, e, f] = self.0;
        let (x, y) = (x as f64, y as f64);
        ((a * x + c * y + e) as f32, (b * x + d * y + f) as f32)
    }
    pub fn rounded_bounds(self, r: Rect, radii: crate::paint::Radii) -> Rect {
        if self == Self::ID || radii.is_zero() {
            return self.bounds(r);
        }
        let [a, b, c, d, e, f] = self.0;
        let support = |u: f64, v: f64| {
            let k = radii.0[match (u > 0., v > 0.) {
                (false, false) => 0,
                (true, false) => 1,
                (true, true) => 2,
                (false, true) => 3,
            }] as f64;
            u * r.x as f64
                + v * r.y as f64
                + u.max(0.) * r.width as f64
                + v.max(0.) * r.height as f64
                + k * (u.hypot(v) - u.abs() - v.abs())
        };
        let (left, top) = (-support(-a, -c), -support(-b, -d));
        Rect {
            x: (left + e) as f32,
            y: (top + f) as f32,
            width: (support(a, c) - left) as f32,
            height: (support(b, d) - top) as f32,
        }
    }
    pub fn bounds(self, r: Rect) -> Rect {
        if self == Self::ID {
            return r;
        }
        let (x, y) = self.point(r.x, r.y);
        let [a, b, c, d, ..] = self.0;
        let (w, h) = (r.width as f64, r.height as f64);
        Rect {
            x: x + ((a * w).min(0.) + (c * h).min(0.)) as f32,
            y: y + ((b * w).min(0.) + (d * h).min(0.)) as f32,
            width: (a.abs() * w + c.abs() * h) as f32,
            height: (b.abs() * w + d.abs() * h) as f32,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Length(f64, f64);
impl Length {
    fn parse(t: &Tok) -> Option<Self> {
        let l = match t {
            Tok::Number(0.) => Self::default(),
            Tok::Dim(v, u) if u == "px" => Self(*v as f64, 0.),
            Tok::Percent(v) => Self(0., *v as f64 / 100.),
            Tok::Func(n, v) => match CalcExpr::parse(n, v)? {
                CalcExpr::Linear { px, percent } => Self(px, percent / 100.),
                _ => return None,
            },
            _ => return None,
        };
        (l.0.is_finite() && l.1.is_finite()).then_some(l)
    }
    fn eval(self, basis: f32) -> f64 {
        self.0 + self.1 * basis as f64
    }
    fn mix(self, b: Self, p: f64) -> Self {
        Self(mix(self.0, b.0, p), mix(self.1, b.1, p))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Origin(Length, Length);
impl Default for Origin {
    fn default() -> Self {
        Self(Length(0., 0.5), Length(0., 0.5))
    }
}
impl Origin {
    pub fn parse(t: &[Tok]) -> Option<Self> {
        fn axis(t: &Tok, horizontal: bool) -> Option<Length> {
            let Tok::Ident(s) = t else {
                return Length::parse(t);
            };
            Some(Length(
                0.,
                match (s.to_ascii_lowercase().as_str(), horizontal) {
                    ("left", true) | ("top", false) => 0.,
                    ("right", true) | ("bottom", false) => 1.,
                    ("center", _) => 0.5,
                    _ => return None,
                },
            ))
        }
        let center = Length(0., 0.5);
        match words(t).as_slice() {
            [a] => axis(a, true)
                .map(|x| Self(x, center))
                .or_else(|| axis(a, false).map(|y| Self(center, y))),
            [a, b] => axis(a, true)
                .zip(axis(b, false))
                .or_else(|| {
                    if matches!((a, b), (Tok::Ident(_), Tok::Ident(_))) {
                        axis(b, true).zip(axis(a, false))
                    } else {
                        None
                    }
                })
                .map(|(x, y)| Self(x, y)),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Op {
    Translate(Length, Length),
    Scale(f64, f64),
    Rotate(f64),
    Skew(f64, f64),
    Matrix(Matrix, [f64; 4]),
}
use Op::{Rotate, Scale, Skew, Translate};

fn number(t: &Tok) -> Option<f64> {
    match t {
        Tok::Number(n) if n.is_finite() => Some(*n),
        _ => None,
    }
}
fn scale(t: &Tok) -> Option<f64> {
    match t {
        Tok::Percent(n) => Some(*n as f64 / 100.),
        _ => number(t),
    }
}
fn angle(t: &Tok) -> Option<f64> {
    match t {
        Tok::Number(0.) => Some(0.),
        Tok::Dim(n, u) if n.is_finite() => {
            let v = *n as f64;
            Some(match u.as_str() {
                "deg" => v,
                "grad" => v * 0.9,
                "turn" => v * 360.,
                "rad" => v.to_degrees(),
                _ => return None,
            })
        }
        _ => None,
    }
}

impl Op {
    fn parse(t: &Tok) -> Option<Self> {
        let Tok::Func(name, inner) = t else {
            return None;
        };
        let args = comma_slices(inner)
            .into_iter()
            .map(|a| match words(a).as_slice() {
                [t] => Some(*t),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()?;
        let zero = Length::default();
        Some(match (name.as_str(), args.as_slice()) {
            ("translate" | "translatex", [x]) => Translate(Length::parse(x)?, zero),
            ("translatey", [y]) => Translate(zero, Length::parse(y)?),
            ("translate", [x, y]) => Translate(Length::parse(x)?, Length::parse(y)?),
            ("scale", [a]) => Scale(scale(a)?, scale(a)?),
            ("scale", [a, b]) => Scale(scale(a)?, scale(b)?),
            ("scalex", [a]) => Scale(scale(a)?, 1.),
            ("scaley", [a]) => Scale(1., scale(a)?),
            ("rotate", [a]) => Rotate(angle(a)?),
            ("skew" | "skewx", [a]) => Skew(angle(a)?, 0.),
            ("skewy", [a]) => Skew(0., angle(a)?),
            ("skew", [a, b]) => Skew(angle(a)?, angle(b)?),
            ("matrix", [a, b, c, d, e, f]) => Op::Matrix(
                Matrix([
                    number(a)?,
                    number(b)?,
                    number(c)?,
                    number(d)?,
                    number(e)?,
                    number(f)?,
                ]),
                [0.; 4],
            ),
            _ => return None,
        })
    }
    fn identity(self) -> Self {
        match self {
            Translate(..) => Translate(Length::default(), Length::default()),
            Scale(..) => Scale(1., 1.),
            Rotate(_) => Rotate(0.),
            Skew(..) => Skew(0., 0.),
            Op::Matrix(..) => Op::Matrix(Matrix::ID, [0.; 4]),
        }
    }
    fn matrix(self, w: f32, h: f32) -> Matrix {
        match self {
            Translate(x, y) => Matrix::translate(x.eval(w), y.eval(h)),
            Scale(x, y) => Matrix([x, 0., 0., y, 0., 0.]),
            Rotate(a) => Matrix::rotate(a),
            Skew(x, y) => Matrix([
                1.,
                (y % 180.).to_radians().tan(),
                (x % 180.).to_radians().tan(),
                1.,
                0.,
                0.,
            ]),
            Op::Matrix(mut m, [a, b, c, d]) => {
                m.0[4] += a * w as f64 + c * h as f64;
                m.0[5] += b * w as f64 + d * h as f64;
                m
            }
        }
    }
}

fn mix(a: f64, b: f64, p: f64) -> f64 {
    a + (b - a) * p
}

fn rotation_arc(ink: Rect, k: f32, (x, y): (f32, f32), start: f64, end: f64) -> Rect {
    let lo = start.min(end).rem_euclid(360.).to_radians();
    let span = (start - end).abs().min(360.).to_radians();
    let mut left = f64::INFINITY;
    let mut right = f64::NEG_INFINITY;
    let mut top = f64::INFINITY;
    let mut bottom = f64::NEG_INFINITY;
    for dx in [ink.x + k - x, ink.x + ink.width - k - x] {
        for dy in [ink.y + k - y, ink.y + ink.height - k - y] {
            let (dx, dy) = (dx as f64, dy as f64);
            let radius = dx.hypot(dy);
            let angle = lo + dy.atan2(dx);
            let support = |axis: f64| {
                let offset = (axis - angle).rem_euclid(std::f64::consts::TAU);
                if offset <= span {
                    radius
                } else {
                    radius * offset.cos().max((offset - span).cos())
                }
            };
            use std::f64::consts::{FRAC_PI_2, PI};
            left = left.min(-support(PI));
            right = right.max(support(0.));
            top = top.min(-support(-FRAC_PI_2));
            bottom = bottom.max(support(FRAC_PI_2));
        }
    }
    Rect {
        x: x + left as f32 - k,
        y: y + top as f32 - k,
        width: (right - left) as f32 + 2. * k,
        height: (bottom - top) as f32 + 2. * k,
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Transform(Vec<Op>);
impl Transform {
    pub fn parse(t: &[Tok]) -> Option<Self> {
        let ts = words(t);
        if matches!(ts.as_slice(),[Tok::Ident(s)] if s.eq_ignore_ascii_case("none")) {
            return Some(Self::default());
        }
        if ts.is_empty() {
            return None;
        }
        ts.into_iter()
            .map(Op::parse)
            .collect::<Option<_>>()
            .map(Self)
    }
    pub fn active(&self) -> bool {
        !self.0.is_empty()
    }
    fn product(&self, w: f32, h: f32) -> Matrix {
        self.0
            .iter()
            .fold(Matrix::ID, |m, v| m.compose(v.matrix(w, h)))
    }
    pub fn at(&self, r: Rect, o: Origin) -> Matrix {
        if !self.active() {
            return Matrix::ID;
        }
        let x = r.x as f64 + o.0.eval(r.width);
        let y = r.y as f64 + o.1.eval(r.height);
        Matrix::translate(x, y)
            .compose(self.product(r.width, r.height))
            .compose(Matrix::translate(-x, -y))
    }
    pub(crate) fn rotation_extent(
        &self,
        other: &Self,
        r: Rect,
        o: Origin,
        ink: Rect,
        radii: crate::paint::Radii,
    ) -> Option<Rect> {
        let mut extent = None;
        for (list, target) in [(self, other), (other, self)] {
            let Some((i, Rotate(start))) = list
                .0
                .iter()
                .copied()
                .enumerate()
                .find(|(_, op)| matches!(op, Rotate(_)))
            else {
                continue;
            };
            let before = Self(list.0[..i].to_vec()).at(r, o);
            let after = Self(list.0[i + 1..].to_vec()).at(r, o);
            let ink = after.rounded_bounds(ink, radii);
            let k = if after == Matrix::ID {
                radii.0.into_iter().fold(f32::INFINITY, f32::min)
            } else {
                0.
            };
            let (x, y) = (
                r.x + o.0.eval(r.width) as f32,
                r.y + o.1.eval(r.height) as f32,
            );

            let end = match target.0.get(i) {
                Some(Rotate(end))
                    if list.0[..i] == target.0[..i] && list.0[i + 1..] == target.0[i + 1..] =>
                {
                    Some(*end)
                }
                None if list.0.len() == i + 1 && list.0[..i] == target.0 => Some(0.),
                _ => None,
            };
            if let Some(end) = end {
                return Some(before.bounds(rotation_arc(ink, k, (x, y), start, end)));
            }
            let orbit = before.bounds(rotation_arc(ink, k, (x, y), 0., 360.));
            extent = Some(extent.map_or(orbit, |prev| crate::damage::union(prev, orbit)));
        }
        extent
    }
    pub fn interpolate(&self, b: &Self, p: f64) -> Self {
        let op = |i: usize| {
            let a = self
                .0
                .get(i)
                .copied()
                .or_else(|| b.0.get(i).map(|v| v.identity()))?;
            let b = b.0.get(i).copied().unwrap_or_else(|| a.identity());
            Some(match (a, b) {
                (Translate(x, y), Translate(u, v)) => Translate(x.mix(u, p), y.mix(v, p)),
                (Scale(x, y), Scale(u, v)) => Scale(mix(x, u, p), mix(y, v, p)),
                (Rotate(x), Rotate(y)) => Rotate(mix(x, y, p)),
                (Skew(x, y), Skew(u, v)) => Skew(mix(x, u, p), mix(y, v, p)),
                (Op::Matrix(x, a), Op::Matrix(y, b)) => Op::Matrix(
                    decompose_mix(x, y, p)?,
                    std::array::from_fn(|i| mix(a[i], b[i], p)),
                ),
                _ => return None,
            })
        };
        let mut ops = Vec::new();
        for i in 0..self.0.len().max(b.0.len()) {
            if let Some(pair) = op(i) {
                ops.push(pair)
            } else {
                let from = Self(self.0.get(i..).unwrap_or_default().to_vec());
                let to = Self(b.0.get(i..).unwrap_or_default().to_vec());
                ops.extend(from.matrix_mix(&to, p).0);
                break;
            }
        }
        Self(ops)
    }
    fn matrix_mix(&self, b: &Self, p: f64) -> Self {
        let (x, y) = (self.product(0., 0.), b.product(0., 0.));
        let Some(m) = decompose_mix(x, y, p) else {
            return if p < 0.5 { self.clone() } else { b.clone() };
        };
        let offset = |w, h, i: usize| {
            mix(
                self.product(w, h).0[i] - x.0[i],
                b.product(w, h).0[i] - y.0[i],
                p,
            )
        };
        Self(vec![Op::Matrix(
            m,
            [
                offset(1., 0., 4),
                offset(1., 0., 5),
                offset(0., 1., 4),
                offset(0., 1., 5),
            ],
        )])
    }
}

fn decompose_mix(a: Matrix, b: Matrix, p: f64) -> Option<Matrix> {
    fn parts(m: Matrix) -> Option<(f64, f64, f64, Matrix)> {
        m.inverse()?;
        let [a, b, c, d, ..] = m.0;
        let (mut x, mut y) = (a.hypot(b), c.hypot(d));
        if a * d < b * c {
            if a < d { x = -x } else { y = -y }
        }
        let angle = (b / x).atan2(a / x).to_degrees();
        let rest = Matrix([a / x, b / x, c / y, d / y, 0., 0.]).compose(Matrix::rotate(-angle));
        Some((x, y, angle, rest))
    }
    let (mut x, mut y, mut alpha, u) = parts(a)?;
    let (r, s, beta, v) = parts(b)?;
    if (x < 0. && s < 0.) || (y < 0. && r < 0.) {
        x = -x;
        y = -y;
        alpha += if alpha < 0. { 180. } else { -180. };
    }
    if (beta - alpha).abs() > 180. {
        alpha += 360. * (beta - alpha).signum()
    }
    let mut m = Matrix(std::array::from_fn(|i| mix(u.0[i], v.0[i], p)));
    m.0[4] = mix(a.0[4], b.0[4], p);
    m.0[5] = mix(a.0[5], b.0[5], p);
    Some(
        m.compose(Matrix::rotate(mix(alpha, beta, p)))
            .compose(Scale(mix(x, r, p), mix(y, s, p)).matrix(0., 0.)),
    )
}
