use super::{MAX_DEVICE_COORD, SvgError};
use crate::layout::Rect;
use crate::transform::Matrix;
use std::hash::{DefaultHasher, Hash, Hasher};

pub const MAX_PICTURE_SIDE: u32 = 256;
const MAX_DRAWN_SIDE: f32 = 1000.0;
const STEPS: f64 = 4.0;
const REACH: f32 = 2.0;

pub(crate) struct Picture {
    width: usize,
    height: usize,
    rgba: Box<[u8]>,
    fingerprint: u64,
}

impl PartialEq for Picture {
    fn eq(&self, other: &Picture) -> bool {
        self.fingerprint == other.fingerprint
            && self.width == other.width
            && self.rgba == other.rgba
    }
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Picture({} by {})", self.width, self.height)
    }
}

pub(crate) struct Placed {
    pub origin: (f32, f32),
    pub width: usize,
    pub height: usize,
    #[cfg_attr(not(feature = "gpu"), expect(dead_code))]
    pub step: [u8; 2],
    local: Matrix,
    offset: (f32, f32),
}

impl Placed {
    pub(crate) fn bounds(&self) -> (f32, f32, f32, f32) {
        let (x, y) = self.origin;
        (x, y, x + self.width as f32, y + self.height as f32)
    }
}

impl Picture {
    pub(crate) fn new(width: u32, height: u32, rgba: &[u8]) -> Result<Picture, SvgError> {
        let side = 1..=MAX_PICTURE_SIDE;
        if !side.contains(&width)
            || !side.contains(&height)
            || rgba.len() != width as usize * height as usize * 4
        {
            return Err(SvgError::Picture);
        }
        let mut h = DefaultHasher::new();
        (width, height, rgba).hash(&mut h);
        Ok(Picture {
            width: width as usize,
            height: height as usize,
            rgba: rgba.into(),
            fingerprint: h.finish(),
        })
    }

    pub(crate) fn fingerprint(&self) -> u64 {
        self.fingerprint
    }

    pub(crate) fn area(&self) -> Rect {
        Rect {
            x: 0.0,
            y: 0.0,
            width: self.width as f32,
            height: self.height as f32,
        }
    }

    pub(crate) fn place(&self, device: Matrix) -> Option<Placed> {
        device.inverse()?;
        let [a, b, c, d, e, f] = device.0;
        let split = |v: f64| {
            let quarters = (v * STEPS).round();
            let whole = (quarters / STEPS).floor();
            (quarters.abs() <= f64::from(MAX_DEVICE_COORD) * STEPS)
                .then_some((whole as f32, (quarters - whole * STEPS) as u8))
        };
        let (base_x, step_x) = split(e)?;
        let (base_y, step_y) = split(f)?;
        let local = Matrix([
            a,
            b,
            c,
            d,
            f64::from(step_x) / STEPS,
            f64::from(step_y) / STEPS,
        ]);
        let area = local.bounds(self.area());
        let tidy = |v: f32| (v * 64.0).round() / 64.0;
        let (x0, y0) = (tidy(area.x).floor(), tidy(area.y).floor());
        let (x1, y1) = (
            tidy(area.x + area.width).ceil(),
            tidy(area.y + area.height).ceil(),
        );
        let (width, height) = (x1 - x0, y1 - y0);
        if !(width >= 1.0 && height >= 1.0 && width <= MAX_DRAWN_SIDE && height <= MAX_DRAWN_SIDE) {
            return None;
        }
        Some(Placed {
            origin: (base_x + x0, base_y + y0),
            width: width as usize,
            height: height as usize,
            step: [step_x, step_y],
            local,
            offset: (x0, y0),
        })
    }

    pub(crate) fn draw(&self, placed: &Placed) -> Vec<[u8; 4]> {
        let [_, b, c, _, _, _] = placed.local.0;
        let drawn = if b == 0.0 && c == 0.0 {
            self.upright(placed)
        } else {
            self.turned(placed)
        };
        drawn
            .into_iter()
            .map(|[r, g, b, a]| {
                let a = a.clamp(0.0, 1.0);
                [r, g, b, a].map(|v| (v.clamp(0.0, a) * 255.0).round() as u8)
            })
            .collect()
    }

    fn at(&self, x: usize, y: usize) -> [f32; 4] {
        let i = (y * self.width + x) * 4;
        let [r, g, b, a] = [0, 1, 2, 3].map(|n| f32::from(self.rgba[i + n]) / 255.0);
        [r * a, g * a, b * a, a]
    }

    fn upright(&self, placed: &Placed) -> Vec<[f32; 4]> {
        let [a, _, _, d, e, f] = placed.local.0.map(|v| v as f32);
        let columns = taps(self.width, placed.width, placed.offset.0, a, e);
        let rows = taps(self.height, placed.height, placed.offset.1, d, f);
        let mut across = vec![[0.0f32; 4]; placed.width * self.height];
        for (y, line) in across.chunks_exact_mut(placed.width).enumerate() {
            for (out, taps) in line.iter_mut().zip(&columns) {
                *out = weighted(taps, |x| self.at(x, y));
            }
        }
        let mut drawn = Vec::with_capacity(placed.width * placed.height);
        for taps in &rows {
            for x in 0..placed.width {
                drawn.push(weighted(taps, |y| across[y * placed.width + x]));
            }
        }
        drawn
    }

    fn turned(&self, placed: &Placed) -> Vec<[f32; 4]> {
        let Some(back) = placed.local.inverse() else {
            return vec![[0.0; 4]; placed.width * placed.height];
        };
        let [a, b, c, d, _, _] = back.0.map(|v| v.abs() as f32);
        let n = (2.0 * (a + c).max(b + d)).ceil().clamp(4.0, 16.0) as usize;
        let share = 1.0 / (n * n) as f32;
        let mut drawn = Vec::with_capacity(placed.width * placed.height);
        for y in 0..placed.height {
            for x in 0..placed.width {
                let mut sum = [0.0f32; 4];
                for i in 0..n * n {
                    let part = |k: usize| (k as f32 + 0.5) / n as f32;
                    let (u, v) = back.point(
                        placed.offset.0 + x as f32 + part(i % n),
                        placed.offset.1 + y as f32 + part(i / n),
                    );
                    let Some(colour) = self.between(u, v) else {
                        continue;
                    };
                    for (total, value) in sum.iter_mut().zip(colour) {
                        *total += value * share;
                    }
                }
                drawn.push(sum);
            }
        }
        drawn
    }

    fn between(&self, u: f32, v: f32) -> Option<[f32; 4]> {
        let (w, h) = (self.width as f32, self.height as f32);
        if !(u >= 0.0 && v >= 0.0 && u < w && v < h) {
            return None;
        }
        let (x, y) = ((u - 0.5).max(0.0), (v - 0.5).max(0.0));
        let (x0, y0) = (x as usize, y as usize);
        let (x1, y1) = ((x0 + 1).min(self.width - 1), (y0 + 1).min(self.height - 1));
        let (kx, ky) = (x - x0 as f32, y - y0 as f32);
        let mix = |a: [f32; 4], b: [f32; 4], k: f32| {
            let mut out = a;
            for (out, b) in out.iter_mut().zip(b) {
                *out += (b - *out) * k;
            }
            out
        };
        Some(mix(
            mix(self.at(x0, y0), self.at(x1, y0), kx),
            mix(self.at(x0, y1), self.at(x1, y1), kx),
            ky,
        ))
    }
}

struct Taps {
    first: usize,
    weights: Vec<f32>,
}

fn weighted(taps: &Taps, at: impl Fn(usize) -> [f32; 4]) -> [f32; 4] {
    let mut sum = [0.0f32; 4];
    for (n, weight) in taps.weights.iter().enumerate() {
        for (total, value) in sum.iter_mut().zip(at(taps.first + n)) {
            *total += value * weight;
        }
    }
    sum
}

fn taps(source: usize, drawn: usize, offset: f32, step: f32, start: f32) -> Vec<Taps> {
    let size = source as f32;
    let (near, far) = (
        start.min(start + step * size),
        start.max(start + step * size),
    );
    let spread = (1.0 / step.abs()).clamp(1.0, size.max(1.0));
    (0..drawn)
        .map(|i| {
            let left = offset + i as f32;
            let covered = (far.min(left + 1.0) - near.max(left)).clamp(0.0, 1.0);
            let at = ((left + 0.5 - start) / step).clamp(0.0, size);
            let first = ((at - REACH * spread - 0.5).ceil().max(0.0) as usize).min(source - 1);
            let last = ((at + REACH * spread - 0.5).floor().max(0.0) as usize).min(source - 1);
            let mut weights: Vec<f32> = (first..=last.max(first))
                .map(|j| sharp((j as f32 + 0.5 - at) / spread))
                .collect();
            let sum: f32 = weights.iter().sum();
            let even = 1.0 / weights.len() as f32;
            for weight in &mut weights {
                *weight = if sum > 0.01 { *weight / sum } else { even } * covered;
            }
            Taps { first, weights }
        })
        .collect()
}

fn sharp(distance: f32) -> f32 {
    let x = distance.abs();
    if x < 1.0 {
        (1.5 * x - 2.5) * x * x + 1.0
    } else if x < 2.0 {
        ((-0.5 * x + 2.5) * x - 4.0) * x + 2.0
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: [u8; 4] = [255, 0, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];

    fn picture(width: u32, height: u32, at: impl Fn(u32, u32) -> [u8; 4]) -> Picture {
        let rgba: Vec<u8> = (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .flat_map(|(x, y)| at(x, y))
            .collect();
        Picture::new(width, height, &rgba).unwrap()
    }

    fn drawn(picture: &Picture, device: [f64; 6]) -> (Placed, Vec<[u8; 4]>) {
        let placed = picture.place(Matrix(device)).unwrap();
        let pixels = picture.draw(&placed);
        assert_eq!(pixels.len(), placed.width * placed.height);
        (placed, pixels)
    }

    #[test]
    fn a_picture_needs_every_byte_and_a_sane_size() {
        for (width, height, bytes) in [
            (0, 4, 0),
            (4, 0, 0),
            (4, 4, 63),
            (4, 4, 65),
            (4, 4, 0),
            (257, 1, 257 * 4),
            (1, 257, 257 * 4),
            (u32::MAX, u32::MAX, 4),
        ] {
            assert_eq!(
                Picture::new(width, height, &vec![9; bytes]).err(),
                Some(SvgError::Picture),
                "{width} by {height} with {bytes}"
            );
        }
        assert!(Picture::new(256, 256, &vec![9; 256 * 256 * 4]).is_ok());
    }

    #[test]
    fn at_its_own_size_every_pixel_is_kept() {
        let source = picture(8, 5, |x, y| [x as u8 * 30, y as u8 * 50, 77, 255]);
        let (placed, pixels) = drawn(&source, [1., 0., 0., 1., 12., -3.]);
        assert_eq!(placed.bounds(), (12., -3., 20., 2.));
        for (i, pixel) in pixels.iter().enumerate() {
            let (x, y) = (i as u8 % 8, i as u8 / 8);
            assert_eq!(*pixel, [x * 30, y * 50, 77, 255], "{x} {y}");
        }
    }

    #[test]
    fn shrinking_averages_instead_of_skipping() {
        let source = picture(180, 180, |x, _| if x % 2 == 0 { RED } else { BLUE });
        let (_, pixels) = drawn(&source, [0.2, 0., 0., 0.2, 0., 0.]);
        assert_eq!(pixels.len(), 36 * 36);
        for pixel in &pixels {
            assert!(
                pixel[0].abs_diff(128) < 16 && pixel[2].abs_diff(128) < 16,
                "{pixel:?}"
            );
            assert_eq!((pixel[1], pixel[3]), (0, 255));
        }
    }

    #[test]
    fn a_hard_edge_stays_within_one_pixel() {
        let source = picture(180, 180, |x, _| if x < 90 { RED } else { BLUE });
        let (_, pixels) = drawn(&source, [0.2, 0., 0., 0.2, 0., 0.]);
        for row in pixels.chunks(36) {
            assert!(row[..17].iter().all(|p| p[0] > 240 && p[2] < 16), "{row:?}");
            assert!(row[19..].iter().all(|p| p[2] > 240 && p[0] < 16), "{row:?}");
        }
    }

    #[test]
    fn clear_pixels_never_tint_the_edge() {
        let source = picture(64, 64, |x, _| if x < 32 { RED } else { [0, 255, 0, 0] });
        for device in [
            [0.5, 0., 0., 0.5, 0.25, 0.],
            [0.4, 0.3, -0.3, 0.4, 40., 40.],
        ] {
            let (_, pixels) = drawn(&source, device);
            assert!(pixels.iter().all(|p| p[1] == 0 && p[0] <= p[3]));
            assert!(pixels.iter().any(|p| p[3] == 255));
        }
    }

    #[test]
    fn a_part_covered_edge_is_part_clear() {
        let source = picture(16, 16, |_, _| RED);
        let (placed, pixels) = drawn(&source, [1., 0., 0., 1., 4.5, 2.]);
        assert_eq!(placed.bounds(), (4., 2., 21., 18.));
        assert_eq!(pixels[0], [128, 0, 0, 128]);
        assert_eq!(pixels[1], RED);
        assert_eq!(pixels[16], [128, 0, 0, 128]);
    }

    #[test]
    fn a_quarter_turn_moves_the_corner() {
        let source = picture(20, 20, |x, y| if x < 10 && y < 10 { RED } else { BLUE });
        let (placed, pixels) = drawn(&source, [0., 1., -1., 0., 20., 0.]);
        assert_eq!((placed.width, placed.height), (20, 20));
        assert_eq!(pixels[2 * 20 + 17], RED);
        assert_eq!(pixels[2 * 20 + 2], BLUE);
        assert_eq!(pixels[17 * 20 + 17], BLUE);
    }

    #[test]
    fn a_mirrored_picture_reads_backwards() {
        let source = picture(8, 1, |x, _| if x < 4 { RED } else { BLUE });
        let (_, pixels) = drawn(&source, [-1., 0., 0., 1., 8., 0.]);
        assert_eq!((pixels[0], pixels[7]), (BLUE, RED));
    }

    #[test]
    fn sizes_that_cannot_be_drawn_are_refused() {
        let source = picture(16, 16, |_, _| RED);
        for device in [
            [0., 0., 0., 0., 0., 0.],
            [1., 0., 0., 0., 0., 0.],
            [1., 1., 1., 1., 0., 0.],
            [f64::NAN, 0., 0., 1., 0., 0.],
            [f64::INFINITY, 0., 0., 1., 0., 0.],
            [1., 0., 0., 1., f64::NAN, 0.],
            [1., 0., 0., 1., 1.0e12, 0.],
            [1.0e6, 0., 0., 1., 0., 0.],
            [63., 0., 0., 1., 0., 0.],
        ] {
            assert!(source.place(Matrix(device)).is_none(), "{device:?}");
        }
    }

    #[test]
    fn awkward_sizes_stay_inside_the_picture() {
        for (width, height) in [(1, 1), (1, 256), (256, 1), (3, 7), (256, 256)] {
            let source = picture(width, height, |x, y| [x as u8, y as u8, 200, 255]);
            for scale in [0.001, 0.0101, 0.37, 1.0, 2.63, 3.9] {
                for device in [
                    [scale, 0., 0., scale, 0.13, 0.77],
                    [-scale, 0., 0., scale, 5.5, 1.0],
                    [
                        scale * 0.8,
                        scale * 0.6,
                        -scale * 0.6,
                        scale * 0.8,
                        3.0,
                        4.0,
                    ],
                    [scale, 0., scale * 0.5, scale * 0.1, 0.0, 0.0],
                ] {
                    let Some(placed) = source.place(Matrix(device)) else {
                        continue;
                    };
                    let pixels = source.draw(&placed);
                    assert_eq!(pixels.len(), placed.width * placed.height);
                    assert!(pixels.iter().all(|p| p[..3].iter().all(|v| *v <= p[3])));
                }
            }
        }
    }

    #[test]
    fn every_pixel_and_the_shape_count_towards_the_name() {
        let name = |p: &Picture| p.fingerprint();
        let plain = picture(8, 4, |_, _| RED);
        let last = picture(8, 4, |x, y| if (x, y) == (7, 3) { BLUE } else { RED });
        let clear = picture(8, 4, |x, y| {
            if (x, y) == (7, 3) {
                [255, 0, 0, 254]
            } else {
                RED
            }
        });
        let tall = picture(4, 8, |_, _| RED);
        assert_eq!(name(&plain), name(&picture(8, 4, |_, _| RED)));
        for other in [&last, &clear, &tall] {
            assert_ne!(name(&plain), name(other));
            assert!(plain != *other);
        }
    }

    #[test]
    fn the_pixels_stay_out_of_debug_text() {
        let source = picture(8, 4, |_, _| [201, 202, 203, 255]);
        assert_eq!(format!("{source:?}"), "Picture(8 by 4)");
    }
}
