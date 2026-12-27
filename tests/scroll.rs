use latticeui::css::sheet::{MediaEnv, Stylesheet};
use latticeui::dom::{Document, Element, NodeId, State};
use latticeui::layout::FixedAdvance;
use latticeui::paint::Item;
use latticeui::platform::{Button, Event, Key, KeyEvent, Modifiers};
use latticeui::style::cascade::Stylist;
use latticeui::style::value::Rgba;
use latticeui::view::{Action, View};

const CSS: &str = "
.box { width: 200px; height: 100px; overflow-y: auto }
.item { height: 30px }
.rel { position: relative; height: 30px }
.abs { position: absolute; left: 0; top: 0; width: 10px; height: 10px }
.shut { width: 200px; height: 50px; overflow: hidden }
.inner { height: 60px; overflow-y: scroll }
.thin { scrollbar-width: thin }
.none { scrollbar-width: none }
.red { scrollbar-color: rgb(255, 0, 0) rgb(0, 0, 255) }
.cover { position: absolute; left: 0; top: 0; width: 400px; height: 300px }
button { display: block; height: 30px; width: 100px }
input { padding: 0 }
.pin { position: fixed; left: 300px; top: 40px; width: 50px; height: 20px }
.low { top: 200px }
.far { position: fixed; left: 0; top: 1000px; width: 10px; height: 10px }
.pop { position: absolute; left: 250px; top: 0; width: 100px; height: 100px }
.lid { position: absolute; left: 190px; top: 0; width: 10px; height: 100px }
.wrap { padding: 10px }
.top { position: relative; z-index: 10; height: 20px }
.mid { position: absolute; left: 300px; top: 40px; width: 50px; height: 20px; z-index: 5 }
.drop { position: absolute; left: 250px; top: 200px }
.stable { scrollbar-gutter: stable }
.open { overflow: visible }
";

fn view_with(css: &str, build: impl FnOnce(&mut Document)) -> View<FixedAdvance> {
    let mut doc = Document::new();
    build(&mut doc);
    let mut stylist = Stylist::new(MediaEnv {
        width: 400.0,
        height: 300.0,
        ..MediaEnv::default()
    });
    let sheet = Stylesheet::parse(css);
    assert!(sheet.warnings.is_empty(), "{:?}", sheet.warnings);
    stylist.add_stylesheet(sheet);
    let mut v = View::new(doc, stylist, FixedAdvance);
    v.update().expect("layout");
    v
}

fn list(doc: &mut Document, parent: NodeId, class: &str, n: usize) -> (NodeId, Vec<NodeId>) {
    let b = doc.append(parent, Element::new("div").class(class));
    let items = (0..n)
        .map(|_| doc.append(b, Element::new("div").class("item")))
        .collect();
    (b, items)
}

fn top(v: &View<FixedAdvance>, n: NodeId) -> f32 {
    v.frame()
        .and_then(|f| f.layout.get(n))
        .expect("box")
        .border_box
        .y
}

fn send(v: &mut View<FixedAdvance>, e: Event) -> (bool, Vec<Action>) {
    let mut actions = Vec::new();
    let redraw = v.handle(&e, &mut actions).redraw;
    v.update().expect("layout");
    (redraw, actions)
}

fn wheel(v: &mut View<FixedAdvance>, x: f32, y: f32, dy: f32) -> bool {
    send(v, Event::PointerMoved { x, y });
    send(v, Event::Scroll { dx: 0.0, dy }).0
}

fn key(k: Key) -> KeyEvent {
    KeyEvent {
        key: k,
        pressed: true,
        repeat: false,
        text: None,
        modifiers: Modifiers::default(),
    }
}

#[test]
fn the_wheel_moves_the_content_and_hit_testing_follows_without_a_new_layout() {
    let mut items = Vec::new();
    let mut boxed = 0;
    let mut v = view_with(CSS, |d| {
        let (b, i) = list(d, d.root(), "box", 10);
        boxed = b;
        items = i;
    });
    assert_eq!(top(&v, items[1]), 30.0);
    assert!(wheel(&mut v, 50.0, 50.0, 45.0));
    assert_eq!(v.scroll_offset(boxed), (0.0, 45.0));
    assert_eq!(top(&v, items[1]), -15.0);
    assert_eq!(v.hit_test(50.0, 20.0), Some(items[2]));
    assert!(v.frame().expect("frame").layout_reused);
}

#[test]
fn offsets_stay_inside_the_scrollable_range_and_bad_deltas_do_nothing() {
    let mut items = Vec::new();
    let mut boxed = 0;
    let mut v = view_with(CSS, |d| {
        let (b, i) = list(d, d.root(), "box", 10);
        boxed = b;
        items = i;
    });
    wheel(&mut v, 50.0, 50.0, 1e9);
    assert_eq!(v.scroll_offset(boxed), (0.0, 200.0));
    for n in &items[4..] {
        v.doc.remove(*n).expect("remove");
    }
    v.update().expect("layout");
    assert_eq!(v.scroll_offset(boxed), (0.0, 20.0));
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert!(!send(&mut v, Event::Scroll { dx: bad, dy: bad }).0);
        assert_eq!(v.scroll_offset(boxed), (0.0, 20.0));
    }
    assert!(!v.scroll_to(boxed, f32::NAN, f32::NAN));
    assert_eq!(v.scroll_offset(boxed), (0.0, 20.0));
    assert!(v.scroll_to(boxed, f32::INFINITY, 10.0));
    assert_eq!(v.scroll_offset(boxed), (0.0, 10.0));
    assert!(!v.scroll_to(boxed, 0.0, f32::NEG_INFINITY));
    assert_eq!(v.scroll_offset(boxed), (0.0, 10.0));
    v.scroll_by(boxed, 0.0, f32::MAX);
    assert_eq!(v.scroll_offset(boxed), (0.0, 20.0));
    v.scroll_by(boxed, 0.0, -f32::MAX);
    assert_eq!(v.scroll_offset(boxed), (0.0, 0.0));
}

#[test]
fn hidden_overflow_takes_no_wheel_and_nothing_else_moves() {
    let mut shut = 0;
    let mut v = view_with(CSS, |d| {
        shut = list(d, d.root(), "shut", 10).0;
    });
    assert!(!wheel(&mut v, 50.0, 20.0, 40.0));
    assert_eq!(v.scroll_offset(shut), (0.0, 0.0));
    assert!(v.scrollers().is_empty());
}

#[test]
fn the_wheel_chains_outward_at_a_limit_and_from_pending_offsets() {
    let (mut outer, mut inner) = (0, 0);
    let mut v = view_with(CSS, |d| {
        let (o, _) = list(d, d.root(), "box", 0);
        outer = o;
        let (i, _) = list(d, o, "inner", 4);
        inner = i;
        for _ in 0..6 {
            d.append(o, Element::new("div").class("item"));
        }
    });
    send(&mut v, Event::PointerMoved { x: 20.0, y: 20.0 });
    let mut actions = Vec::new();
    for _ in 0..3 {
        v.handle(&Event::Scroll { dx: 0.0, dy: 50.0 }, &mut actions);
    }
    v.update().expect("layout");
    assert_eq!(v.scroll_offset(inner), (0.0, 60.0));
    assert_eq!(v.scroll_offset(outer), (0.0, 50.0));
    send(&mut v, Event::PointerMoved { x: 20.0, y: 5.0 });
    send(
        &mut v,
        Event::Scroll {
            dx: 0.0,
            dy: -500.0,
        },
    );
    assert_eq!(v.scroll_offset(inner), (0.0, 0.0));
    assert_eq!(v.scroll_offset(outer), (0.0, 50.0));
}

#[test]
fn an_offset_moves_what_its_containing_block_chain_holds_and_nothing_else() {
    let (mut boxed, mut inside, mut escaped) = (0, 0, 0);
    let mut v = view_with(CSS, |d| {
        let (b, _) = list(d, d.root(), "box", 10);
        boxed = b;
        let rel = d.append(b, Element::new("div").class("rel"));
        inside = d.append(rel, Element::new("div").class("abs"));
        escaped = d.append(b, Element::new("div").class("abs"));
    });
    let (i0, e0) = (top(&v, inside), top(&v, escaped));
    assert!(v.scroll_by(boxed, 0.0, 70.0));
    v.update().expect("layout");
    assert_eq!(top(&v, inside), i0 - 70.0);
    assert_eq!(top(&v, escaped), e0);
}

#[test]
fn an_offset_belongs_to_its_node_and_a_reused_slot_starts_at_zero() {
    let mut boxed = 0;
    let mut v = view_with(CSS, |d| {
        boxed = list(d, d.root(), "box", 10).0;
    });
    v.scroll_by(boxed, 0.0, 90.0);
    v.update().expect("layout");
    assert_eq!(v.scroll_offset(boxed), (0.0, 90.0));
    v.doc.remove(boxed).expect("remove");
    let again = v.doc.append(v.doc.root(), Element::new("div").class("box"));
    for _ in 0..10 {
        v.doc.append(again, Element::new("div").class("item"));
    }
    assert_eq!(again, boxed, "the test needs the slot to be reused");
    v.update().expect("layout");
    assert_eq!(v.scroll_offset(again), (0.0, 0.0));
    assert_eq!(v.scrollers().first().map(|s| s.offset), Some((0.0, 0.0)));
}

#[test]
fn keys_scroll_around_the_focused_element_unless_it_takes_text() {
    let mut boxed = 0;
    let mut first = 0;
    let mut field = 0;
    let mut v = view_with(CSS, |d| {
        let b = d.append(d.root(), Element::new("div").class("box"));
        boxed = b;
        first = d.append(b, Element::new("button"));
        for _ in 0..9 {
            d.append(b, Element::new("button"));
        }
        field = d.append(b, Element::new("input"));
    });
    v.focus(Some(first), true);
    assert!(v.default_key(&key(Key::Down)));
    v.update().expect("layout");
    assert_eq!(v.scroll_offset(boxed), (0.0, 40.0));
    assert!(v.default_key(&key(Key::End)));
    v.update().expect("layout");
    assert_eq!(v.scroll_offset(boxed), (0.0, 219.0));
    assert!(v.default_key(&key(Key::PageUp)));
    v.update().expect("layout");
    assert_eq!(v.scroll_offset(boxed), (0.0, 131.5));
    v.focus(Some(field), true);
    assert!(!v.default_key(&key(Key::Home)));
    v.update().expect("layout");
    assert_eq!(v.scroll_offset(boxed), (0.0, 131.5));
    let mut ctrl = key(Key::Home);
    ctrl.modifiers.ctrl = true;
    v.focus(Some(first), true);
    assert!(!v.default_key(&ctrl));
}

#[test]
fn tab_scrolls_the_newly_focused_element_into_view() {
    let mut boxed = 0;
    let mut buttons = Vec::new();
    let mut v = view_with(CSS, |d| {
        let b = d.append(d.root(), Element::new("div").class("box"));
        boxed = b;
        buttons = (0..10)
            .map(|_| d.append(b, Element::new("button")))
            .collect();
    });
    for _ in 0..5 {
        send(&mut v, Event::Key(key(Key::Tab)));
    }
    assert_eq!(v.focused(), Some(buttons[4]));
    assert_eq!(v.scroll_offset(boxed), (0.0, 85.0));
    let b = top(&v, buttons[4]);
    assert!((0.0..=70.0).contains(&b), "{b}");
    let mut back = key(Key::Tab);
    back.modifiers.shift = true;
    for _ in 0..4 {
        send(&mut v, Event::Key(back.clone()));
    }
    assert_eq!(v.focused(), Some(buttons[0]));
    assert_eq!(v.scroll_offset(boxed), (0.0, 0.0));
}

#[test]
fn hover_follows_the_content_that_scrolled_under_a_still_pointer() {
    let mut items = Vec::new();
    let mut v = view_with(CSS, |d| {
        items = list(d, d.root(), "box", 10).1;
    });
    send(&mut v, Event::PointerMoved { x: 50.0, y: 10.0 });
    assert!(v.doc.state(items[0]).contains(State::HOVER));
    send(&mut v, Event::Scroll { dx: 0.0, dy: 60.0 });
    assert!(!v.doc.state(items[0]).contains(State::HOVER));
    assert!(v.doc.state(items[2]).contains(State::HOVER));
}

fn fills(v: &View<FixedAdvance>) -> Vec<(latticeui::layout::Rect, Rgba)> {
    v.frame()
        .expect("frame")
        .display_list
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Fill { rect, color, .. } => Some((*rect, *color)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_thumb_is_an_overlay_sized_like_webkitgtk_and_follows_scrollbar_color() {
    let mut boxed = 0;
    let v = view_with(CSS, |d| {
        boxed = list(d, d.root(), "box", 10).0;
    });
    let thumbs = fills(&v);
    assert_eq!(thumbs.len(), 2, "{thumbs:?}");
    let rect = |x, y, width, height| latticeui::layout::Rect {
        x,
        y,
        width,
        height,
    };
    assert_eq!(thumbs[0].0, rect(193.0, 6.0, 5.0, 28.0));
    assert_eq!(thumbs[0].1, Rgba::new(1.0, 1.0, 1.0, 0.4));
    assert_eq!(thumbs[1].0, rect(194.0, 7.0, 3.0, 26.0));
    let v = view_with(CSS, |d| {
        list(d, d.root(), "box", 3);
    });
    assert!(fills(&v).is_empty());
    let v = view_with(CSS, |d| {
        list(d, d.root(), "box none", 10);
    });
    assert!(fills(&v).is_empty());
    let v = view_with(CSS, |d| {
        list(d, d.root(), "box thin red", 100);
    });
    let f = fills(&v);
    assert_eq!(f.len(), 3, "{f:?}");
    assert_eq!(f[0].1, Rgba::new(0.0, 0.0, 1.0, 1.0));
    assert_eq!(f[2].1, Rgba::new(1.0, 0.0, 0.0, 1.0));
    assert_eq!(f[1].0, rect(193.0, 6.0, 5.0, 28.0));
    let v = view_with(CSS, |d| {
        list(d, d.root(), "box", 4);
    });
    let f = fills(&v);
    assert_eq!(f[0].0, rect(193.0, 6.0, 5.0, 71.0));
    let _ = boxed;
}

#[test]
fn the_thumb_edge_is_dark_in_a_dark_scheme() {
    let mut doc = Document::new();
    let root = doc.root();
    list(&mut doc, root, "box", 10);
    let mut stylist = Stylist::new(MediaEnv {
        width: 400.0,
        height: 300.0,
        dark: true,
        ..MediaEnv::default()
    });
    stylist.add_stylesheet(Stylesheet::parse(CSS));
    let mut v = View::new(doc, stylist, FixedAdvance);
    v.update().expect("layout");
    let f = fills(&v);
    assert_eq!(f[0].1, Rgba::new(0.0, 0.0, 0.0, 0.2));
}

fn width(v: &View<FixedAdvance>, n: NodeId) -> f32 {
    v.frame()
        .and_then(|f| f.layout.get(n))
        .expect("box")
        .border_box
        .width
}

#[test]
fn an_overlay_thumb_takes_no_room_even_with_a_stable_gutter() {
    for class in [
        "box",
        "box stable",
        "box stable thin",
        "box stable none",
        "box stable open",
    ] {
        for n in [3, 10] {
            let mut items = Vec::new();
            let v = view_with(CSS, |d| {
                items = list(d, d.root(), class, n).1;
            });
            assert_eq!(width(&v, items[0]), 200.0, "{class} with {n} items");
        }
    }
}

fn press(v: &mut View<FixedAdvance>, x: f32, y: f32, pressed: bool) -> Vec<Action> {
    send(v, Event::PointerMoved { x, y });
    send(
        v,
        Event::PointerButton {
            button: Button::Left,
            pressed,
        },
    )
    .1
}

#[test]
fn dragging_a_thumb_scrolls_and_never_clicks_or_focuses_what_is_under_it() {
    let mut boxed = 0;
    let mut v = view_with(CSS, |d| {
        let b = d.append(d.root(), Element::new("div").class("box"));
        boxed = b;
        for _ in 0..10 {
            d.append(b, Element::new("button").style("width: 200px"));
        }
    });
    let mut actions = press(&mut v, 195.0, 10.0, true);
    actions.extend(press(&mut v, 195.0, 42.0, false));
    assert!(
        !actions
            .iter()
            .any(|a| matches!(a, Action::Click(_) | Action::FocusChanged(_))),
        "{actions:?}"
    );
    assert_eq!(v.focused(), None);
    let moved = v.scroll_offset(boxed).1;
    assert!((moved - 32.0 * 200.0 / 60.0).abs() < 0.5, "{moved}");
    let (_, after) = send(&mut v, Event::PointerMoved { x: 195.0, y: 90.0 });
    assert!(after.is_empty());
    assert_eq!(v.scroll_offset(boxed).1, moved);
}

#[test]
fn a_covered_thumb_cannot_be_grabbed_and_losing_focus_ends_a_drag() {
    let mut boxed = 0;
    let mut cover = 0;
    let mut v = view_with(CSS, |d| {
        boxed = list(d, d.root(), "box", 10).0;
        cover = d.append(d.root(), Element::new("div").class("cover"));
    });
    let actions = press(&mut v, 195.0, 10.0, true);
    press(&mut v, 195.0, 60.0, false);
    assert_eq!(v.scroll_offset(boxed), (0.0, 0.0));
    assert!(actions.is_empty() || !actions.contains(&Action::Click(boxed)));
    v.doc.remove(cover).expect("remove");
    v.update().expect("layout");
    press(&mut v, 195.0, 10.0, true);
    send(&mut v, Event::Focus(false));
    send(&mut v, Event::PointerMoved { x: 195.0, y: 80.0 });
    assert_eq!(v.scroll_offset(boxed), (0.0, 0.0));
}

#[test]
fn the_viewport_scrolls_a_tall_page_unless_the_root_hides_overflow() {
    let mut items = Vec::new();
    let mut v = view_with(CSS, |d| {
        items = (0..20)
            .map(|_| d.append(d.root(), Element::new("div").class("item")))
            .collect();
    });
    let root = v.doc.root();
    assert!(wheel(&mut v, 50.0, 50.0, 100.0));
    assert_eq!(v.scroll_offset(root), (0.0, 100.0));
    assert_eq!(top(&v, items[0]), -100.0);
    assert!(wheel(&mut v, 50.0, 50.0, 1000.0));
    assert_eq!(v.scroll_offset(root), (0.0, 300.0));
    let mut v = view_with(&format!("{CSS} :root {{ overflow: hidden }}"), |d| {
        for _ in 0..20 {
            d.append(d.root(), Element::new("div").class("item"));
        }
    });
    assert!(!wheel(&mut v, 50.0, 50.0, 100.0));
}

mod app {
    use super::*;
    use latticeui::ui::{Context, El, Program, Runtime, el};

    struct Boxes {
        order: Vec<u32>,
        eat_down: bool,
        focus: Option<String>,
    }

    #[derive(Clone)]
    enum Msg {
        Ate,
    }

    impl Program for Boxes {
        type Msg = Msg;
        fn view(&self) -> El<Msg> {
            let eat = self.eat_down;
            el("div").children(self.order.iter().map(|k| {
                el("div")
                    .key(k)
                    .id(&format!("box{k}"))
                    .class("box")
                    .on_key(move |e: &KeyEvent| (eat && e.key == Key::Down).then_some(Msg::Ate))
                    .children(
                        (0..10)
                            .map(|i| el("button").id(&format!("b{k}-{i}")).attr("tabindex", "0")),
                    )
            }))
        }
        fn update(&mut self, _: Msg, cx: &mut Context<Self::Msg>) {
            if let Some(id) = self.focus.take() {
                cx.focus(&id);
            }
        }
    }

    fn find(rt: &Runtime<Boxes, FixedAdvance>, id: &str) -> NodeId {
        let doc = &rt.view().doc;
        doc.descendants(doc.root())
            .into_iter()
            .find(|n| doc.element(*n).and_then(|e| e.id.as_deref()) == Some(id))
            .expect("id")
    }

    fn runtime(eat_down: bool) -> Runtime<Boxes, FixedAdvance> {
        let mut s = Stylist::new(MediaEnv {
            width: 400.0,
            height: 300.0,
            ..MediaEnv::default()
        });
        s.add_stylesheet(Stylesheet::parse(CSS));
        let mut rt = Runtime::new(
            Boxes {
                order: vec![1, 2],
                eat_down,
                focus: None,
            },
            s,
            FixedAdvance,
        );
        rt.view_mut().update().expect("layout");
        rt
    }

    #[test]
    fn a_key_the_app_handles_does_not_scroll_and_one_it_ignores_does() {
        let mut rt = runtime(true);
        let first = find(&rt, "b1-0");
        let boxed = find(&rt, "box1");
        rt.view_mut().focus(Some(first), true);
        rt.dispatch(&Event::Key(key(Key::Down)));
        rt.view_mut().update().expect("layout");
        assert_eq!(rt.view().scroll_offset(boxed), (0.0, 0.0));
        let mut rt = runtime(false);
        let first = find(&rt, "b1-0");
        let boxed = find(&rt, "box1");
        rt.view_mut().focus(Some(first), true);
        assert!(rt.dispatch(&Event::Key(key(Key::Down))).redraw);
        rt.view_mut().update().expect("layout");
        assert_eq!(rt.view().scroll_offset(boxed), (0.0, 40.0));
    }

    #[test]
    fn a_keyed_reorder_keeps_each_offset_and_app_focus_scrolls_into_view() {
        let mut rt = runtime(true);
        let one = find(&rt, "box1");
        let two = find(&rt, "box2");
        rt.view_mut().scroll_by(two, 0.0, 70.0);
        rt.view_mut().update().expect("layout");
        rt.program.order = vec![2, 1];
        rt.program.focus = Some("b1-9".into());
        let b10 = find(&rt, "b1-0");
        rt.view_mut().focus(Some(b10), true);
        rt.dispatch(&Event::Key(key(Key::Down)));
        rt.view_mut().update().expect("layout");
        assert_eq!(find(&rt, "box2"), two);
        assert_eq!(rt.view().scroll_offset(two), (0.0, 70.0));
        assert_eq!(rt.view().focused(), Some(find(&rt, "b1-9")));
        assert_eq!(rt.view().scroll_offset(one), (0.0, 200.0));
    }
}

#[test]
fn fixed_boxes_ignore_every_scroll_offset_escape_clips_and_add_no_range() {
    let (mut boxed, mut inside, mut outside) = (0, 0, 0);
    let mut v = view_with(CSS, |d| {
        let (b, _) = list(d, d.root(), "box", 10);
        boxed = b;
        inside = d.append(b, Element::new("div").class("pin"));
        for _ in 0..20 {
            d.append(d.root(), Element::new("div").class("item"));
        }
        outside = d.append(d.root(), Element::new("div").class("pin").class("low"));
    });
    let root = v.doc.root();
    assert_eq!((top(&v, inside), top(&v, outside)), (40.0, 200.0));
    assert!(wheel(&mut v, 50.0, 50.0, 50.0));
    assert_eq!(v.scroll_offset(boxed), (0.0, 50.0));
    assert!(wheel(&mut v, 380.0, 200.0, 100.0));
    assert_eq!(v.scroll_offset(root), (0.0, 100.0));
    assert_eq!((top(&v, inside), top(&v, outside)), (40.0, 200.0));
    assert_eq!(v.hit_test(310.0, 50.0), Some(inside));
    assert_eq!(v.hit_test(310.0, 210.0), Some(outside));

    let mut far = 0;
    let v = view_with(CSS, |d| {
        far = d.append(d.root(), Element::new("div").class("far"));
    });
    assert!(v.scrollers().iter().all(|s| s.node != v.doc.root()));
    assert_eq!(top(&v, far), 1000.0);
}

#[test]
fn the_wheel_and_thumbs_follow_the_containing_block_chain_not_the_dom() {
    let (mut boxed, mut pop) = (0, 0);
    let mut v = view_with(CSS, |d| {
        boxed = list(d, d.root(), "box", 10).0;
        pop = d.append(boxed, Element::new("div").class("pop"));
    });
    assert!(!wheel(&mut v, 300.0, 50.0, 40.0));
    assert_eq!(v.scroll_offset(boxed), (0.0, 0.0));
    assert!(wheel(&mut v, 50.0, 50.0, 40.0));
    assert_eq!(v.scroll_offset(boxed), (0.0, 40.0));

    let mut v = view_with(CSS, |d| {
        boxed = list(d, d.root(), "box", 10).0;
        d.append(boxed, Element::new("div").class("lid"));
    });
    press(&mut v, 197.0, 10.0, true);
    send(&mut v, Event::PointerMoved { x: 197.0, y: 80.0 });
    press(&mut v, 197.0, 80.0, false);
    assert_eq!(v.scroll_offset(boxed), (0.0, 0.0));
}

#[test]
fn space_scrolls_a_focusable_scroller_and_a_held_space_on_a_button_does_nothing() {
    let mut boxed = 0;
    let mut v = view_with(CSS, |d| {
        boxed = d.append(
            d.root(),
            Element::new("div").class("box").attr("tabindex", "0"),
        );
        for _ in 0..10 {
            d.append(boxed, Element::new("div").class("item"));
        }
    });
    v.focus(Some(boxed), true);
    let (_, actions) = send(&mut v, Event::Key(key(Key::Space)));
    let [Action::Key { event, .. }] = actions.as_slice() else {
        panic!("{actions:?}");
    };
    assert!(v.default_key(event));
    assert_eq!(v.scroll_offset(boxed), (0.0, 87.5));

    let mut first = 0;
    let mut v = view_with(CSS, |d| {
        boxed = d.append(d.root(), Element::new("div").class("box"));
        first = d.append(boxed, Element::new("button"));
        for _ in 0..9 {
            d.append(boxed, Element::new("button"));
        }
    });
    v.focus(Some(first), true);
    let mut held = key(Key::Space);
    held.repeat = true;
    assert_eq!(send(&mut v, Event::Key(held)).1, vec![]);
    let mut enter = key(Key::Enter);
    enter.repeat = true;
    assert_eq!(send(&mut v, Event::Key(enter)).1, vec![]);
    assert_eq!(v.scroll_offset(boxed), (0.0, 0.0));
    assert_eq!(
        send(&mut v, Event::Key(key(Key::Space))).1,
        vec![Action::Click(first)]
    );
}

#[test]
fn scroll_keys_fall_back_from_focus_to_the_pointer_and_page_by_the_moved_scroller() {
    let (mut lone, mut boxed) = (0, 0);
    let mut v = view_with(CSS, |d| {
        lone = d.append(d.root(), Element::new("button"));
        boxed = list(d, d.root(), "box", 10).0;
    });
    v.focus(Some(lone), true);
    send(&mut v, Event::PointerMoved { x: 50.0, y: 80.0 });
    assert!(v.default_key(&key(Key::Down)));
    assert_eq!(v.scroll_offset(boxed), (0.0, 40.0));
    assert!(v.default_key(&key(Key::PageDown)));
    assert_eq!(v.scroll_offset(boxed), (0.0, 127.5));
    assert!(!v.default_key(&key(Key::Tab)));
}

#[test]
fn a_drag_ends_when_the_pointer_leaves() {
    let mut boxed = 0;
    let mut v = view_with(CSS, |d| {
        boxed = list(d, d.root(), "box", 10).0;
    });
    press(&mut v, 197.0, 10.0, true);
    send(&mut v, Event::PointerLeft);
    send(&mut v, Event::PointerMoved { x: 197.0, y: 80.0 });
    assert_eq!(v.scroll_offset(boxed), (0.0, 0.0));
}

#[test]
fn active_clears_on_release_after_the_pressed_node_is_removed() {
    let (mut wrap, mut b) = (0, 0);
    let mut v = view_with(CSS, |d| {
        wrap = d.append(d.root(), Element::new("div").class("wrap"));
        b = d.append(wrap, Element::new("button"));
    });
    press(&mut v, 20.0, 20.0, true);
    assert!(v.doc.state(wrap).contains(State::ACTIVE));
    v.doc.remove(b).expect("remove");
    v.update().expect("layout");
    press(&mut v, 20.0, 20.0, false);
    assert!(!v.doc.state(wrap).contains(State::ACTIVE));
    assert!(!v.doc.state(v.doc.root()).contains(State::ACTIVE));

    let mut v = view_with(CSS, |d| {
        wrap = d.append(d.root(), Element::new("div").class("wrap"));
        b = d.append(wrap, Element::new("button"));
    });
    press(&mut v, 20.0, 20.0, true);
    v.doc.remove(b).expect("remove");
    send(&mut v, Event::Focus(false));
    assert!(!v.doc.state(wrap).contains(State::ACTIVE));
}

#[test]
fn a_fixed_box_stacks_its_children_and_focus_ignores_scrollers_it_escaped() {
    let (mut child, mut mid) = (0, 0);
    let v = view_with(CSS, |d| {
        let pin = d.append(d.root(), Element::new("div").class("pin"));
        child = d.append(pin, Element::new("div").class("top"));
        mid = d.append(d.root(), Element::new("div").class("mid"));
    });
    assert_eq!(v.hit_test(310.0, 50.0), Some(mid));
    assert_ne!(v.hit_test(310.0, 50.0), Some(child));

    let (mut boxed, mut drop) = (0, 0);
    let mut v = view_with(CSS, |d| {
        boxed = list(d, d.root(), "box", 10).0;
        drop = d.append(boxed, Element::new("button").class("drop"));
    });
    send(&mut v, Event::Key(key(Key::Tab)));
    assert_eq!(v.focused(), Some(drop));
    assert_eq!(v.scroll_offset(boxed), (0.0, 0.0));
}

#[test]
fn focusing_inside_a_fixed_panel_scrolls_only_scrollers_inside_it() {
    let (mut deep, mut panel_list) = (0, 0);
    let mut v = view_with(
        &format!(
            "{CSS} .tall {{ height: 2000px }} .side {{ position: fixed; left: 0; top: 0; width: 120px; height: 600px }} .gap {{ height: 400px }}"
        ),
        |d| {
            d.append(d.root(), Element::new("div").class("tall"));
            let side = d.append(d.root(), Element::new("div").class("side"));
            d.append(side, Element::new("div").class("gap"));
            deep = d.append(side, Element::new("button"));
            panel_list = d.append(side, Element::new("div").class("box"));
            for _ in 0..6 {
                d.append(panel_list, Element::new("div").class("item"));
            }
            d.append(panel_list, Element::new("button"));
        },
    );
    let root = v.doc.root();
    assert!(v.scrollers().iter().any(|s| s.node == root));
    v.scroll_into_view(deep);
    assert_eq!(v.scroll_offset(root), (0.0, 0.0));
    let last = *v.doc.children(panel_list).last().expect("button");
    assert!(v.scroll_into_view(last));
    assert_eq!(v.scroll_offset(root), (0.0, 0.0));
    assert_eq!(v.scroll_offset(panel_list), (0.0, 110.0));
}

#[test]
fn a_fixed_scroller_scrolls_its_own_content_into_view() {
    let (mut panel, mut last) = (0, 0);
    let mut v = view_with(
        &format!(
            "{CSS} .tall {{ height: 2000px }} .side {{ position: fixed; left: 0; top: 0; width: 120px; height: 100px; overflow-y: auto }}"
        ),
        |d| {
            d.append(d.root(), Element::new("div").class("tall"));
            panel = d.append(d.root(), Element::new("div").class("side"));
            for _ in 0..6 {
                d.append(panel, Element::new("div").class("item"));
            }
            last = d.append(panel, Element::new("button"));
        },
    );
    assert!(v.scroll_into_view(last));
    assert_eq!(v.scroll_offset(panel), (0.0, 110.0));
    assert_eq!(v.scroll_offset(v.doc.root()), (0.0, 0.0));
}

fn at(v: &mut View<FixedAdvance>, secs: f64) {
    v.tick(v.origin() + std::time::Duration::from_secs_f64(secs));
    v.update().expect("layout");
}

fn thumb_alpha(v: &View<FixedAdvance>) -> f32 {
    fills(v)
        .iter()
        .find(|(r, _)| r.width == 3.0)
        .map_or(0.0, |(_, c)| c.a / (Rgba::BLACK.a * 0.4))
}

#[test]
fn an_overlay_thumb_fades_out_like_webkitgtk_and_comes_back_on_use() {
    let mut v = view_with(CSS, |d| {
        list(d, d.root(), "box", 10);
    });
    assert!((thumb_alpha(&v) - 1.0).abs() < 1e-4);
    at(&mut v, 1.99);
    assert!((thumb_alpha(&v) - 1.0).abs() < 1e-4);
    at(&mut v, 3.5);
    assert!(
        (thumb_alpha(&v) - 0.125).abs() < 1e-3,
        "{}",
        thumb_alpha(&v)
    );
    at(&mut v, 5.0);
    assert!(fills(&v).is_empty(), "{:?}", fills(&v));
    assert_eq!(v.wake(), None);

    send(&mut v, Event::PointerMoved { x: 300.0, y: 50.0 });
    at(&mut v, 5.5);
    assert!(fills(&v).is_empty());
    assert_eq!(v.wake(), None);

    send(&mut v, Event::PointerMoved { x: 50.0, y: 50.0 });
    assert!(v.wake().is_some());
    at(&mut v, 6.0);
    assert!(
        (thumb_alpha(&v) - 0.875).abs() < 1e-3,
        "{}",
        thumb_alpha(&v)
    );
    send(&mut v, Event::PointerMoved { x: 60.0, y: 50.0 });
    at(&mut v, 6.5);
    assert!((thumb_alpha(&v) - 1.0).abs() < 1e-4);
    at(&mut v, 8.49);
    assert!((thumb_alpha(&v) - 1.0).abs() < 1e-4);
    assert!(send(&mut v, Event::Scroll { dx: 0.0, dy: 10.0 }).0);
    at(&mut v, 10.49);
    assert!((thumb_alpha(&v) - 1.0).abs() < 1e-4);
    at(&mut v, 14.0);
    assert!(fills(&v).is_empty());
    assert_eq!(v.wake(), None);
}

#[test]
fn a_fading_thumb_damages_only_the_thumb() {
    let mut v = view_with(CSS, |d| {
        list(d, d.root(), "box", 10);
        d.append(d.root(), Element::new("button"));
    });
    let mut canvas = latticeui::raster::Canvas::new(400, 300, 1.0, Rgba::WHITE);
    v.draw(&mut canvas);
    v.tick(v.origin() + std::time::Duration::from_secs_f64(3.5));
    let damage = v.draw(&mut canvas);
    assert!(!damage.is_empty());
    for d in &damage {
        assert!(
            d.x >= 190 && d.x + d.width <= 200 && d.y + d.height <= 40,
            "{damage:?}"
        );
    }
}

#[test]
fn revealing_an_element_follows_webkitgtk() {
    const PAGE: &str = "
.s { display: grid; gap: 2px; align-content: start; height: 200px; width: 200px; overflow-y: auto; padding: 3px 12px 4px 0 }
.p { scroll-padding: 4px 0 }
.m button { scroll-margin: 10px 0 }
button { height: 36px; display: block; padding: 0; border: 0 }
.h { display: flex; gap: 2px; width: 200px; height: 60px; overflow-x: auto; padding: 0; scroll-padding: 0 4px }
.h button { width: 36px; flex: none }
.e { scroll-padding: 10% 0 }
.t { display: grid; gap: 2px; align-content: start; height: 100px; width: 200px; overflow-y: auto }
.t button { height: 150px }
";
    type Steps = &'static [(f32, usize, f32)];
    let cases: [(&str, Steps); 6] = [
        (
            "s e",
            &[
                (0., 4, 5.),
                (0., 5, 108.),
                (0., 10, 298.),
                (24., 5, 43.),
                (320., 8, 286.),
                (400., 8, 222.),
            ],
        ),
        (
            "t",
            &[
                (20., 0, 20.),
                (100., 0, 50.),
                (0., 1, 177.),
                (100., 1, 152.),
                (200., 1, 200.),
                (50., 2, 329.),
            ],
        ),
        (
            "s p",
            &[
                (0., 4, 0.),
                (0., 5, 26.),
                (0., 10, 298.),
                (400., 8, 222.),
                (320., 8, 303.),
                (0., 19, 558.),
                (200., 2, 0.),
                (100., 6, 100.),
                (24., 5, 26.),
                (26., 6, 146.),
                (20., 5, 26.),
            ],
        ),
        (
            "s",
            &[
                (0., 4, 0.),
                (0., 5, 22.),
                (0., 10, 298.),
                (400., 8, 222.),
                (320., 8, 307.),
                (0., 19, 558.),
                (200., 2, 0.),
                (100., 6, 100.),
                (24., 5, 24.),
                (26., 6, 60.),
                (20., 5, 22.),
                (24.5, 5, 24.5),
                (20.25, 5, 22.),
            ],
        ),
        (
            "s m",
            &[
                (0., 4, 0.),
                (0., 5, 32.),
                (0., 10, 298.),
                (400., 8, 222.),
                (320., 8, 297.),
                (0., 19, 558.),
                (200., 2, 0.),
                (100., 6, 100.),
                (24., 5, 32.),
                (26., 6, 70.),
                (20., 5, 32.),
            ],
        ),
        (
            "h",
            &[
                (0., 4, 0.),
                (0., 5, 30.),
                (0., 6, 146.),
                (20., 5, 30.),
                (8., 5, 30.),
                (0., 12, 374.),
                (300., 4, 70.),
                (27., 5, 27.),
                (29., 5, 29.),
                (26., 5, 26.),
                (26.5, 5, 26.5),
            ],
        ),
    ];
    for (class, steps) in cases {
        let mut scroller = 0;
        let mut buttons = Vec::new();
        let mut v = view_with(PAGE, |d| {
            scroller = d.append(d.root(), Element::new("div").class(class));
            buttons = (0..20)
                .map(|_| d.append(scroller, Element::new("button")))
                .collect();
        });
        let horizontal = class == "h";
        for &(start, i, want) in steps {
            if horizontal {
                v.scroll_to(scroller, start, 0.0);
            } else {
                v.scroll_to(scroller, 0.0, start);
            }
            v.update().expect("layout");
            v.scroll_into_view(buttons[i]);
            let (x, y) = v.scroll_offset(scroller);
            let got = if horizontal { x } else { y };
            assert_eq!(got, want, "{class} from {start} to button {i}");
        }
    }
}

#[test]
fn overscroll_stops_only_the_requested_axis() {
    for (style, expected) in [
        ("contain", 0.),
        ("auto none", 0.),
        ("contain auto", 40.),
        ("none;overscroll-behavior-y:auto", 40.),
        ("auto;overscroll-behavior-y:contain", 0.),
    ] {
        let mut outer = 0;
        let mut v = view_with(
            &format!("{CSS} .inner{{overscroll-behavior:{style}}}"),
            |d| {
                outer = list(d, d.root(), "box", 0).0;
                list(d, outer, "inner", 4);
                for _ in 0..6 {
                    d.append(outer, Element::new("div").class("item"));
                }
            },
        );
        assert!(wheel(&mut v, 20., 10., 60.));
        wheel(&mut v, 20., 10., 40.);
        assert_eq!(v.scroll_offset(outer).1, expected, "{style}");
    }
}

#[test]
fn vertical_resize_drag_is_bounded_and_cancelled_when_the_pointer_leaves() {
    let mut n = 0;
    let mut v = view_with(
        "textarea{display:block;box-sizing:border-box;width:100px;height:40px;min-height:30px;max-height:70px;resize:vertical}",
        |d| {
            n = d.append(d.root(), Element::new("textarea"));
        },
    );
    let rect = |v: &View<FixedAdvance>| v.frame().unwrap().layout.get(n).unwrap().border_box;
    assert!(press(&mut v, 97., 37., true).is_empty());
    send(&mut v, Event::PointerMoved { x: 140., y: 100. });
    assert_eq!(rect(&v).height, 70.);
    assert_eq!(rect(&v).width, 100.);
    send(&mut v, Event::PointerMoved { x: 97., y: 20. });
    assert_eq!(rect(&v).height, 30.);
    send(&mut v, Event::PointerLeft);
    send(&mut v, Event::PointerMoved { x: 97., y: 100. });
    assert_eq!(rect(&v).height, 30.);
    assert!(v.doc.element(n).unwrap().inline_style.is_none());
}

#[test]
fn touch_gesture_keeps_the_start_policy_and_stops_on_slot_reuse() {
    let mut n = 0;
    let mut v = view_with(&format!("{CSS} .box{{touch-action:none}}"), |d| {
        n = list(d, d.root(), "box", 10).0;
    });
    assert!(!v.begin_touch_pan(5., 5.));
    assert!(!v.touch_pan_by(0., 10.));
    assert!(wheel(&mut v, 5., 5., 10.));
    v.doc.set_inline_style(n, Some("touch-action:pan-y"));
    v.update().unwrap();
    assert!(v.begin_touch_pan(5., 5.));
    v.doc.set_inline_style(n, None);
    v.update().unwrap();
    assert!(v.touch_pan_by(0., 10.));
    assert_eq!(v.scroll_offset(n), (0., 20.));
    v.end_touch_pan();
    assert!(!v.touch_pan_by(0., 20.));
    v.doc.set_inline_style(n, Some("touch-action:auto"));
    v.update().unwrap();
    assert!(v.begin_touch_pan(5., 5.));
    v.doc.remove(n).unwrap();
    let root = v.doc.root();
    let m = list(&mut v.doc, root, "box", 10).0;
    v.update().unwrap();
    assert!(!v.touch_pan_by(0., 10.));
    assert_eq!(v.scroll_offset(m), (0., 0.));
}

#[test]
fn explicit_scheme_recolors_the_native_edge_and_auto_scroll_is_immediate() {
    let mut n = 0;
    let mut v = view_with(
        &format!("{CSS} :root{{color-scheme:dark}} .box{{scroll-behavior:auto}}"),
        |d| {
            n = list(d, d.root(), "box", 10).0;
        },
    );
    assert_eq!(fills(&v)[0].1, Rgba::new(0., 0., 0., 0.2));
    assert!(v.scroll_to(n, 0., 30.));
    assert_eq!(v.scroll_offset(n), (0., 30.));
    v.doc.set_inline_style(n, Some("color-scheme:light"));
    v.update().unwrap();
    assert_eq!(fills(&v)[0].1, Rgba::new(1., 1., 1., 0.4));
}

const PARTS: &str = "
:root { --ink: red }
*::-webkit-scrollbar { width: 18px; height: 10px }
*::-webkit-scrollbar-thumb { background:var(--ink); border: 2px solid transparent; background-clip:padding-box; border-radius:99px }
*::-webkit-scrollbar-thumb:hover { background:lime; background-clip:padding-box }
*::-webkit-scrollbar-track { background:blue }
.hide::-webkit-scrollbar {display:none}
";

#[test]
fn webkit_thumb_uses_its_own_hover_target_and_drag_geometry() {
    let mut node = 0;
    let mut v = view_with(&format!("{CSS}{PARTS}"), |d| {
        node = list(d, d.root(), "box", 10).0
    });
    let red = Rgba::from_u8(255, 0, 0, 255);
    let green = Rgba::from_u8(0, 255, 0, 255);
    let thumb =
        |v: &View<FixedAdvance>| fills(v).into_iter().find(|(r, _)| r.width == 14.).unwrap();
    assert!(v.frame().unwrap().warnings.is_empty());
    assert_eq!(thumb(&v).0.x, 184.);
    assert_eq!(thumb(&v).0.height, 36.);
    assert_eq!(thumb(&v).1, red);
    assert!(send(&mut v, Event::PointerMoved { x: 184., y: 18. }).0);
    assert_eq!(thumb(&v).1, green);
    at(&mut v, 6.);
    assert_eq!(thumb(&v).1, green);
    assert!(send(&mut v, Event::PointerMoved { x: 184., y: 41. }).0);
    assert_eq!(thumb(&v).1, red);
    press(&mut v, 184., 18., true);
    let actions = press(&mut v, 184., 78., false);
    assert_eq!(v.scroll_offset(node).1, 200.);
    assert!(!actions.iter().any(|a| matches!(a, Action::Click(_))));
    send(&mut v, Event::PointerLeft);
    assert_eq!(thumb(&v).1, red);
    v.doc.set_classes(node, &["box".into(), "hide".into()]);
    v.update().unwrap();
    assert!(fills(&v).is_empty());
    assert!(v.scroll_by(node, 0., -50.));
}

#[test]
fn webkit_parts_are_scoped_and_respect_standard_overrides() {
    let css = format!("{CSS}{PARTS} .second::-webkit-scrollbar-thumb{{background:lime}}");
    let v = view_with(&css, |d| {
        list(d, d.root(), "box hide", 10);
        list(d, d.root(), "box second", 10);
    });
    let items = fills(&v);
    assert_eq!(items.len(), 2, "{items:?}");
    assert_eq!(items[1].0.width, 18.);
    assert_eq!(items[1].1, Rgba::from_u8(0, 255, 0, 255));
    for class in ["box thin", "box red", "box none"] {
        let build = |d: &mut Document| {
            list(d, d.root(), class, 10);
        };
        assert_eq!(
            fills(&view_with(&css, build)),
            fills(&view_with(CSS, build))
        );
    }
}

#[test]
fn webkit_axis_sizes_do_not_overlap_at_the_corner() {
    let mut v = view_with(&format!("{CSS}{PARTS} .box{{overflow:auto}}"), |d| {
        let n = d.append(d.root(), Element::new("div").class("box"));
        d.append(n, Element::new("section").style("width:500px;height:400px"));
    });
    let tracks: Vec<_> = fills(&v)
        .into_iter()
        .filter(|(_, c)| *c == Rgba::from_u8(0, 0, 255, 255))
        .map(|(r, _)| r)
        .collect();
    assert_eq!(tracks.len(), 2);
    assert_eq!((tracks[0].width, tracks[0].height), (18., 90.));
    assert_eq!((tracks[1].width, tracks[1].height), (182., 10.));
    send(&mut v, Event::PointerMoved { x: 20., y: 95. });
    assert_eq!(
        fills(&v)
            .iter()
            .filter(|(_, c)| *c == Rgba::from_u8(0, 255, 0, 255))
            .count(),
        1
    );
}

#[test]
fn webkit_marker_hides_are_native_and_unsupported_parts_still_warn() {
    let v = view_with("summary::-webkit-details-marker{display:none}", |d| {
        let n = d.append(d.root(), Element::new("summary"));
        d.append_text(n, "Details");
    });
    assert!(v.frame().unwrap().warnings.is_empty());
    assert_eq!(
        v.frame()
            .unwrap()
            .display_list
            .items
            .iter()
            .filter(|i| matches!(i, Item::Text { .. }))
            .count(),
        1
    );
    let v = view_with("summary::-webkit-details-marker{display:block}", |_| {});
    assert!(
        v.frame()
            .unwrap()
            .warnings
            .iter()
            .any(|w| w.contains("details-marker"))
    );
    for bad in [
        "::-webkit-scrollbar-thumb:hover:hover",
        "::-webkit-scrollbar-button",
        "::-webkit-scrollbar-thumb > a",
        "::-webkit-scrollbar:hover",
    ] {
        assert!(
            !Stylesheet::parse(&format!("div{bad}{{color:red}}"))
                .warnings
                .is_empty()
        );
    }
}

#[test]
fn native_thumb_stays_visible_when_hovered() {
    let mut v = view_with(CSS, |d| {
        list(d, d.root(), "box thin", 10);
    });
    send(&mut v, Event::PointerMoved { x: 195., y: 15. });
    at(&mut v, 6.);
    assert!(!fills(&v).is_empty());
    send(&mut v, Event::PointerLeft);
    at(&mut v, 12.);
    assert!(fills(&v).is_empty());
}

#[test]
fn webkit_track_pages_without_activating_a_button_under_it() {
    let mut node = 0;
    let mut v = view_with(&format!("{CSS}{PARTS}"), |d| {
        node = d.append(d.root(), Element::new("div").class("box"));
        for _ in 0..10 {
            d.append(node, Element::new("button").style("width:200px"));
        }
    });
    let mut actions = press(&mut v, 190., 80., true);
    actions.extend(press(&mut v, 190., 80., false));
    assert!(actions.is_empty(), "{actions:?}");
    assert_eq!(v.scroll_offset(node).1, 87.5);
    press(&mut v, 190., 8., true);
    press(&mut v, 190., 8., false);
    assert_eq!(v.scroll_offset(node).1, 0.);
    v.doc.set_classes(node, &["box".into(), "hide".into()]);
    v.update().unwrap();
    assert!(wheel(&mut v, 190., 80., 25.));
    assert_eq!(v.scroll_offset(node).1, 25.);
}

#[test]
fn webkit_hidden_parts_and_impossible_sizes_leave_no_drag_target() {
    for rule in [
        "::-webkit-scrollbar-thumb{display:none}",
        "::-webkit-scrollbar{width:0}",
        "::-webkit-scrollbar{width:99999999px}",
    ] {
        let mut node = 0;
        let mut v = view_with(&format!("{CSS}{PARTS} .box{rule}"), |d| {
            node = list(d, d.root(), "box", 10).0
        });
        press(&mut v, 190., 20., true);
        press(&mut v, 190., 65., false);
        assert_eq!(v.scroll_offset(node).1, 0., "{rule}");
    }
}

#[test]
fn webkit_unsupported_part_properties_warn_even_with_standard_overrides() {
    let v = view_with(
        "*{scrollbar-width:thin} *::-webkit-scrollbar-thumb{position:fixed}",
        |_| {},
    );
    assert!(
        v.frame()
            .unwrap()
            .warnings
            .iter()
            .any(|w| w.contains("scrollbar") && w.contains("position"))
    );
}

#[test]
fn webkit_hover_updates_after_scroll_and_drag_does_not_transfer() {
    let mut n = 0;
    let mut v = view_with(&format!("{CSS}{PARTS}"), |d| {
        n = list(d, d.root(), "box", 10).0
    });
    send(&mut v, Event::PointerMoved { x: 190., y: 18. });
    assert_eq!(fills(&v)[1].1, Rgba::from_u8(0, 255, 0, 255));
    v.scroll_to(n, 0., 200.);
    v.update().unwrap();
    assert_eq!(fills(&v)[1].1, Rgba::from_u8(255, 0, 0, 255));
    press(&mut v, 190., 80., true);
    v.doc.remove(n).unwrap();
    let root = v.doc.root();
    let replacement = list(&mut v.doc, root, "box", 10).0;
    v.update().unwrap();
    press(&mut v, 190., 10., false);
    assert_eq!(v.scroll_offset(replacement).1, 0.);
}

#[test]
fn resize_grip_above_content_owns_the_drag() {
    let mut node = 0;
    let mut v = view_with(
        "div{width:80px;height:80px;resize:vertical}button{width:80px;height:80px}",
        |d| {
            node = d.append(d.root(), Element::new("div"));
            d.append(node, Element::new("button"));
        },
    );
    let mut actions = press(&mut v, 76., 76., true);
    actions.extend(press(&mut v, 76., 56., false));
    assert!(actions.is_empty(), "{actions:?}");
    assert_eq!(
        v.frame()
            .unwrap()
            .layout
            .get(node)
            .unwrap()
            .border_box
            .height,
        60.
    );
    let cover = v.doc.append(
        v.doc.root(),
        Element::new("button").style("position:fixed;left:0;top:0;z-index:5"),
    );
    v.update().unwrap();
    press(&mut v, 76., 56., true);
    assert!(press(&mut v, 76., 56., false).contains(&Action::Click(cover)));
}

#[test]
fn hidden_thumb_keeps_visible_track_clicks_off_the_content() {
    let mut node = 0;
    let mut v = view_with(
        &format!("{CSS}{PARTS}.box::-webkit-scrollbar-thumb{{display:none}}"),
        |d| {
            node = d.append(d.root(), Element::new("div").class("box"));
            for _ in 0..10 {
                d.append(node, Element::new("button").style("width:200px"));
            }
        },
    );
    let mut actions = press(&mut v, 190., 80., true);
    actions.extend(press(&mut v, 190., 80., false));
    assert!(actions.is_empty(), "{actions:?}");
    assert_eq!(v.scroll_offset(node).1, 87.5);
    assert!(wheel(&mut v, 190., 80., 25.));
}

#[test]
fn unsupported_scrollbar_decoration_names_still_warn() {
    let v = view_with(
        "*{scrollbar-width:thin} *::-webkit-scrollbar-thumb{background-blend-mode:screen;border-image:none;border-top:2px solid red;background-color:blue}",
        |_| {},
    );
    let warnings = &v.frame().unwrap().warnings;
    for name in ["background-blend-mode", "border-image"] {
        assert!(
            warnings
                .iter()
                .any(|w| w.contains("scrollbar") && w.contains(name)),
            "{warnings:?}"
        );
    }
    assert_eq!(warnings.len(), 2);
}

#[test]
fn thumb_hidden_on_hover_cannot_capture_a_drag() {
    let mut node = 0;
    let mut v = view_with(
        &format!("{CSS}{PARTS}.box::-webkit-scrollbar-thumb:hover{{display:none}}"),
        |d| node = list(d, d.root(), "box", 10).0,
    );
    press(&mut v, 190., 15., true);
    press(&mut v, 190., 85., false);
    assert_eq!(v.scroll_offset(node).1, 0.);
}

#[test]
fn tiny_resize_button_keeps_its_click() {
    let mut button = 0;
    let mut v = view_with(
        "button{display:block;resize:vertical;width:5px;height:5px;padding:0}",
        |d| button = d.append(d.root(), Element::new("button")),
    );
    press(&mut v, 3., 3., true);
    assert!(press(&mut v, 3., 3., false).contains(&Action::Click(button)));
}

#[test]
fn resize_capture_cannot_transfer_to_a_replacement_document() {
    let mut v = view_with("div{width:80px;height:80px;resize:vertical}", |d| {
        d.append(d.root(), Element::new("div"));
    });
    press(&mut v, 76., 76., true);
    v.doc = Document::new();
    let n = v.doc.append(v.doc.root(), Element::new("div"));
    v.update().unwrap();
    send(&mut v, Event::PointerMoved { x: 76., y: 100. });
    assert_eq!(
        v.frame().unwrap().layout.get(n).unwrap().border_box.height,
        80.
    );
}

#[test]
fn resize_capture_keeps_initial_transform() {
    let mut n = 0;
    let mut v = view_with(
        "div{width:100px;height:100px;resize:vertical;transform:scaleY(2)}",
        |d| n = d.append(d.root(), Element::new("div")),
    );
    press(&mut v, 96., 140., true);
    for _ in 0..3 {
        send(&mut v, Event::PointerMoved { x: 96., y: 160. });
        assert_eq!(
            v.frame().unwrap().layout.get(n).unwrap().border_box.height,
            110.
        );
    }
}

#[test]
fn short_track_pages_in_both_directions_without_a_thumb() {
    let mut node = 0;
    let mut v = view_with(&format!("{CSS} .box{{height:10px}}"), |d| {
        node = list(d, d.root(), "box red", 10).0
    });
    assert_eq!(fills(&v).len(), 1);
    press(&mut v, 195., 8., true);
    press(&mut v, 195., 8., false);
    assert_eq!(v.scroll_offset(node).1, 8.75);
    press(&mut v, 195., 2., true);
    press(&mut v, 195., 2., false);
    assert_eq!(v.scroll_offset(node).1, 0.);
}

#[test]
fn hidden_track_allows_the_underlying_button_to_receive_clicks() {
    for hide in ["display:none", "visibility:hidden"] {
        let mut node = 0;
        let mut v = view_with(
            &format!("{CSS} .box::-webkit-scrollbar-track{{{hide}}}"),
            |d| {
                node = d.append(d.root(), Element::new("div").class("box"));
                for _ in 0..10 {
                    d.append(node, Element::new("button").style("width:200px"));
                }
            },
        );
        let hit = v.hit_test(198., 80.).unwrap();
        press(&mut v, 198., 80., true);
        assert!(press(&mut v, 198., 80., false).contains(&Action::Click(hit)));
        assert_eq!(v.scroll_offset(node).1, 0.);
        press(&mut v, 198., 10., true);
        press(&mut v, 198., 80., false);
        assert!(v.scroll_offset(node).1 > 0.);
        v.stylist.add_stylesheet(Stylesheet::parse(&format!(
            ".box::-webkit-scrollbar-thumb{{{hide}}}"
        )));
        v.scroll_to(node, 0., 0.);
        v.update().unwrap();
        let hit = v.hit_test(198., 10.).unwrap();
        press(&mut v, 198., 10., true);
        assert!(press(&mut v, 198., 10., false).contains(&Action::Click(hit)));
    }
}

#[test]
fn hovered_track_uses_displayed_alpha_before_the_next_frame() {
    let mut node = 0;
    let mut v = view_with(&format!("{CSS} .box{{overflow:auto}}"), |d| {
        node = d.append(d.root(), Element::new("div").class("box red"));
        d.append(
            node,
            Element::new("section").style("width:500px;height:400px"),
        );
    });
    send(&mut v, Event::PointerMoved { x: 20., y: 95. });
    at(&mut v, 6.);
    assert_eq!(
        v.scrollers()
            .iter()
            .find(|s| s.node == node)
            .unwrap()
            .bar_alpha,
        0.
    );
    assert!(!fills(&v).is_empty());
    let mut actions = vec![];
    v.handle(&Event::PointerMoved { x: 195., y: 80. }, &mut actions);
    v.handle(
        &Event::PointerButton {
            button: Button::Left,
            pressed: true,
        },
        &mut actions,
    );
    assert_eq!(v.scroll_offset(node).1, 87.5);
}

struct Frames {
    at: std::time::Duration,
}

impl Frames {
    const EACH: std::time::Duration = std::time::Duration::from_micros(6944);

    fn next(&mut self, v: &mut View<FixedAdvance>) {
        self.at += Self::EACH;
        v.tick(v.origin() + self.at);
        v.prepare(latticeui::raster::SurfaceInfo::new(
            400,
            300,
            1.0,
            Rgba::WHITE,
        ));
    }
}

fn notch(v: &mut View<FixedAdvance>, dy: f32) -> bool {
    v.handle(&Event::Wheel { dx: 0.0, dy }, &mut Vec::new())
        .redraw
}

fn gliding_view(css: &str) -> (View<FixedAdvance>, NodeId, Vec<NodeId>, Frames) {
    let mut boxed = 0;
    let mut items = Vec::new();
    let mut v = view_with(css, |d| {
        (boxed, items) = list(d, d.root(), "box", 40);
    });
    let mut frames = Frames {
        at: std::time::Duration::ZERO,
    };
    send(&mut v, Event::PointerMoved { x: 50.0, y: 10.0 });
    frames.next(&mut v);
    (v, boxed, items, frames)
}

#[test]
fn a_wheel_notch_glides_in_whole_pixels_and_arrives_exactly() {
    let (mut v, boxed, _, mut frames) = gliding_view(CSS);
    assert!(notch(&mut v, 48.0));
    assert_eq!(v.scroll_offset(boxed).1, 0.0);
    let mut seen = vec![0.0];
    for _ in 0..60 {
        frames.next(&mut v);
        let now = v.scroll_offset(boxed).1;
        assert_eq!(now.fract(), 0.0);
        assert!(now >= *seen.last().unwrap(), "{seen:?} then {now}");
        if now == 48.0 {
            assert!(v.wake_time().is_none_or(|at| at > v.clock() + 0.02));
            break;
        }
        assert!(v.wake_time().is_some_and(|at| at <= v.clock() + 0.02));
        seen.push(now);
    }
    assert_eq!(v.scroll_offset(boxed).1, 48.0);
    assert!(seen[1] > 0.0, "the first frame has to move: {seen:?}");
    assert!((8..40).contains(&seen.len()), "{seen:?}");
    let largest = seen.windows(2).map(|w| w[1] - w[0]).fold(0.0, f32::max);
    assert!(largest <= 10.0, "{seen:?}");
}

#[test]
fn notches_add_up_and_turning_back_turns_at_once() {
    let (mut v, boxed, _, mut frames) = gliding_view(CSS);
    for _ in 0..4 {
        notch(&mut v, 48.0);
        frames.next(&mut v);
    }
    let reached = v.scroll_offset(boxed).1;
    assert!(reached > 0.0 && reached < 192.0);
    notch(&mut v, -48.0);
    for _ in 0..60 {
        frames.next(&mut v);
        assert!(v.scroll_offset(boxed).1 <= reached);
    }
    assert_eq!(v.scroll_offset(boxed).1, (reached - 48.0).max(0.0));
    for _ in 0..4 {
        notch(&mut v, 48.0);
        frames.next(&mut v);
    }
    for _ in 0..60 {
        frames.next(&mut v);
    }
    assert_eq!(
        v.scroll_offset(boxed).1,
        (reached - 48.0).max(0.0) + 4.0 * 48.0
    );
}

#[test]
fn reduced_motion_takes_the_whole_notch_at_once() {
    let (mut v, boxed, _, _) = gliding_view(CSS);
    v.handle(
        &Event::Settings(latticeui::platform::Settings {
            reduced_motion: true,
            blink: Default::default(),
        }),
        &mut Vec::new(),
    );
    assert!(notch(&mut v, 48.0));
    assert_eq!(v.scroll_offset(boxed).1, 48.0);
}

#[test]
fn a_glide_yields_to_any_other_scroll_and_to_a_removed_list() {
    let (mut v, boxed, _, mut frames) = gliding_view(CSS);
    notch(&mut v, 480.0);
    frames.next(&mut v);
    assert!(v.scroll_to(boxed, 0.0, 7.0));
    for _ in 0..20 {
        frames.next(&mut v);
    }
    assert_eq!(v.scroll_offset(boxed).1, 7.0);
    notch(&mut v, 480.0);
    frames.next(&mut v);
    v.doc.remove(boxed).unwrap();
    for _ in 0..3 {
        frames.next(&mut v);
    }
    assert!(v.wake_time().is_none_or(|at| at > v.clock() + 0.02));
}

#[test]
fn a_glide_stops_at_the_end_and_the_next_notch_moves_the_page() {
    let css = format!("{CSS} .outer {{ height: 200px; overflow: auto }}");
    let (mut outer, mut inner) = (0, 0);
    let mut v = view_with(&css, |d| {
        outer = d.append(d.root(), Element::new("div").class("outer"));
        inner = list(d, outer, "box", 5).0;
        for _ in 0..7 {
            d.append(outer, Element::new("div").class("item"));
        }
    });
    let mut frames = Frames {
        at: std::time::Duration::ZERO,
    };
    send(&mut v, Event::PointerMoved { x: 50.0, y: 10.0 });
    assert!(notch(&mut v, 480.0));
    for _ in 0..60 {
        frames.next(&mut v);
    }
    assert_eq!(v.scroll_offset(inner).1, 50.0);
    assert_eq!(v.scroll_offset(outer).1, 0.0);
    assert!(notch(&mut v, 48.0));
    for _ in 0..60 {
        frames.next(&mut v);
    }
    assert_eq!(v.scroll_offset(outer).1, 48.0);
    assert!(notch(&mut v, 480.0));
    for _ in 0..90 {
        frames.next(&mut v);
    }
    assert_eq!(v.scroll_offset(outer).1, 110.0);
    assert!(!notch(&mut v, 48.0));
}

#[test]
fn hover_follows_a_glide_and_is_right_when_it_ends() {
    let (mut v, _, items, mut frames) = gliding_view(CSS);
    assert!(v.doc.state(items[0]).contains(State::HOVER));
    notch(&mut v, 300.0);
    let mut hovered = 0;
    for _ in 0..80 {
        frames.next(&mut v);
        let now = items
            .iter()
            .position(|&n| v.doc.state(n).contains(State::HOVER))
            .unwrap();
        assert!(now >= hovered);
        hovered = now;
    }
    assert_eq!(hovered, 10);
}

#[test]
fn bad_or_blocked_notches_do_nothing() {
    let (mut v, boxed, _, mut frames) = gliding_view(CSS);
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert!(!notch(&mut v, bad));
    }
    assert!(!notch(&mut v, -48.0));
    frames.next(&mut v);
    assert_eq!(v.scroll_offset(boxed), (0.0, 0.0));
}

fn settle(v: &mut View<FixedAdvance>, frames: &mut Frames) {
    for _ in 0..80 {
        frames.next(v);
    }
}

#[test]
fn a_press_stops_the_glide_so_the_click_lands_on_what_was_pressed() {
    for event in [
        Event::PointerButton {
            button: Button::Left,
            pressed: true,
        },
        Event::PointerButton {
            button: Button::Right,
            pressed: true,
        },
        Event::TouchDown {
            id: 1,
            x: 50.0,
            y: 10.0,
        },
    ] {
        let (mut v, boxed, _, mut frames) = gliding_view(CSS);
        notch(&mut v, 480.0);
        for _ in 0..4 {
            frames.next(&mut v);
        }
        let reached = v.scroll_offset(boxed).1;
        assert!(reached > 0.0 && reached < 480.0);
        v.handle(&event, &mut Vec::new());
        settle(&mut v, &mut frames);
        assert_eq!(v.scroll_offset(boxed).1, reached, "{event:?}");
    }
    let (mut v, _, items, mut frames) = gliding_view(CSS);
    notch(&mut v, 480.0);
    for _ in 0..4 {
        frames.next(&mut v);
    }
    let under = v.hit_test(50.0, 10.0).unwrap();
    assert!(items.contains(&under));
    press(&mut v, 50.0, 10.0, true);
    for _ in 0..12 {
        frames.next(&mut v);
    }
    let actions = press(&mut v, 50.0, 10.0, false);
    assert!(actions.contains(&Action::Click(under)), "{actions:?}");
}

#[test]
fn a_release_leaves_a_glide_alone() {
    let (mut v, boxed, _, mut frames) = gliding_view(CSS);
    press(&mut v, 50.0, 10.0, true);
    notch(&mut v, 48.0);
    press(&mut v, 50.0, 10.0, false);
    settle(&mut v, &mut frames);
    assert_eq!(v.scroll_offset(boxed).1, 48.0);
}

mod gliding_app {
    use super::*;
    use latticeui::platform::App;
    use latticeui::ui::{Context, El, Program, Runtime, el};
    use std::time::Duration;

    #[derive(Clone, Copy, PartialEq)]
    enum Msg {
        Ask,
        Lock,
    }

    #[derive(Default)]
    struct Pages {
        asking: bool,
        locked: bool,
    }

    impl Program for Pages {
        type Msg = Msg;

        fn view(&self) -> El<Msg> {
            let rows = |n: usize| (0..n).map(|_| el("div").class("item"));
            let root = el("main")
                .on_key(|e| match e.key {
                    Key::Char('a') => Some(Msg::Ask),
                    Key::Char('l') => Some(Msg::Lock),
                    _ => None,
                })
                .child(el("div").id("list").class("box").children(rows(40)));
            if self.asking && !self.locked {
                root.child(
                    el("section")
                        .key("ask")
                        .modal("title", "yes", "yes", Msg::Ask)
                        .child(el("h2").id("title").text("Fictional question"))
                        .child(el("button").id("yes").text("Yes")),
                )
            } else {
                root
            }
        }

        fn update(&mut self, msg: Msg, cx: &mut Context<Msg>) {
            match msg {
                Msg::Ask => self.asking = true,
                Msg::Lock => {
                    self.locked = true;
                    cx.reset_session();
                }
            }
        }
    }

    struct Window {
        runtime: Runtime<Pages, FixedAdvance>,
        at: Duration,
    }

    impl Window {
        fn next(&mut self) {
            self.at += Frames::EACH;
            let now = self.runtime.view().origin() + self.at;
            self.runtime.tick(now);
            self.runtime
                .view_mut()
                .prepare(latticeui::raster::SurfaceInfo::new(
                    400,
                    300,
                    1.0,
                    Rgba::WHITE,
                ));
        }

        fn scrolled(&self) -> f32 {
            let doc = &self.runtime.view().doc;
            let list = doc
                .descendants(doc.root())
                .into_iter()
                .find(|&n| {
                    doc.element(n)
                        .is_some_and(|e| e.id.as_deref() == Some("list"))
                })
                .unwrap();
            self.runtime.view().scroll_offset(list).1
        }
    }

    fn after(letter: char) -> (f32, f32) {
        let mut stylist = Stylist::new(MediaEnv {
            width: 400.0,
            height: 300.0,
            ..MediaEnv::default()
        });
        stylist.add_stylesheet(Stylesheet::parse(CSS));
        let mut window = Window {
            runtime: Runtime::new(Pages::default(), stylist, FixedAdvance),
            at: Duration::ZERO,
        };
        window.next();
        window
            .runtime
            .event(&Event::PointerMoved { x: 50.0, y: 10.0 });
        window.runtime.event(&Event::Wheel { dx: 0.0, dy: 480.0 });
        for _ in 0..4 {
            window.next();
        }
        let reached = window.scrolled();
        assert!(reached > 0.0 && reached < 480.0, "{reached}");
        window.runtime.event(&Event::Key(key(Key::Char(letter))));
        for _ in 0..80 {
            window.next();
        }
        (reached, window.scrolled())
    }

    #[test]
    fn a_glide_stops_under_a_question_and_at_a_lock() {
        let (_, plain) = after('x');
        assert_eq!(plain, 480.0);
        let (reached, asked) = after('a');
        assert_eq!(asked, reached);
        let (_, locked) = after('l');
        assert_eq!(locked, 0.0);
    }
}
