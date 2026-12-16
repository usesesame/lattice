use latticeui::{
    css::sheet::{MediaEnv, Stylesheet},
    dom::State,
    layout::FixedAdvance,
    platform::{App, Event, Key, KeyEvent},
    raster::Canvas,
    style::{cascade::Stylist, value::Rgba},
    ui::{Context, El, Program, RowHeight, Runtime, el, virtual_list},
};
use std::{cell::RefCell, rc::Rc, time::Duration};

struct Shelf {
    count: usize,
    cols: usize,
    first: usize,
    reverse: bool,
    memo: bool,
    detail: Option<usize>,
    height: RowHeight,
    changed: Option<usize>,
    builds: Rc<RefCell<Vec<usize>>>,
}

#[derive(Clone, Copy, Debug)]
enum Msg {
    Open(usize),
    Back,
    Go(usize),
    Change(usize),
    Reverse,
    Columns,
    Insert,
    Remove,
    Empty,
    Lock,
}

fn name(key: usize) -> String {
    format!("item-{key}")
}
fn target(cx: &mut Context<Msg>, key: usize) {
    cx.focus_item("shelf", key, &name(key), "search");
}

impl Program for Shelf {
    type Msg = Msg;
    fn view(&self) -> El<Msg> {
        if self.detail == Some(usize::MAX) {
            return el("button").id("locked").text("Locked");
        }
        if self.detail.is_some() {
            return el("button").id("back").on_click(Msg::Back).text("Back");
        }
        let Self {
            count,
            first,
            reverse,
            cols,
            changed,
            ..
        } = *self;
        let key = move |p: usize| first + if reverse { count - p - 1 } else { p };
        let position = move |k: usize| {
            let p = k.checked_sub(first)?;
            (p < count).then(|| if reverse { count - p - 1 } else { p })
        };
        let builds = self.builds.clone();
        let height = self.height;
        let version = ((first as u64) << 32) + (count as u64) * 2 + u64::from(reverse);
        let list = virtual_list(count.div_ceil(cols), height, move |row| {
            builds.borrow_mut().push(row);
            let start = row * cols;
            let h = if matches!(height, RowHeight::Estimated(_)) && row % 3 == 1 {
                32
            } else {
                24
            };
            el("div")
                .class("row")
                .style(&format!("height:{h}px"))
                .children((start..(start + cols).min(count)).map(|p| {
                    let k = key(p);
                    el("button")
                        .key(k)
                        .id(&name(k))
                        .class_if("changed", Some(k) == changed)
                        .on_click(Msg::Open(k))
                        .text(if k.is_multiple_of(3) {
                            "دفتر"
                        } else {
                            "Journal"
                        })
                }))
        })
        .collection_keys(count, cols, version, key, position)
        .memoize_rows(move |row| {
            (
                cols,
                row,
                version,
                changed.filter(|&k| position(k).is_some_and(|p| p / cols == row)),
            )
        })
        .overscan(2)
        .id("shelf");
        let main = el("main").child(el("button").id("search").text("Search"));
        if self.memo {
            main.child(latticeui::ui::memo(
                "list",
                (version, cols, changed),
                move || list,
            ))
        } else {
            main.child(list)
        }
    }
    fn update(&mut self, msg: Msg, cx: &mut Context<Msg>) {
        match msg {
            Msg::Open(k) => {
                cx.remember_item("shelf", k);
                self.detail = Some(k);
                cx.focus("back");
            }
            Msg::Back => {
                if let Some(k) = self.detail.take() {
                    target(cx, k);
                }
            }
            Msg::Lock => {
                cx.forget_item();
                cx.focus("locked");
                self.detail = Some(usize::MAX);
            }
            Msg::Go(k) => {
                self.detail = None;
                target(cx, k);
            }
            Msg::Change(k) => self.changed = Some(k),
            Msg::Reverse => self.reverse = !self.reverse,
            Msg::Columns => self.cols = 3 - self.cols,
            Msg::Insert => {
                self.first -= 1;
                self.count += 1;
            }
            Msg::Remove => self.count = self.count.saturating_sub(1),
            Msg::Empty => self.count = 0,
        }
    }
}

type Test = Runtime<Shelf, FixedAdvance>;
fn setup(count: usize, height: RowHeight) -> Test {
    let mut css = Stylist::new(MediaEnv {
        width: 240.,
        height: 160.,
        ..Default::default()
    });
    css.add_stylesheet(Stylesheet::parse("html,body{margin:0} main{container-type:inline-size}
    button{height:24px;width:96px;padding:0;border:0;background:#ededed}
    #shelf{display:grid;grid-template-columns:minmax(0,1fr);align-content:start;height:120px;width:216px;overflow:auto;row-gap:2px;scrollbar-width:none}
    .row{display:flex;width:240px} .row button{flex:none} .changed{background:red;box-shadow:2px 2px 2px #0006}
    button:focus-visible{background:#ffcc44} button:hover{color:#394}
    @container(max-width:230px){button{width:88px}}"));
    let mut rt = Runtime::new(
        Shelf {
            count,
            cols: 2,
            first: 10,
            reverse: false,
            memo: false,
            detail: None,
            height,
            changed: None,
            builds: Default::default(),
        },
        css,
        FixedAdvance,
    );
    rt.view_mut().update().unwrap();
    rt
}
fn id(rt: &Test, needle: &str) -> usize {
    let doc = &rt.view().doc;
    doc.descendants(doc.root())
        .into_iter()
        .find(|&n| {
            doc.element(n)
                .is_some_and(|e| e.id.as_deref() == Some(needle))
        })
        .unwrap_or_else(|| panic!("missing {needle}"))
}
fn send(rt: &mut Test, msg: Msg) {
    rt.sender().send(msg).unwrap();
    rt.advance(Duration::ZERO);
    rt.view_mut().update().unwrap();
}
fn focused(rt: &Test, needle: &str) {
    let n = id(rt, needle);
    assert_eq!(rt.view().focused(), Some(n), "{needle}");
    assert!(rt.view().visible_bounds(n).is_some());
}
fn keys(rt: &Test) -> Vec<String> {
    let d = &rt.view().doc;
    d.descendants(d.root())
        .into_iter()
        .filter_map(|n| d.element(n)?.id.clone().filter(|s| s.starts_with("item-")))
        .collect()
}
fn pixels(c: &Canvas) -> Vec<u8> {
    let mut out = vec![];
    c.write_argb8888(&mut out);
    out
}
fn exact(rt: &Test, c: &Canvas) {
    let s = c.surface_info();
    let mut fresh = Canvas::new(s.width, s.height, s.scale, Rgba::WHITE);
    fresh.draw(&rt.view().frame().unwrap().display_list);
    assert!(pixels(&fresh) == pixels(c));
}
#[test]
fn one_window_for_both_columns_at_every_size() {
    for count in [100, 2000, 10000] {
        for height in [
            RowHeight::Uniform(19.),
            RowHeight::Fixed(24.),
            RowHeight::Estimated(22.),
        ] {
            let mut rt = setup(count, height);
            let list = id(&rt, "shelf");
            let row = count / 2 - 9;
            assert!(rt.view_mut().scroll_to_index(list, row));
            rt.view_mut().scroll_by(list, 11., 7.25);
            rt.view_mut().update().unwrap();
            let start = rt.view().scroll_offset(list);
            assert!(start.0 > 0.);
            let before = keys(&rt);
            for k in [row * 2 + 10, row * 2 + 11] {
                let y = rt.view().visible_bounds(id(&rt, &name(k))).unwrap().y;
                send(&mut rt, Msg::Open(k));
                assert!(keys(&rt).is_empty());
                rt.program.builds.borrow_mut().clear();
                send(&mut rt, Msg::Back);
                focused(&rt, &name(k));
                let list = id(&rt, "shelf");
                let window = rt.view().doc.virtual_window(list).unwrap();
                assert!(window.range.len() <= 12);
                assert_eq!(
                    *rt.program.builds.borrow(),
                    window.range.clone().collect::<Vec<_>>()
                );
                assert_eq!(keys(&rt), before);
                assert_eq!(rt.view().scroll_offset(list), start);
                assert!(
                    (rt.view()
                        .visible_bounds(rt.view().focused().unwrap())
                        .unwrap()
                        .y
                        - y)
                        .abs()
                        <= 1.
                );
            }
        }
    }
}

#[test]
fn reflow_mutation_fallback_and_supersession() {
    let mut rt = setup(1999, RowHeight::Uniform(24.));
    send(&mut rt, Msg::Go(2008));
    focused(&rt, "item-2008");
    for event in [Msg::Columns, Msg::Reverse, Msg::Insert] {
        send(&mut rt, Msg::Open(2008));
        send(&mut rt, event);
        rt.dispatch(&Event::Resized {
            width: 218.,
            height: 150.,
            scale: 1.25,
        });
        rt.view_mut().stylist.env.dark = true;
        rt.view_mut().stylist.add_stylesheet(Stylesheet::parse(
            ":root{font-size:20px}.row button{font-size:1rem}",
        ));
        send(&mut rt, Msg::Back);
        focused(&rt, "item-2008");
        assert_eq!(
            rt.view()
                .visible_bounds(rt.view().focused().unwrap())
                .unwrap()
                .height,
            24.
        );
    }
    send(&mut rt, Msg::Open(2008));
    send(&mut rt, Msg::Remove);
    send(&mut rt, Msg::Back);
    focused(&rt, "search");
    for m in [Msg::Go(109), Msg::Open(109), Msg::Back, Msg::Go(249)] {
        rt.sender().send(m).unwrap();
    }
    rt.advance(Duration::ZERO);
    focused(&rt, "item-249");
    send(&mut rt, Msg::Open(249));
    send(&mut rt, Msg::Empty);
    send(&mut rt, Msg::Back);
    focused(&rt, "search");
    assert!(keys(&rt).is_empty());
}

fn visible_snapshot(
    rt: &mut Test,
) -> Vec<(String, latticeui::layout::Rect, latticeui::accesskit::Rect)> {
    let access = rt.accessibility("Shelf", true);
    keys(rt)
        .into_iter()
        .filter_map(|key| {
            let n = id(rt, &key);
            let r = rt.view().visible_bounds(n)?;
            let hit = rt
                .view()
                .hit_test(r.x + r.width / 2., r.y + r.height / 2.)
                .unwrap();
            assert!(hit == n || rt.view().doc.ancestors(hit).any(|p| p == n));
            let generation = rt.view().doc.handle(n).unwrap().generation();
            let bounds = access
                .nodes
                .iter()
                .find(|(k, _)| k.0 == generation)
                .unwrap()
                .1
                .bounds()
                .unwrap();
            Some((key, r, bounds))
        })
        .collect()
}

#[test]
fn independent_return_pixels_hits_access_and_local_damage() {
    #[cfg(feature = "gpu")]
    let mut gpu =
        latticeui::gpu::GpuRenderer::new_headless(latticeui::gpu::GpuFormat::Bgra8Unorm).unwrap();
    for scale in [1., 1.25, 2.] {
        let mut rt = setup(2000, RowHeight::Fixed(24.));
        let mut fresh = setup(2000, RowHeight::Fixed(24.));
        let canvas = || {
            Canvas::new(
                (240. * scale) as usize,
                (160. * scale) as usize,
                scale,
                Rgba::WHITE,
            )
        };
        let mut c = canvas();
        for r in [&mut rt, &mut fresh] {
            let list = id(r, "shelf");
            r.view_mut().scroll_to(list, 0., 23140.);
            r.view_mut().update().unwrap();
            r.dispatch(&Event::Key(KeyEvent {
                key: Key::Down,
                pressed: true,
                repeat: false,
                text: None,
                modifiers: Default::default(),
            }));
        }
        let k = keys(&rt)
            .into_iter()
            .find(|s| {
                rt.view()
                    .visible_bounds(id(&rt, s))
                    .is_some_and(|b| b.height == 24.)
            })
            .unwrap();
        let key = k[5..].parse().unwrap();
        let control = id(&fresh, &k);
        fresh.view_mut().focus(Some(control), true);
        let mut reference = canvas();
        fresh.draw(&mut reference);
        send(&mut rt, Msg::Open(key));
        rt.draw(&mut c);
        send(&mut rt, Msg::Back);
        rt.draw(&mut c);
        focused(&rt, &k);
        assert!(
            rt.view()
                .doc
                .state(rt.view().focused().unwrap())
                .contains(State::FOCUS_VISIBLE)
        );
        assert_eq!(
            rt.view().scroll_offset(id(&rt, "shelf")),
            fresh.view().scroll_offset(id(&fresh, "shelf"))
        );
        assert_eq!(visible_snapshot(&mut rt), visible_snapshot(&mut fresh));
        assert!(pixels(&c) == pixels(&reference));
        for change in [key + 2, key + 4] {
            let old = pixels(&c);
            rt.program.builds.borrow_mut().clear();
            send(&mut rt, Msg::Change(change));
            assert!(rt.program.builds.borrow().len() <= 2);
            let damage = rt.draw(&mut c);
            assert!(!damage.is_empty() && !damage.contains(&c.full()));
            exact(&rt, &c);
            for (i, (a, b)) in old
                .as_chunks::<4>()
                .0
                .iter()
                .zip(pixels(&c).as_chunks::<4>().0.iter())
                .enumerate()
            {
                if a != b {
                    let (x, y) = (i % c.full().width, i / c.full().width);
                    assert!(
                        damage.iter().any(|d| x >= d.x
                            && x < d.x + d.width
                            && y >= d.y
                            && y < d.y + d.height)
                    );
                }
            }
            #[cfg(feature = "gpu")]
            {
                let frame = gpu
                    .render_offscreen(&rt.view().frame().unwrap().display_list, c.surface_info())
                    .unwrap();
                let diffs: Vec<_> = frame
                    .premul_bgra()
                    .into_iter()
                    .zip(pixels(&c))
                    .map(|(a, b)| a.abs_diff(b))
                    .collect();
                let outside = diffs.iter().filter(|&&d| d > 2).count();
                println!(
                    "scale {scale} worst {} outside {outside}",
                    diffs.iter().max().unwrap()
                );
                assert_eq!(outside, 0);
                assert!(gpu.layer_pool_vram_bytes() <= gpu.layer_pool_cap_bytes());
            }
        }
    }
}

#[test]
fn replacing_a_document_discards_the_old_handlers_and_position() {
    let mut rt = setup(2000, RowHeight::Fixed(24.));
    send(&mut rt, Msg::Go(1801));
    send(&mut rt, Msg::Open(1801));
    let old = id(&rt, "back");
    rt.view_mut().doc = rt.view().doc.clone();
    rt.view_mut().update().unwrap();
    rt.apply(vec![latticeui::view::Action::Click(old)]);
    assert_eq!(rt.program.detail, Some(1801));
    assert!(rt.view().focused().is_none());
    assert!(rt.task_deadline().is_none());
}

#[test]
fn mixed_navigation() {
    for seed in [107_u64, 943, 1801, 65537] {
        let mut rt = setup(2000, RowHeight::Estimated(23.));
        let mut canvas = Canvas::new(240, 160, 1., Rgba::WHITE);
        let mut state = seed;
        let mut trace = std::collections::VecDeque::new();
        let mut counts = [0usize; 12];
        for step in 0..2500 {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            let op = ((state >> 32) % 12) as usize;
            counts[op] += 1;
            let key = 10 + (state as usize % rt.program.count);
            if trace.len() == 16 {
                trace.pop_front();
            }
            trace.push_back((
                [
                    "deep",
                    "back",
                    "scroll",
                    "filter",
                    "sort",
                    "mutate",
                    "resize",
                    "theme",
                    "cancel",
                    "lock",
                    "columns",
                    "supersede",
                ][op],
                key,
            ));
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                rt.program.builds.borrow_mut().clear();
                if let Some(k) = rt.program.detail {
                    send(&mut rt, Msg::Back);
                    focused(&rt, &name(k));
                }
                match op {
                    0 | 1 => {
                        send(&mut rt, Msg::Go(key));
                        focused(&rt, &name(key));
                        send(&mut rt, Msg::Open(key));
                        focused(&rt, "back");
                        if op == 1 {
                            send(&mut rt, Msg::Back);
                            focused(&rt, &name(key));
                        }
                    }
                    2 => {
                        let list = id(&rt, "shelf");
                        rt.view_mut()
                            .scroll_by(list, 0., if state & 1 == 1 { 84. } else { -84. });
                    }
                    3 => {
                        rt.program.count = if rt.program.count == 2000 { 501 } else { 2000 };
                        send(&mut rt, Msg::Go(key));
                        let expected = name(key);
                        focused(
                            &rt,
                            if key >= rt.program.count + 10 {
                                "search"
                            } else {
                                &expected
                            },
                        );
                    }
                    4 => send(&mut rt, Msg::Reverse),
                    5 => send(&mut rt, Msg::Change(key)),
                    6 => {
                        rt.dispatch(&Event::Resized {
                            width: if state & 1 == 1 { 220. } else { 240. },
                            height: 160.,
                            scale: 1.,
                        });
                    }
                    7 => {
                        let dark = rt.view().stylist.env.dark;
                        rt.view_mut().stylist.env.dark = !dark;
                    }
                    8 => {
                        rt.dispatch(&Event::TouchDown {
                            id: 4,
                            x: 36.,
                            y: 45.,
                        });
                        rt.dispatch(&Event::TouchCancel);
                        rt.dispatch(&Event::TouchUp { id: 4 });
                        assert_eq!(rt.program.detail, None);
                    }
                    9 => {
                        rt.dispatch(&Event::TouchDown {
                            id: 4,
                            x: 36.,
                            y: 45.,
                        });
                        send(&mut rt, Msg::Lock);
                        rt.dispatch(&Event::TouchUp { id: 4 });
                        rt.advance(latticeui::view::HOLD_DELAY);
                        rt.draw(&mut canvas);
                        exact(&rt, &canvas);
                        focused(&rt, "locked");
                        assert!(keys(&rt).is_empty());
                        send(&mut rt, Msg::Go(key));
                    }
                    10 => send(&mut rt, Msg::Columns),
                    _ => {
                        for k in [10, key] {
                            rt.sender().send(Msg::Go(k)).unwrap();
                        }
                        rt.advance(Duration::ZERO);
                        focused(&rt, &name(key));
                    }
                }
                rt.advance(Duration::from_millis(16));
                rt.draw(&mut canvas);
                exact(&rt, &canvas);
                assert!(rt.view().doc.len() < 180);
                assert!(rt.task_deadline().is_none());
                assert!(rt.view().focused().is_none_or(|n| rt.view().focusable(n)));
                assert!(rt.view().frame().unwrap().display_list.items.len() < 300);
            }));
            assert!(result.is_ok(), "seed {seed} step {step} replay {trace:?}");
        }
        assert!(counts.iter().all(|&n| n > 0));
        println!("seed {seed} events {counts:?}");
    }
}

#[test]
fn horizontal_reflow_reveals_the_current_column_before_focus_falls_back() {
    for width in [96., 156.] {
        let mut rt = setup(2000, RowHeight::Fixed(24.));
        send(&mut rt, Msg::Go(1801));
        send(&mut rt, Msg::Open(1801));
        rt.view_mut()
            .stylist
            .add_stylesheet(Stylesheet::parse(&format!("#shelf{{width:{width}px}}")));
        send(&mut rt, Msg::Back);
        let check = |rt: &Test, key| {
            focused(rt, &name(key));
            let bounds = rt.view().visible_bounds(id(rt, &name(key))).unwrap();
            assert_eq!(bounds.width, 96.);
            assert_eq!(bounds.height, 24.);
        };
        check(&rt, 1801);
        send(&mut rt, Msg::Go(1800));
        check(&rt, 1800);
        rt.focus_item("shelf", 1801, "item-1801", "search", true);
        check(&rt, 1801);
    }
}

#[test]
fn a_replacement_document_rejects_access_ids_after_tree_refresh() {
    use latticeui::platform::{AccessAction, AccessRequest};
    let mut rt = setup(2000, RowHeight::Fixed(24.));
    send(&mut rt, Msg::Go(1801));
    send(&mut rt, Msg::Open(1801));
    let old = rt.accessibility("Shelf", true).focus.0;
    assert_ne!(old, 0);
    rt.view_mut().doc = rt.view().doc.clone();
    let tree = rt.accessibility("Shelf", false);
    assert_eq!(tree.focus.0, 0);
    let next = rt.view().doc.handle(id(&rt, "back")).unwrap().generation();
    assert!(tree.nodes.iter().any(|(id, _)| id.0 == next));
    let focus = |target| {
        Event::Access(AccessRequest {
            target,
            action: AccessAction::Focus,
        })
    };
    rt.dispatch(&focus(old));
    assert!(rt.view().focused().is_none());
    rt.dispatch(&focus(next));
    focused(&rt, "back");
}

#[test]
fn queued_focus_reaches_a_reused_list() {
    let mut rt = setup(2000, RowHeight::Fixed(24.));
    rt.program.memo = true;
    send(&mut rt, Msg::Go(10));
    let list = rt.view().doc.handle(id(&rt, "shelf")).unwrap();
    rt.program.builds.borrow_mut().clear();
    send(&mut rt, Msg::Go(11));
    focused(&rt, "item-11");
    assert!(rt.program.builds.borrow().is_empty());
    send(&mut rt, Msg::Go(1801));
    focused(&rt, "item-1801");
    assert_eq!(rt.view().doc.resolve(list), Some(id(&rt, "shelf")));
    send(&mut rt, Msg::Go(5000));
    focused(&rt, "search");
}

#[test]
fn replacement_keeps_the_runtime_and_virtual_scrolling_live() {
    for frame_first in [true, false] {
        let mut rt = setup(2000, RowHeight::Fixed(24.));
        send(&mut rt, Msg::Go(1801));
        send(&mut rt, Msg::Open(1801));
        rt.view_mut().doc = if frame_first {
            latticeui::dom::Document::new()
        } else {
            rt.view().doc.clone()
        };
        if frame_first {
            rt.view_mut().update().unwrap();
        }
        send(&mut rt, Msg::Go(10));
        focused(&rt, "item-10");
        let list = id(&rt, "shelf");
        assert!(rt.view_mut().scroll_to_index(list, 895));
        rt.view_mut().update().unwrap();
        let card = id(&rt, "item-1801");
        rt.apply(vec![latticeui::view::Action::Click(card)]);
        assert_eq!(rt.program.detail, Some(1801));
        send(&mut rt, Msg::Back);
        focused(&rt, "item-1801");
    }
}
