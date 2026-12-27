use latticeui::css::sheet::{MediaEnv, Stylesheet};
use latticeui::layout::FixedAdvance;
use latticeui::platform::{AccessAction, AccessRequest, App, Event, Key, KeyEvent, Modifiers};
use latticeui::raster::{Canvas, SurfaceInfo};
use latticeui::secret::Secret;
use latticeui::style::cascade::Stylist;
use latticeui::style::value::Rgba;
use latticeui::ui::*;
use std::time::Duration;

#[derive(Clone, Copy)]
struct Rows {
    count: usize,
    size: RowHeight,
    overscan: usize,
    first: usize,
    tall: usize,
    duplicate: bool,
}

impl Rows {
    fn new(count: usize) -> Self {
        Self {
            count,
            size: RowHeight::Fixed(20.0),
            overscan: 2,
            first: 5,
            tall: usize::MAX,
            duplicate: false,
        }
    }
}

impl Program for Rows {
    type Msg = Self;
    fn view(&self) -> El<Self> {
        let Self {
            count,
            size,
            overscan,
            first,
            tall,
            duplicate,
        } = *self;
        let key = move |i: usize| if duplicate { 0 } else { first + i };
        virtual_list(count, size, move |i| {
            let k = key(i);
            let height = if k == tall {
                50
            } else if k.is_multiple_of(2) {
                24
            } else {
                16
            };
            el("button")
                .id(&format!("row-{k}"))
                .style(&format!("height:{height}px"))
                .text(format!("{k}"))
        })
        .overscan(overscan)
        .list_keys(key, move |k| k.checked_sub(first))
        .class("list")
    }
    fn update(&mut self, msg: Self, _: &mut Context<Self>) {
        *self = msg;
    }
}

type Test = Runtime<Rows, FixedAdvance>;

fn setup(rows: Rows) -> (Test, usize) {
    let mut css = Stylist::new(MediaEnv {
        width: 240.,
        height: 200.,
        ..Default::default()
    });
    css.add_stylesheet(Stylesheet::parse("html,body{margin:0} .list{display:grid;grid-template-columns: minmax(0,1fr);align-content:start;overflow-y:auto;height:100px;width:180px;row-gap:2px} button{background:#123456;border:0;padding:0}"));
    let mut rt = Runtime::new(rows, css, FixedAdvance);
    rt.view_mut().update().unwrap();
    let doc = &rt.view().doc;
    let list = doc.children(doc.root())[0];
    (rt, list)
}

fn change(rt: &mut Test, update: impl FnOnce(&mut Rows)) {
    let mut rows = rt.program;
    update(&mut rows);
    rt.sender().send(rows).unwrap();
    rt.advance(Duration::ZERO);
    rt.view_mut().update().unwrap();
}

fn row(rt: &Test, list: usize, i: usize) -> usize {
    let doc = &rt.view().doc;
    let w = doc.virtual_window(list).unwrap();
    assert!(w.range.contains(&i), "{:?} misses {i}", w.range);
    doc.children(list)[i - w.range.start]
}

fn key(rt: &mut Test, key: Key, shift: bool) {
    rt.dispatch(&Event::Key(KeyEvent {
        key,
        pressed: true,
        repeat: false,
        modifiers: Modifiers {
            shift,
            ..Default::default()
        },
        text: None,
    }));
}

#[test]
fn going_to_a_row_ends_the_glide_of_the_wheel() {
    let (mut rt, list) = setup(Rows::new(1_000));
    let surface = SurfaceInfo::new(240, 200, 1., Rgba::WHITE);
    let frame = |rt: &mut Test| {
        rt.advance(Duration::from_millis(16));
        rt.view_mut().prepare(surface);
    };
    for index in [0, 400] {
        rt.dispatch(&Event::PointerMoved { x: 30., y: 10. });
        rt.dispatch(&Event::Wheel { dx: 0., dy: 400. });
        for _ in 0..3 {
            frame(&mut rt);
        }
        assert!(rt.view().scroll_offset(list).1 > 0.);
        assert!(rt.view_mut().scroll_to_index(list, index));
        let there = rt.view().scroll_offset(list);
        for _ in 0..40 {
            frame(&mut rt);
        }
        assert_eq!(rt.view().scroll_offset(list), there);
    }
}

struct Pair;

#[derive(Clone, Copy)]
enum Visit {
    Leave,
    Return,
}

impl Program for Pair {
    type Msg = Visit;
    fn view(&self) -> El<Visit> {
        el("main").children(["near", "far"].map(|name| {
            virtual_list(1_000, RowHeight::Fixed(20.), move |i| {
                el("button").id(&format!("{name}-{i}")).text(format!("{i}"))
            })
            .list_keys(|i| i, Some)
            .class("list")
            .id(name)
        }))
    }
    fn update(&mut self, visit: Visit, cx: &mut Context<Visit>) {
        match visit {
            Visit::Leave => cx.remember_item("near", 3),
            Visit::Return => cx.focus_item("near", 3, "near-3", "near"),
        }
    }
}

#[test]
fn returning_to_a_row_ends_the_glide_of_its_own_list_only() {
    let surface = SurfaceInfo::new(240, 240, 1., Rgba::WHITE);
    for (turned, y, stays) in [("near", 10., true), ("far", 130., false)] {
        let mut css = Stylist::new(MediaEnv {
            width: 240.,
            height: 240.,
            ..Default::default()
        });
        css.add_stylesheet(Stylesheet::parse(
            "html,body{margin:0} .list{display:grid;align-content:start;overflow-y:auto;height:100px;width:180px} button{border:0;padding:0}",
        ));
        let mut rt = Runtime::new(Pair, css, FixedAdvance);
        rt.view_mut().prepare(surface);
        let list = |rt: &Runtime<Pair, FixedAdvance>, name: &str| {
            let doc = &rt.view().doc;
            doc.descendants(doc.root())
                .into_iter()
                .find(|&n| {
                    doc.element(n)
                        .is_some_and(|e| e.id.as_deref() == Some(name))
                })
                .unwrap()
        };
        let send = |rt: &mut Runtime<Pair, FixedAdvance>, visit| {
            rt.sender().send(visit).unwrap();
            rt.advance(Duration::ZERO);
        };
        let frames = |rt: &mut Runtime<Pair, FixedAdvance>, count| {
            for _ in 0..count {
                rt.advance(Duration::from_millis(16));
                rt.view_mut().prepare(surface);
            }
        };
        send(&mut rt, Visit::Leave);
        rt.dispatch(&Event::PointerMoved { x: 30., y });
        rt.dispatch(&Event::Wheel { dx: 0., dy: 400. });
        frames(&mut rt, 3);
        let turned = list(&rt, turned);
        assert!(rt.view().scroll_offset(turned).1 > 0.);
        send(&mut rt, Visit::Return);
        let there = rt.view().scroll_offset(turned);
        frames(&mut rt, 40);
        assert_eq!(rt.view().scroll_offset(turned) == there, stays);
        let near = list(&rt, "near-3");
        assert_eq!(rt.view().focused(), Some(near));
        assert!(rt.view().visible_bounds(near).is_some());
    }
}

#[test]
fn fast_scroll_keeps_exact_extent_bounded_slots_hits_damage_and_thumb() {
    let (mut rt, list) = setup(Rows::new(1_000_001));
    let mut canvas = Canvas::new(240, 200, 1., Rgba::WHITE);
    let sc = rt
        .view()
        .scrollers()
        .iter()
        .find(|s| s.node == list)
        .unwrap();
    assert_eq!(sc.max.1, 21_999_920.);
    let start = sc.thumb(true, 5.).unwrap();
    assert!(!rt.draw(&mut canvas).is_empty());
    let bound = rt.view().doc.len() + 10;
    for i in [20, 200_000, 900_000, 30, 40_000, 15, 800_000] {
        assert!(rt.view_mut().scroll_to(list, 0., (i * 22) as f32));
        assert!(!rt.draw(&mut canvas).is_empty());
        let target = row(&rt, list, i);
        assert!(
            rt.view()
                .doc
                .descendants(target)
                .contains(&rt.view().hit_test(30., 10.).unwrap())
        );
        assert!(rt.view().doc.len() <= bound);
        assert!(rt.draw(&mut canvas).is_empty());
    }
    assert!(rt.view_mut().scroll_to_index(list, 1_000_000));
    let end = rt
        .view()
        .scrollers()
        .iter()
        .find(|s| s.node == list)
        .unwrap()
        .thumb(true, 5.)
        .unwrap();
    assert!(end.y > start.y);
    assert_eq!(start.height, end.height);
    assert!(!rt.view_mut().scroll_to_index(list, usize::MAX));
    let before = rt.view().scroll_offset(list);
    assert!(!rt.view_mut().scroll_to(list, 0., f32::NAN));
    assert_eq!(before, rt.view().scroll_offset(list));
    assert!(rt.view_mut().scroll_to(list, 0., -50.));
    rt.view_mut().update().unwrap();
    assert_eq!(rt.view().scroll_offset(list).1, 0.);
    rt.view_mut()
        .doc
        .set_inline_style(list, Some("height:180px"));
    rt.view_mut().update().unwrap();
    assert!(
        rt.view()
            .doc
            .virtual_window(list)
            .unwrap()
            .range
            .contains(&8)
    );
}

#[test]
fn variable_heights_and_keyed_anchor_survive_resize_insert_remove_empty_and_refill() {
    let mut rows = Rows::new(100);
    rows.size = RowHeight::Estimated(20.);
    let (mut rt, list) = setup(rows);
    assert_eq!(
        rt.view()
            .frame()
            .unwrap()
            .layout
            .get(row(&rt, list, 0))
            .unwrap()
            .border_box
            .height,
        16.
    );
    rt.view_mut().scroll_to(list, 0., 220.);
    rt.view_mut().update().unwrap();
    let anchor = row(&rt, list, 10);
    let y = |rt: &Test| {
        rt.view()
            .frame()
            .unwrap()
            .layout
            .get(anchor)
            .unwrap()
            .border_box
            .y
    };
    let initial = y(&rt);
    assert!((-16.0..=0.0).contains(&initial));
    change(&mut rt, |r| r.tall = 14);
    assert_eq!(rt.view().scroll_offset(list).1, 246.);
    assert_eq!(y(&rt), initial);
    change(&mut rt, |r| {
        r.first -= 2;
        r.count += 2;
    });
    assert_eq!(row(&rt, list, 12), anchor);
    assert_eq!(y(&rt), initial);
    change(&mut rt, |r| {
        r.first += 2;
        r.count -= 2;
    });
    assert_eq!(row(&rt, list, 10), anchor);
    assert_eq!(y(&rt), initial);
    for _ in 0..10 {
        change(&mut rt, |r| r.count = 0);
        assert!(rt.view().doc.children(list).is_empty());
        assert_eq!(rt.view().scroll_offset(list).1, 0.);
        change(&mut rt, |r| r.count = 100);
        assert_eq!(rt.view().doc.virtual_window(list).unwrap().range.start, 0);
        assert!(rt.view().doc.len() < 50);
    }
}

#[test]
fn keyboard_focus_returns_to_same_row_and_stale_access_targets_are_inert() {
    let mut rows = Rows::new(1000);
    rows.overscan = 0;
    let (mut rt, list) = setup(rows);
    let n = row(&rt, list, 4);
    rt.view_mut().focus(Some(n), true);
    let tree = rt.accessibility("Tasks", true);
    let target = tree.focus;
    let item = &tree.nodes.iter().find(|(id, _)| *id == target).unwrap().1;
    assert_eq!(item.size_of_set(), Some(1000));
    assert_eq!(item.position_in_set(), Some(5));
    assert!(rt.view_mut().scroll_to_index(list, 800));
    assert!(rt.view().focused().is_none());
    for action in [AccessAction::Focus, AccessAction::ScrollIntoView] {
        assert!(
            !rt.dispatch(&Event::Access(AccessRequest {
                target: target.0,
                action
            }))
            .redraw
        );
    }
    assert!(rt.view_mut().scroll_to_index(list, 0));
    assert_eq!(rt.view().focused(), Some(row(&rt, list, 4)));
    for (k, shift, i) in [
        (Key::Tab, false, 5),
        (Key::Tab, true, 4),
        (Key::End, false, 999),
        (Key::Up, false, 998),
        (Key::Home, false, 0),
        (Key::Down, false, 1),
    ] {
        key(&mut rt, k, shift);
        assert_eq!(rt.view().focused(), Some(row(&rt, list, i)));
    }
    rt.view_mut().scroll_to_index(list, 800);
    let other = row(&rt, list, 800);
    rt.view_mut().focus(Some(other), true);
    rt.view_mut().scroll_to_index(list, 0);
    assert!(rt.view().focused().is_none());
}

#[test]
fn invalid_heights_lengths_overscan_and_duplicate_keys_are_bounded() {
    for h in [0., -1., f32::NAN, f32::INFINITY, f32::MAX] {
        let mut rows = Rows::new(usize::MAX);
        rows.size = RowHeight::Fixed(h);
        rows.overscan = usize::MAX;
        rows.duplicate = true;
        let (mut rt, list) = setup(rows);
        for y in [f32::MAX, 0., f32::INFINITY, 1e9] {
            rt.view_mut().scroll_to(list, 0., y);
            rt.view_mut().update().unwrap();
            let w = rt.view().doc.virtual_window(list).unwrap();
            assert!(w.height.is_finite() && w.height > 0.);
            assert!(w.range.len() <= 230);
            assert_eq!(w.range.len(), rt.view().doc.children(list).len());
        }
    }
}

#[test]
fn virtual_passwords_stay_masked_in_accesskit() {
    struct Passwords;
    impl Program for Passwords {
        type Msg = ();
        fn view(&self) -> El<()> {
            virtual_list(1000, RowHeight::Fixed(24.), |_| {
                el("input")
                    .attr("type", "password")
                    .secret_value(&Secret::from("fictional-value"))
            })
            .style("height:100px; overflow:auto; display:grid")
        }
        fn update(&mut self, _: (), _: &mut Context) {}
    }
    let mut rt = Runtime::new(
        Passwords,
        Stylist::new(MediaEnv {
            width: 200.,
            height: 200.,
            ..Default::default()
        }),
        FixedAdvance,
    );
    let tree = rt.accessibility("Fields", true);
    assert!(tree.nodes.iter().any(
        |(_, n)| n.role() == latticeui::accesskit::Role::PasswordInput
            && n.size_of_set() == Some(1000)
    ));
    assert!(!format!("{tree:?}").contains("fictional-value"));
}

#[test]
fn off_window_measurement_preserves_anchor_and_cache_stays_bounded() {
    let mut rows = Rows::new(100_000);
    rows.size = RowHeight::Estimated(20.);
    let (mut rt, list) = setup(rows);
    assert!(rt.view_mut().scroll_to_index(list, 50_000));
    let n = row(&rt, list, 50_000);
    let pos = |rt: &Test| {
        rt.view()
            .frame()
            .unwrap()
            .layout
            .get(n)
            .unwrap()
            .border_box
            .y
    };
    let y = pos(&rt);
    assert!((-1.0..1.0).contains(&y));
    let offset = rt.view().scroll_offset(list).1;
    assert!(!rt.view_mut().set_row_height(list, usize::MAX, 20.));
    for i in 100..5100 {
        assert!(rt.view_mut().set_row_height(list, i, 22.));
    }
    rt.view_mut().update().unwrap();
    let shift = rt.view().scroll_offset(list).1 - offset;
    assert!((8100.0..=8192.).contains(&shift), "{shift}");
    assert_eq!(y, pos(&rt));
}

#[test]
fn estimated_jump_with_short_rows_fills_the_port() {
    let mut rows = Rows::new(50_000);
    rows.size = RowHeight::Estimated(2000.);
    rows.overscan = 0;
    let (mut rt, list) = setup(rows);
    for target in [200, 30_000, 20, 49_999] {
        assert!(rt.view_mut().scroll_to_index(list, target));
        let frame = rt.view().frame().unwrap();
        let rect = frame.layout.get(row(&rt, list, target)).unwrap().border_box;
        assert!(rect.y < 100. && rect.y + rect.height > 0., "{rect:?}");
        let children = rt.view().doc.children(list);
        let bottom = frame
            .layout
            .get(*children.last().unwrap())
            .unwrap()
            .border_box;
        assert!(bottom.y + bottom.height >= 98., "{bottom:?}");
    }
}

fn visible(rt: &Test, list: usize, index: usize) {
    let rect = rt
        .view()
        .frame()
        .unwrap()
        .layout
        .get(row(rt, list, index))
        .unwrap()
        .border_box;
    assert!(
        rect.y < 100. && rect.y + rect.height > 0.,
        "{index}: {rect:?}"
    );
}

#[test]
fn reveal_remeasures_a_low_estimate_to_reach_the_last_row() {
    for (estimate, overscan) in [(12., 4), (10., 2), (1., 0)] {
        let mut rows = Rows::new(100);
        rows.size = RowHeight::Estimated(estimate);
        rows.overscan = overscan;
        let (mut rt, list) = setup(rows);
        assert!(rt.view_mut().scroll_to_index(list, 99));
        visible(&rt, list, 99);
    }
}

#[test]
fn an_explicit_jump_supersedes_a_pending_height_correction() {
    let mut rows = Rows::new(1000);
    rows.size = RowHeight::Estimated(20.);
    let (mut rt, list) = setup(rows);
    assert!(rt.view_mut().scroll_to_index(list, 500));
    assert!(rt.view_mut().set_row_height(list, 100, 60.));
    assert!(rt.view_mut().scroll_to_index(list, 800));
    visible(&rt, list, 800);
    assert!(rt.view_mut().set_row_height(list, 200, 40.));
    rt.view_mut().scroll_to(list, 0., 10.);
    rt.view_mut().update().unwrap();
    assert_eq!(rt.view().scroll_offset(list).1, 10.);
}

#[test]
fn upper_limit_reveals_use_local_coordinates() {
    let mut rows = Rows::new(1 << 24);
    rows.size = RowHeight::Fixed(58.);
    let (mut rt, list) = setup(rows);
    for i in (rows.count - 100..rows.count - 86).chain([rows.count - 1, rows.count - 2, 0]) {
        assert!(rt.view_mut().scroll_to_index(list, i));
        visible(&rt, list, i);
    }
}

#[test]
fn a_gap_anchors_the_next_row_and_zero_offset_stays_at_the_top() {
    let mut rows = Rows::new(100);
    rows.size = RowHeight::Estimated(20.);
    rows.overscan = 10;
    let (mut rt, list) = setup(rows);
    rt.view_mut().scroll_to(list, 0., 219.);
    rt.view_mut().update().unwrap();
    let y = |rt: &Test| {
        rt.view()
            .frame()
            .unwrap()
            .layout
            .get(row(rt, list, 10))
            .unwrap()
            .border_box
            .y
    };
    assert_eq!(y(&rt), 1.);
    change(&mut rt, |r| r.tall = 14);
    assert_eq!(y(&rt), 1.);
    rt.view_mut().scroll_to(list, 0., 0.);
    rt.view_mut().update().unwrap();
    change(&mut rt, |r| {
        r.first -= 1;
        r.count += 1;
    });
    assert_eq!(rt.view().scroll_offset(list).1, 0.);
    assert_eq!(
        rt.view()
            .doc
            .element(row(&rt, list, 0))
            .unwrap()
            .id
            .as_deref(),
        Some("row-4")
    );
}

#[test]
fn parked_focus_follows_a_keyed_control_through_reordering_and_removal() {
    struct Controls(u8);
    impl Program for Controls {
        type Msg = u8;
        fn view(&self) -> El<u8> {
            let mode = self.0;
            virtual_list(100, RowHeight::Fixed(40.), move |i| {
                let button = |key: &str| el("button").key(key).text(format!("{key}-{i}"));
                match mode {
                    0 => el("div").child(button("a")).child(button("b")),
                    1 => el("div").child(button("b")).child(button("a")),
                    _ => el("div").child(button("b")),
                }
            })
            .style("display:grid; overflow:auto; height:100px; align-content:start")
        }
        fn update(&mut self, mode: u8, _: &mut Context<u8>) {
            self.0 = mode;
        }
    }
    let mut rt = Runtime::new(
        Controls(0),
        Stylist::new(MediaEnv {
            width: 200.,
            height: 200.,
            ..Default::default()
        }),
        FixedAdvance,
    );
    rt.view_mut().update().unwrap();
    let doc = &rt.view().doc;
    let list = doc.children(doc.root())[0];
    let button = doc.children(doc.children(list)[0])[0];
    rt.view_mut().focus(Some(button), true);
    for mode in [1, 2] {
        assert!(rt.view_mut().scroll_to_index(list, 90));
        rt.sender().send(mode).unwrap();
        rt.advance(Duration::ZERO);
        assert!(rt.view_mut().scroll_to_index(list, 0));
        if mode == 1 {
            let doc = &rt.view().doc;
            assert_eq!(
                rt.view().focused(),
                Some(doc.children(doc.children(list)[0])[1])
            );
        } else {
            assert_eq!(rt.view().focused(), None);
        }
    }
    rt.sender().send(0).unwrap();
    rt.advance(Duration::ZERO);
    rt.view_mut().update().unwrap();
    assert!(rt.view().focused().is_none());
}

#[test]
fn focus_survives_program_render_between_scroll_and_frame() {
    let (mut rt, list) = setup(Rows::new(1_000));
    let focused = row(&rt, list, 1);
    assert!(rt.view_mut().focus(Some(focused), true));
    rt.view_mut().update().unwrap();
    let original = rt.view().doc.handle(focused).unwrap();
    assert!(rt.view_mut().scroll_to(list, 0., 5500.));
    let mut appended = rt.program;
    appended.count += 1;
    rt.sender().send(appended).unwrap();
    assert!(rt.advance(Duration::ZERO).redraw);
    assert!(rt.view().doc.resolve(original).is_none());
    rt.view_mut().update().unwrap();
    assert!(rt.view().focused().is_none());
    assert!(rt.view_mut().scroll_to_index(list, 0));
    assert_eq!(rt.view().focused(), Some(row(&rt, list, 1)));
}

#[test]
fn horizontal_scroll_preserves_pending_height_correction() {
    let mut rows = Rows::new(1_000);
    rows.size = RowHeight::Estimated(20.);
    let (mut rt, list) = setup(rows);
    rt.view_mut().stylist.add_stylesheet(Stylesheet::parse(
        ".list { overflow:auto } button { width:280px }",
    ));
    rt.view_mut().update().unwrap();
    assert!(rt.view_mut().scroll_to_index(list, 500));
    let y = |rt: &Test| {
        rt.view()
            .frame()
            .unwrap()
            .layout
            .get(row(rt, list, 500))
            .unwrap()
            .border_box
            .y
    };
    let before = y(&rt);
    assert!(rt.view_mut().set_row_height(list, 100, 60.));
    assert!(rt.view_mut().scroll_by(list, 80., 0.));
    rt.view_mut().update().unwrap();
    assert_eq!(rt.view().scroll_offset(list).0, 80.);
    assert_eq!(y(&rt), before);
}

struct Scene(fn() -> El<usize>, Vec<usize>);

impl Program for Scene {
    type Msg = usize;
    fn view(&self) -> El<usize> {
        (self.0)()
    }
    fn update(&mut self, message: usize, _: &mut Context<usize>) {
        self.1.push(message);
    }
}

fn scene(build: fn() -> El<usize>) -> (Runtime<Scene, FixedAdvance>, usize) {
    let mut rt = Runtime::new(
        Scene(build, vec![]),
        Stylist::new(MediaEnv {
            width: 320.,
            height: 1200.,
            ..Default::default()
        }),
        FixedAdvance,
    );
    rt.view_mut().update().unwrap();
    let doc = &rt.view().doc;
    let root = doc.children(doc.root())[0];
    (rt, root)
}

#[test]
fn estimated_mode_recomputes_flex_shrink_with_reused_nodes() {
    struct Toggle(bool);
    impl Program for Toggle {
        type Msg = bool;
        fn view(&self) -> El<bool> {
            let item = |i: usize| el("div").key(i).style("height:20px;min-height:0");
            if self.0 {
                virtual_list(2, RowHeight::Estimated(20.), item)
            } else {
                el("div").attr("role", "list").children((0..2).map(item))
            }
            .style("display:flex;flex-direction:column;height:30px;overflow:auto")
        }
        fn update(&mut self, enabled: bool, _: &mut Context<bool>) {
            self.0 = enabled;
        }
    }
    let mut rt = Runtime::new(
        Toggle(false),
        Stylist::new(MediaEnv {
            width: 200.,
            height: 200.,
            ..Default::default()
        }),
        FixedAdvance,
    );
    rt.view_mut().update().unwrap();
    let doc = &rt.view().doc;
    let list = doc.children(doc.root())[0];
    let child = doc.handle(doc.children(list)[0]).unwrap();
    for (enabled, height) in [(false, 15.), (true, 20.), (false, 15.)] {
        rt.sender().send(enabled).unwrap();
        rt.advance(Duration::ZERO);
        rt.view_mut().update().unwrap();
        let node = rt.view().doc.resolve(child).unwrap();
        assert_eq!(
            rt.view()
                .frame()
                .unwrap()
                .layout
                .get(node)
                .unwrap()
                .border_box
                .height,
            height
        );
    }
}

#[test]
fn fixed_rows_keep_content_box_width_and_horizontal_constraints() {
    let (rt, list) = scene(|| {
        let widths = [
            "width:100px",
            "width:60px;min-width:100px",
            "width:160px;max-width:100px",
            "width:calc(50% - 10px)",
            "width:50%;padding:4px 5px 4px 25px",
            "width:96px;padding:4px 10%",
        ];
        virtual_list(widths.len(), RowHeight::Fixed(36.), move |i| {
            let width = widths[i];
            el("div").style(&format!("box-sizing:content-box;padding:4px 20px;{width}"))
        })
        .style("display:flex;flex-direction:column;align-items:start;width:220px;height:216px;overflow:auto")
    });
    assert_eq!(rt.view().doc.children(list).len(), 6);
    for &child in rt.view().doc.children(list) {
        let b = rt
            .view()
            .frame()
            .unwrap()
            .layout
            .get(child)
            .unwrap()
            .border_box;
        assert_eq!((b.width, b.height), (140., 36.));
    }
}

#[test]
fn a_key_remount_cannot_retarget_a_batched_click() {
    use latticeui::view::Action;
    let (mut rt, list) = scene(|| {
        virtual_list(100, RowHeight::Fixed(40.), |i| el("button").on_click(i))
            .overscan(0)
            .style("display:flex;flex-direction:column;height:40px;overflow:auto")
    });
    let first = rt.view().doc.children(list)[0];
    let handle = rt.view().doc.handle(first).unwrap();
    assert!(rt.view_mut().focus(Some(first), true));
    rt.apply(vec![
        Action::Click(first),
        Action::Key {
            target: Some(first),
            event: KeyEvent {
                key: Key::End,
                pressed: true,
                repeat: false,
                modifiers: Default::default(),
                text: None,
            },
        },
        Action::Click(first),
    ]);
    assert!(rt.view().doc.resolve(handle).is_none());
    assert_eq!(rt.program.1, vec![0]);
}

#[test]
fn gaps_use_the_layout_content_height_when_revealing_the_last_row() {
    for gap in ["calc(2px + 2%)", "4%"] {
        let (mut rt, list) = setup(Rows::new(100));
        let style = format!(
            "display:flex;flex-direction:column;box-sizing:content-box;padding:10px 0;row-gap:{gap}"
        );
        rt.view_mut().doc.set_inline_style(list, Some(&style));
        rt.view_mut().update().unwrap();
        assert_eq!(rt.view().doc.virtual_window(list).unwrap().height, 2396.);
        assert!(rt.view_mut().scroll_to_index(list, 99));
        let last_y = |rt: &Test| {
            rt.view()
                .frame()
                .unwrap()
                .layout
                .get(row(rt, list, 99))
                .unwrap()
                .border_box
                .y
        };
        assert_eq!(last_y(&rt), 100.);
        assert!(rt.view_mut().scroll_to(list, 0., f32::MAX));
        rt.view_mut().update().unwrap();
        assert_eq!(last_y(&rt), 90.);
    }
}

#[test]
fn exhausted_measurements_wake_until_the_viewport_is_filled() {
    let (mut rt, list) = scene(|| {
        virtual_list(300, RowHeight::Estimated(2000.), |i| {
            el("div").style(if i == 0 { "height:900px" } else { "height:1px" })
        })
        .overscan(0)
        .style(
            "display:flex;flex-direction:column;height:1000px;overflow:auto;scrollbar-width:none",
        )
    });
    for _ in 0..20 {
        if rt.view().doc.children(list).len() >= 101 {
            break;
        }
        let wake = rt.view().wake().expect("another measurement frame");
        rt.pump(wake);
        rt.view_mut().update().unwrap();
    }
    assert_eq!(rt.view().doc.children(list).len(), 101);
    rt.view_mut().update().unwrap();
    assert_eq!(rt.view().wake(), None);
}

#[test]
fn small_scroll_steps_move_rows_at_large_offsets() {
    let mut model = Rows::new(16_000_000);
    model.size = RowHeight::Fixed(100.);
    let (mut rt, list) = setup(model);
    rt.view_mut().doc.set_inline_style(list, Some("row-gap:0"));
    rt.view_mut().update().unwrap();
    assert!(rt.view_mut().scroll_to(list, 0., 1_500_000_000.));
    rt.view_mut().update().unwrap();
    for (delta, expected) in [(40., -40.), (40., -80.), (-40., -40.), (-40., 0.)] {
        assert!(rt.view_mut().scroll_by(list, 0., delta));
        rt.view_mut().update().unwrap();
        assert_eq!(
            rt.view()
                .frame()
                .unwrap()
                .layout
                .get(row(&rt, list, 15_000_000))
                .unwrap()
                .border_box
                .y,
            expected
        );
    }
}

#[test]
fn positive_tab_order_crosses_the_list_boundary() {
    let (mut rt, root) = scene(|| {
        el("div")
            .child(
                virtual_list(100, RowHeight::Fixed(20.), |i| {
                    el("button").attr("tabindex", if i == 0 { "1" } else { "0" })
                })
                .style("height:60px;display:grid;overflow:auto"),
            )
            .child(el("button").attr("tabindex", "2"))
    });
    let doc = &rt.view().doc;
    let first = doc.children(doc.children(root)[0])[0];
    let outside = doc.children(root)[1];
    rt.view_mut().focus(Some(first), true);
    for (shift, expected) in [(false, outside), (true, first)] {
        rt.dispatch(&Event::Key(KeyEvent {
            key: Key::Tab,
            pressed: true,
            repeat: false,
            modifiers: Modifiers {
                shift,
                ..Default::default()
            },
            text: None,
        }));
        assert_eq!(rt.view().focused(), Some(expected));
    }
}

#[test]
fn presentational_rows_are_flattened_without_hiding_controls() {
    use latticeui::accesskit::Role;
    let (mut rt, _) = scene(|| {
        virtual_list(3, RowHeight::Fixed(30.), |i| {
            let row = el("div").child(el("button").text("Open"));
            match i {
                0 => row.attr("role", "presentation"),
                1 => row.attr("role", "none"),
                _ => row,
            }
        })
        .style("height:100px;display:grid;overflow:auto")
    });
    let tree = rt.accessibility("Tasks", true);
    let roles = |role| tree.nodes.iter().filter(move |(_, n)| n.role() == role);
    assert_eq!(roles(Role::Button).count(), 3);
    assert_eq!(
        roles(Role::ListItem)
            .map(|(_, n)| n.position_in_set())
            .collect::<Vec<_>>(),
        [Some(3)]
    );
}

#[test]
fn touch_pan_outlives_the_mounted_row() {
    let (mut rt, list) = setup(Rows::new(1000));
    let v = rt.view_mut();
    let hit = v.hit_test(10., 10.).unwrap();
    assert_ne!(hit, list);
    let handle = v.doc.handle(hit).unwrap();
    assert!(v.begin_touch_pan(10., 10.));
    assert!(v.touch_pan_by(0., 600.));
    v.update().unwrap();
    assert!(v.doc.resolve(handle).is_none());
    assert!(v.touch_pan_by(0., 100.));
    v.update().unwrap();
    assert_eq!(v.scroll_offset(list).1, 700.);
    v.doc = latticeui::dom::Document::new();
    assert!(!v.touch_pan_by(0., 100.));
}

#[test]
fn touch_pan_accumulates_deltas_before_the_next_frame() {
    let (mut rt, list) = setup(Rows::new(1000));
    let v = rt.view_mut();
    assert!(v.begin_touch_pan(10., 10.));
    assert!(v.touch_pan_by(0., 4.));
    assert!(v.touch_pan_by(0., 5.));
    v.doc.set_classes(list, &["list".into(), "changed".into()]);
    assert!(!v.touch_pan_by(0., 6.));
    v.update().unwrap();
    assert_eq!(v.scroll_offset(list).1, 9.);
}

#[test]
fn interrupted_pointer_press_cannot_click_a_virtual_row() {
    use latticeui::platform::Button;
    for interrupt in 0..5 {
        let (mut rt, _) = scene(|| {
            virtual_list(100, RowHeight::Fixed(40.), |i| el("button").on_click(i))
                .style("display:flex;flex-direction:column;height:120px;overflow:auto")
        });
        let button = |pressed| Event::PointerButton {
            button: Button::Left,
            pressed,
        };
        rt.dispatch(&Event::PointerMoved { x: 10., y: 18. });
        rt.dispatch(&button(true));
        match interrupt {
            0 => {
                rt.dispatch(&Event::Focus(false));
                rt.dispatch(&Event::Focus(true));
            }
            1 => {
                rt.dispatch(&Event::Scroll { dx: 0., dy: 2. });
            }
            2 => {
                rt.view_mut().update().unwrap();
                assert!(rt.view_mut().begin_touch_pan(10., 18.));
                assert!(rt.view_mut().touch_pan_by(0., 2.));
                rt.view_mut().end_touch_pan();
            }
            3 => {
                rt.dispatch(&Event::Resized {
                    width: 330.,
                    height: 1200.,
                    scale: 1.,
                });
            }
            _ => {
                rt.dispatch(&Event::PointerLeft);
                rt.dispatch(&Event::PointerMoved { x: 10., y: 18. });
            }
        }
        rt.view_mut().update().unwrap();
        rt.dispatch(&button(false));
        assert!(rt.program.1.is_empty(), "interrupt {interrupt}");
        rt.dispatch(&button(true));
        rt.dispatch(&button(false));
        assert_eq!(rt.program.1, vec![0]);
    }
}

#[test]
fn uniform_rows_measure_the_css_height_for_the_whole_extent() {
    let (mut rt, list) = setup(Rows {
        size: RowHeight::Uniform(72.),
        ..Rows::new(1_000)
    });
    let assert_extent = |rt: &Test, height: f32| {
        let sc = rt
            .view()
            .scrollers()
            .iter()
            .find(|s| s.node == list)
            .unwrap();
        assert_eq!(sc.max.1, 1000. * (height + 2.) - 102.);
        assert!(rt.view().doc.children(list).len() < 15);
    };
    rt.view_mut()
        .stylist
        .add_stylesheet(Stylesheet::parse("button{height:90px!important}"));
    rt.view_mut().update().unwrap();
    assert_extent(&rt, 90.);
    assert!(rt.view_mut().scroll_to_index(list, 999));
    assert_extent(&rt, 90.);
    assert_eq!(rt.view().scroll_offset(list).1, 91898.);
}
