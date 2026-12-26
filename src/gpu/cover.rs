use super::{
    Rgba, bounds_pad, compute_quad, device_inverse, sanitize_color, sanitize_shape,
    sanitize_shape_allow_empty,
};
use crate::layout::Rect;
use crate::paint::{Item, Radii};
use crate::transform::Matrix;

const MAX_COVERS: usize = 8;
const SMALLEST_HOLE: f32 = 64.0 * 64.0;

type Area = [f32; 4];

#[derive(Debug, Default, PartialEq)]
pub(super) struct Hidden {
    pub(super) items: Vec<bool>,
    pub(super) clear: Option<Rgba>,
}

#[derive(Clone, Copy)]
struct Clip {
    outer: [u32; 4],
    solid: Option<Area>,
}

#[derive(Clone, Copy, Default)]
struct Place {
    reach: Option<Area>,
    solid: Option<Area>,
}

fn size(a: Area) -> f32 {
    (a[2] - a[0]).max(0.0) * (a[3] - a[1]).max(0.0)
}

fn overlap(a: Area, b: Area) -> Option<Area> {
    let both = [
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ];
    (both[2] > both[0] && both[3] > both[1]).then_some(both)
}

fn holds(outer: Area, inner: Area) -> bool {
    outer[0] <= inner[0] && outer[1] <= inner[1] && outer[2] >= inner[2] && outer[3] >= inner[3]
}

pub(super) fn solid_area(rect: [f32; 4], radii: [f32; 4], m: Matrix) -> Option<Area> {
    if m.0[1] != 0.0 || m.0[2] != 0.0 || m.0[0] <= 0.0 || m.0[3] <= 0.0 {
        return None;
    }
    let [x, y, width, height] = rect;
    let widest = radii.iter().fold(0.0f32, |a, r| a.max(*r));
    let corner = widest.min(width.max(height) * 0.5);
    let shapes = [
        [x + corner, y, x + width - corner, y + height],
        [x, y + corner, x + width, y + height - corner],
    ];
    let inside = |[x0, y0, x1, y1]: Area| {
        let place = |v: f32, scale: f64, shift: f64| f64::from(v) * scale + shift;
        let area = [
            (place(x0, m.0[0], m.0[4]) - 1.0e-3).ceil() as f32,
            (place(y0, m.0[3], m.0[5]) - 1.0e-3).ceil() as f32,
            (place(x1, m.0[0], m.0[4]) + 1.0e-3).floor() as f32,
            (place(y1, m.0[3], m.0[5]) + 1.0e-3).floor() as f32,
        ];
        (area.iter().all(|v| v.is_finite()) && area[2] > area[0] && area[3] > area[1])
            .then_some(area)
    };
    shapes
        .into_iter()
        .filter_map(inside)
        .max_by(|a, b| size(*a).total_cmp(&size(*b)))
}

pub(super) fn around(quad: Area, hole: Option<Area>) -> ([Area; 4], usize) {
    let whole = ([quad; 4], 1);
    let Some(hole) = hole.and_then(|h| overlap(quad, h)) else {
        return whole;
    };
    if size(hole) < SMALLEST_HOLE {
        return whole;
    }
    let mut pieces = [quad; 4];
    let mut count = 0;
    for piece in [
        [quad[0], quad[1], quad[2], hole[1]],
        [quad[0], hole[1], hole[0], hole[3]],
        [hole[2], hole[1], quad[2], hole[3]],
        [quad[0], hole[3], quad[2], quad[3]],
    ] {
        if size(piece) > 0.0 {
            pieces[count] = piece;
            count += 1;
        }
    }
    (pieces, count)
}

fn narrowed(parent: Clip, rect: Rect, radii: Radii, scale: f32, matrix: Matrix) -> Clip {
    let shut = Clip {
        outer: [0; 4],
        solid: None,
    };
    let Some((shape, corners)) = sanitize_shape(rect, radii, scale) else {
        return shut;
    };
    let Some((m, _, _, is_id)) = device_inverse(matrix, scale) else {
        return shut;
    };
    let Some(outer) = compute_quad(bounds_pad(shape, 0.0), m, is_id, parent.outer) else {
        return shut;
    };
    Clip {
        outer: outer.map(|v| v as u32),
        solid: parent
            .solid
            .and_then(|p| overlap(p, solid_area(shape, corners, m)?)),
    }
}

fn place(item: &Item, scale: f32, matrix: Matrix, clip: Clip, in_layer: bool) -> Place {
    let nowhere = Place::default();
    let (rect, radii, pad, colour) = match item {
        Item::Fill { rect, radii, color } => (rect, radii, 1.0, Some(*color)),
        Item::LinearGradient { rect, radii, .. }
        | Item::ConicGradient { rect, radii, .. }
        | Item::Border { rect, radii, .. } => (rect, radii, 1.0, None),
        Item::Shadow {
            rect,
            radii,
            blur,
            inset: false,
            ..
        } if blur.is_finite() => (
            rect,
            radii,
            3.0 * (blur * scale * 0.5).clamp(0.0, 1.0e15) + 1.0,
            None,
        ),
        _ => return nowhere,
    };
    let Some((shape, corners)) = sanitize_shape_allow_empty(*rect, *radii, scale) else {
        return nowhere;
    };
    let Some((m, _, _, is_id)) = device_inverse(matrix, scale) else {
        return nowhere;
    };
    let solid = colour
        .filter(|_| !in_layer)
        .and_then(sanitize_color)
        .filter(|c| c[3] >= 1.0)
        .and_then(|_| overlap(clip.solid?, solid_area(shape, corners, m)?));
    Place {
        reach: compute_quad(bounds_pad(shape, pad), m, is_id, clip.outer),
        solid,
    }
}

pub(super) fn hidden(items: &[Item], scale: f32, width: u32, height: u32) -> Hidden {
    let screen = [0.0, 0.0, width as f32, height as f32];
    let open = Clip {
        outer: [0, 0, width, height],
        solid: Some(screen),
    };
    let mut matrix = Matrix::ID;
    let mut clips: Vec<Clip> = Vec::new();
    let mut layers: Vec<usize> = Vec::new();
    let mut places = Vec::with_capacity(items.len());
    for item in items {
        let clip = clips.last().copied().unwrap_or(open);
        match item {
            Item::SetTransform(m) => matrix = *m,
            Item::PushClip { rect, radii } => {
                clips.push(narrowed(clip, *rect, *radii, scale, matrix));
            }
            Item::PopClip => {
                if clips.len() > layers.last().copied().unwrap_or(0) {
                    clips.pop();
                }
            }
            Item::PushLayer { .. } | Item::PushEffect { .. } => layers.push(clips.len()),
            Item::PopLayer => {
                if let Some(floor) = layers.pop() {
                    clips.truncate(floor);
                }
            }
            _ => {}
        }
        places.push(place(item, scale, matrix, clip, !layers.is_empty()));
    }

    let mut found = Hidden {
        items: vec![false; items.len()],
        clear: None,
    };
    let mut covers: Vec<Area> = Vec::with_capacity(MAX_COVERS);
    for (at, item) in items.iter().enumerate().rev() {
        if matches!(item, Item::Backdrop { .. }) {
            covers.clear();
        }
        let Place { reach, solid } = places[at];
        if reach.is_some_and(|r| covers.iter().any(|c| holds(*c, r))) {
            found.items[at] = true;
        } else if let Some(solid) = solid {
            if covers.len() < MAX_COVERS {
                covers.push(solid);
            } else if let Some(least) = covers
                .iter_mut()
                .min_by(|a, b| size(**a).total_cmp(&size(**b)))
                .filter(|least| size(**least) < size(solid))
            {
                *least = solid;
            }
        }
    }

    let first = items.iter().enumerate().find(|(at, item)| {
        !found.items[*at]
            && !matches!(
                item,
                Item::SetTransform(_) | Item::PushClip { .. } | Item::PopClip
            )
    });
    if let Some((at, Item::Fill { color, .. })) = first
        && places[at].solid.is_some_and(|s| holds(s, screen))
    {
        found.items[at] = true;
        found.clear = Some(*color);
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: u32 = 400;
    const H: u32 = 300;

    fn at(x: f32, y: f32, width: f32, height: f32) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    fn fill(rect: Rect, radius: f32, alpha: f32) -> Item {
        Item::Fill {
            rect,
            radii: Radii([radius; 4]),
            color: Rgba::new(0.2, 0.4, 0.6, alpha),
        }
    }

    fn seen(items: &[Item]) -> Vec<bool> {
        hidden(items, 1.0, W, H).items.iter().map(|h| !h).collect()
    }

    #[test]
    fn boxes_under_a_solid_box_are_not_drawn() {
        let under = at(40.0, 40.0, 60.0, 60.0);
        let over = at(20.0, 20.0, 200.0, 200.0);
        assert_eq!(
            seen(&[fill(under, 0.0, 1.0), fill(over, 0.0, 1.0)]),
            [false, true]
        );
        for top in [
            fill(over, 0.0, 0.99),
            fill(over, 100.0, 1.0),
            fill(at(20.0, 20.0, 80.5, 80.0), 0.0, 1.0),
        ] {
            assert_eq!(seen(&[fill(under, 0.0, 1.0), top]), [true, true]);
        }
    }

    #[test]
    fn a_turned_or_shifted_cover_only_hides_what_it_fills() {
        let under = at(100.0, 100.0, 20.0, 20.0);
        let cover = at(80.0, 80.0, 60.0, 60.0);
        let shifted = |m: [f64; 6]| {
            seen(&[
                fill(under, 0.0, 1.0),
                Item::SetTransform(Matrix(m)),
                fill(cover, 0.0, 1.0),
            ])[0]
        };
        assert!(!shifted([1.0, 0.0, 0.0, 1.0, 10.4, 0.0]));
        assert!(shifted([1.0, 0.0, 0.0, 1.0, 30.0, 0.0]));
        assert!(shifted([0.99, 0.1, -0.1, 0.99, 0.0, 0.0]));
    }

    #[test]
    fn a_cut_or_faded_cover_hides_nothing_outside_its_cut() {
        let under = fill(at(40.0, 40.0, 60.0, 60.0), 0.0, 1.0);
        let over = fill(at(0.0, 0.0, 400.0, 300.0), 0.0, 1.0);
        let cut = |rect, radius: f32| {
            seen(&[
                under.clone(),
                Item::PushClip {
                    rect,
                    radii: Radii([radius; 4]),
                },
                over.clone(),
                Item::PopClip,
            ])[0]
        };
        assert!(!cut(at(20.0, 20.0, 200.0, 200.0), 8.0));
        assert!(cut(at(60.0, 20.0, 200.0, 200.0), 8.0));
        assert!(cut(at(38.0, 38.0, 64.0, 64.0), 30.0));
        assert!(
            seen(&[
                under.clone(),
                Item::PushLayer { opacity: 0.5 },
                over.clone(),
                Item::PopLayer,
            ])[0]
        );
    }

    #[test]
    fn a_blur_still_sees_what_is_drawn_before_it() {
        let under = fill(at(40.0, 40.0, 60.0, 60.0), 0.0, 1.0);
        let over = fill(at(0.0, 0.0, 400.0, 300.0), 0.0, 1.0);
        let blur = Item::Backdrop {
            rect: at(60.0, 60.0, 80.0, 80.0),
            radii: Radii::default(),
            sigma: 4.0,
            own_layer: false,
        };
        assert_eq!(seen(&[under, blur, over]), [true, true, true]);
    }

    #[test]
    fn a_solid_page_becomes_the_clear_colour() {
        let page = fill(at(0.0, 0.0, W as f32, H as f32), 0.0, 1.0);
        let card = fill(at(40.0, 40.0, 60.0, 60.0), 12.0, 1.0);
        let found = hidden(&[page.clone(), page.clone(), card.clone()], 1.0, W, H);
        assert_eq!(found.items, [true, true, false]);
        assert_eq!(found.clear, Some(Rgba::new(0.2, 0.4, 0.6, 1.0)));
        for first in [
            card,
            fill(at(0.0, 0.0, W as f32, H as f32 - 1.0), 0.0, 1.0),
            fill(at(0.0, 0.0, W as f32, H as f32), 0.0, 0.5),
        ] {
            assert_eq!(hidden(&[first], 1.0, W, H).clear, None);
        }
    }

    #[test]
    fn a_ring_covers_each_pixel_once_and_skips_the_middle() {
        let quad = [10.0, 10.0, 210.0, 160.0];
        for hole in [
            [40.0, 30.0, 180.0, 140.0],
            [10.0, 10.0, 180.0, 160.0],
            [0.0, 60.0, 400.0, 150.0],
        ] {
            let (pieces, count) = around(quad, Some(hole));
            for y in 0..170 {
                for x in 0..220 {
                    let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                    let within = |a: Area| px > a[0] && px < a[2] && py > a[1] && py < a[3];
                    let times = pieces[..count].iter().filter(|p| within(**p)).count();
                    assert_eq!(times, usize::from(within(quad) && !within(hole)));
                }
            }
        }
        assert_eq!(around(quad, None), ([quad; 4], 1));
        assert_eq!(around(quad, Some([40.0, 30.0, 60.0, 50.0])).1, 1);
    }

    #[test]
    fn broken_sizes_never_hide_or_cover() {
        let page = fill(at(40.0, 40.0, 60.0, 60.0), 0.0, 1.0);
        for bad in [f32::NAN, f32::INFINITY, -50.0, 0.0] {
            let odd = fill(at(0.0, 0.0, bad, bad), 0.0, 1.0);
            assert!(seen(&[page.clone(), odd])[0], "{bad}");
        }
        assert!(solid_area([0.0, 0.0, 10.0, 10.0], [f32::MAX; 4], Matrix::ID).is_none());
    }
}
