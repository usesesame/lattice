use latticeui::css::sheet::{MediaEnv, Stylesheet};
use latticeui::dom::{Document, Element, NodeId};
use latticeui::layout::FixedAdvance;
use latticeui::paint::{ClipShape, DisplayList, Item};
use latticeui::raster::Canvas;
use latticeui::style::cascade::Stylist;
use latticeui::style::value::Rgba;
use latticeui::transform::Matrix;

const SIZE: (f32, f32) = (240.0, 200.0);

fn painted(css: &str, build: impl FnOnce(&mut Document)) -> DisplayList {
    let mut doc = Document::new();
    build(&mut doc);
    let mut stylist = Stylist::new(MediaEnv {
        width: SIZE.0,
        height: SIZE.1,
        ..Default::default()
    });
    let sheet = Stylesheet::parse(css);
    assert!(sheet.warnings.is_empty(), "{:?}", sheet.warnings);
    stylist.add_stylesheet(sheet);
    latticeui::render(&doc, &stylist, SIZE, &mut FixedAdvance)
        .unwrap()
        .display_list
}

fn add(doc: &mut Document, parent: NodeId, class: &str) -> NodeId {
    doc.append(parent, Element::new("div").class(class))
}

fn add_each(doc: &mut Document, parent: NodeId, classes: &[&str]) {
    for class in classes {
        add(doc, parent, class);
    }
}

struct Walk {
    matrix: Matrix,
    clips: Vec<ClipShape>,
    layers: Vec<usize>,
}

impl Walk {
    fn new() -> Self {
        Self {
            matrix: Matrix::ID,
            clips: Vec::new(),
            layers: Vec::new(),
        }
    }

    fn step(&mut self, item: &Item) -> bool {
        match item {
            Item::SetTransform(matrix) => self.matrix = *matrix,
            Item::PushClip { rect, radii } => self.clips.push(ClipShape {
                matrix: self.matrix,
                rect: *rect,
                radii: *radii,
            }),
            Item::PopClip => {
                assert!(self.clips.len() > self.layers.last().copied().unwrap_or(0));
                self.clips.pop();
            }
            Item::PushLayer { .. } | Item::PushEffect { .. } => self.layers.push(self.clips.len()),
            Item::PopLayer => {
                let open = self.layers.pop().expect("an open layer");
                assert_eq!(self.clips.len(), open);
            }
            _ => return true,
        }
        false
    }
}

fn each_in_its_own_clips(items: &[Item]) -> Vec<Item> {
    let mut walk = Walk::new();
    let mut around = Vec::new();
    let mut out = Vec::new();
    let open = |out: &mut Vec<Item>, clips: &[ClipShape]| {
        for clip in clips {
            out.push(Item::SetTransform(clip.matrix));
            out.push(Item::PushClip {
                rect: clip.rect,
                radii: clip.radii,
            });
        }
    };
    for item in items {
        let outside = walk.layers.last().copied().unwrap_or(0);
        let drawn = walk.step(item);
        match item {
            Item::PushLayer { .. } | Item::PushEffect { .. } => {
                open(&mut out, &walk.clips[outside..]);
                around.push(walk.clips.len() - outside);
                out.push(item.clone());
            }
            Item::PopLayer => {
                out.push(Item::PopLayer);
                out.extend((0..around.pop().unwrap()).map(|_| Item::PopClip));
            }
            _ if drawn => {
                open(&mut out, &walk.clips[outside..]);
                out.push(Item::SetTransform(walk.matrix));
                out.push(item.clone());
                out.extend(walk.clips[outside..].iter().map(|_| Item::PopClip));
            }
            _ => {}
        }
    }
    out.push(Item::SetTransform(walk.matrix));
    assert!(walk.clips.is_empty() && walk.layers.is_empty());
    out
}

fn clips_in(items: &[Item]) -> usize {
    items
        .iter()
        .filter(|item| matches!(item, Item::PushClip { .. }))
        .count()
}

fn pixels(items: Vec<Item>, scale: f32) -> Vec<u8> {
    let (width, height) = (SIZE.0 * scale, SIZE.1 * scale);
    let mut canvas = Canvas::new(width as usize, height as usize, scale, Rgba::WHITE);
    canvas.draw(&DisplayList {
        items,
        ..Default::default()
    });
    let mut out = Vec::new();
    canvas.write_argb8888(&mut out);
    out
}

fn check(name: &str, list: &DisplayList) -> (usize, usize) {
    let mut walk = Walk::new();
    let mut boxes = 0;
    for item in &list.items {
        if walk.step(item)
            && let Item::Fill { rect, .. } = item
        {
            let hit = list
                .hits
                .iter()
                .filter(|hit| hit.rect == *rect && hit.matrix == walk.matrix)
                .map(|hit| hit.clip.as_ref())
                .collect::<Vec<_>>();
            assert!(!hit.is_empty(), "{name}: {rect:?} takes no clicks");
            assert!(
                hit.contains(&walk.clips.as_slice()),
                "{name}: {rect:?} is drawn in {:?} and takes clicks in {hit:?}",
                walk.clips
            );
            boxes += 1;
        }
    }
    assert!(boxes > 0, "{name} draws nothing");
    let apart = each_in_its_own_clips(&list.items);
    for scale in [1.0, 1.5] {
        assert!(
            pixels(list.items.clone(), scale) == pixels(apart.clone(), scale),
            "{name} at scale {scale}"
        );
    }
    #[cfg(feature = "gpu")]
    gpu::check(name, &list.items, &apart);
    (clips_in(&list.items), clips_in(&apart))
}

#[cfg(feature = "gpu")]
mod gpu {
    use super::*;
    use latticeui::gpu::{GpuFormat, GpuRenderer};
    use latticeui::raster::SurfaceInfo;
    use std::cell::RefCell;

    thread_local! {
        static RENDERER: RefCell<GpuRenderer> = RefCell::new(
            GpuRenderer::new_headless(GpuFormat::Bgra8Unorm).expect("headless GPU adapter")
        );
    }

    pub fn check(name: &str, shared: &[Item], apart: &[Item]) {
        RENDERER.with_borrow_mut(|renderer| {
            let surface = SurfaceInfo::new(SIZE.0 as usize, SIZE.1 as usize, 1.0, Rgba::WHITE);
            let mut draw = |items: &[Item]| {
                let list = DisplayList {
                    items: items.to_vec(),
                    ..Default::default()
                };
                renderer
                    .render_offscreen(&list, surface)
                    .expect("frame")
                    .premul_bgra()
            };
            assert!(draw(shared) == draw(apart), "{name} on the graphics card");
        });
    }
}

const CSS: &str = "
:root { scrollbar-width: none }
.list { width: 160px; height: 90px; overflow: hidden }
.round { border-radius: 24px }
.turned { transform: rotate(7deg) translate(9px, 14px) }
.moved { transform: translate(3.5px, 2.25px) }
.row { height: 26px; background-color: rgb(40, 90, 160) }
.thin { height: 26px; background-color: rgba(200, 40, 40, 0.5); border-radius: 13px }
.faded { height: 26px; background-color: rgb(20, 120, 60); opacity: 0.5 }
.gone { height: 26px }
.unseen { height: 26px; background-color: rgb(90, 90, 90); opacity: 0 }
.beside { position: absolute; left: 180px; width: 20px; height: 9px; background-color: rgb(120, 60, 150) }
.inner { height: 60px; overflow: hidden; border-radius: 12px }
.wide { width: 220px; height: 40px; background-color: rgba(10, 10, 10, 0.3) }
.above { position: relative; z-index: 1; height: 20px; background-color: rgb(240, 180, 20) }
.pinned { position: fixed; left: 150px; top: 60px; width: 60px; height: 60px; background-color: rgb(5, 5, 5) }
";

#[test]
fn neighbours_in_one_list_share_its_clip() {
    for (name, class) in [
        ("a square list", "list"),
        ("a round list", "list round"),
        ("a turned list", "list round turned"),
        ("a moved list", "list moved"),
    ] {
        let list = painted(CSS, |doc| {
            let list = add(doc, doc.root(), class);
            add_each(doc, list, &["row", "thin", "gone", "row", "thin"]);
        });
        assert_eq!(check(name, &list), (1, 4), "{name}");
    }
}

#[test]
fn a_clip_inside_a_clip_opens_only_what_differs() {
    let list = painted(CSS, |doc| {
        let list = add(doc, doc.root(), "list round");
        add(doc, list, "row");
        for class in ["inner", "inner moved", "inner"] {
            let inner = add(doc, list, class);
            add_each(doc, inner, &["wide", "thin"]);
        }
        add(doc, list, "row");
    });
    let (shared, apart) = check("lists in a list", &list);
    assert!(shared < apart, "{shared} of {apart}");
}

#[test]
fn a_faded_or_raised_neighbour_keeps_the_order_and_the_clips() {
    let list = painted(CSS, |doc| {
        let list = add(doc, doc.root(), "list round");
        add_each(
            doc,
            list,
            &["row", "faded", "thin", "above", "pinned", "faded", "row"],
        );
        let inner = add(doc, list, "inner faded");
        add_each(doc, inner, &["row", "thin", "faded"]);
    });
    let (shared, apart) = check("faded and raised rows", &list);
    assert!(shared < apart, "{shared} of {apart}");
}

#[test]
fn an_unseen_row_takes_no_neighbour_along() {
    for boxes in 1..=8 {
        let list = painted(CSS, |doc| {
            let list = add(doc, doc.root(), "list round");
            add_each(doc, list, &["unseen", "above"]);
            for _ in 0..boxes {
                add(doc, doc.root(), "beside");
            }
        });
        let name = format!("{boxes} boxes beside an unseen row");
        check(&name, &list);
        let drawn = list
            .items
            .iter()
            .filter(|item| matches!(item, Item::Fill { .. }))
            .count();
        assert_eq!((drawn, clips_in(&list.items)), (boxes + 1, 1), "{name}");
    }
}

#[test]
fn neighbours_with_another_clip_never_share_one() {
    let list = painted(CSS, |doc| {
        for class in ["list", "list round", "list", "list moved", "list turned"] {
            let list = add(doc, doc.root(), class);
            add(doc, list, "wide");
        }
    });
    let (shared, apart) = check("lists side by side", &list);
    assert_eq!((shared, apart), (5, 5));
}

#[test]
fn random_nests_keep_their_clips_and_pixels() {
    let classes = [
        "list",
        "list round",
        "inner",
        "inner moved",
        "inner turned",
        "row",
        "thin",
        "faded",
        "gone",
        "wide",
        "above",
        "pinned",
        "inner faded",
        "list round faded",
    ];
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    let mut roll = |sides: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % sides as u64) as usize
    };
    let (mut shared, mut apart) = (0, 0);
    for scene in 0..80 {
        let list = painted(CSS, |doc| {
            let mut open = vec![doc.root()];
            for _ in 0..4 + roll(16) {
                let parent = open[roll(open.len())];
                open.push(add(doc, parent, classes[roll(classes.len())]));
            }
            add(doc, doc.root(), "row");
        });
        let (s, a) = check(&format!("scene {scene}"), &list);
        shared += s;
        apart += a;
    }
    assert!(shared < apart, "{shared} of {apart}");
}
