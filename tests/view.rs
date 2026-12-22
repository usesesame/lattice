use latticeui::css::sheet::{MediaEnv, Stylesheet};
use latticeui::dom::{Document, Element, NodeId, State};
use latticeui::layout::FixedAdvance;
use latticeui::platform::{Button, Cursor, Event, Key, KeyEvent, Modifiers};
use latticeui::style::cascade::Stylist;
use latticeui::view::{Action, View};

const CSS: &str = "
body, html { margin: 0 }
.bar { display: flex; gap: 10px; padding: 10px }
button { width: 80px; height: 30px; cursor: pointer }
.gone { display: none }
.clip { position: relative; width: 100px; height: 40px; overflow: hidden }
.inner { width: 300px; height: 40px }
.over { position: absolute; left: 0; top: 0; width: 400px; height: 200px; z-index: 5 }
.ghost { pointer-events: none }
.hidden { visibility: hidden }
input { width: 120px; height: 24px }
";

struct Ids {
    bar: NodeId,
    a: NodeId,
    b: NodeId,
    gone: NodeId,
    disabled: NodeId,
    field: NodeId,
    clip: NodeId,
    inner: NodeId,
}

fn view() -> (View<FixedAdvance>, Ids) {
    let mut doc = Document::new();
    let bar = doc.append(doc.root(), Element::new("div").class("bar"));
    let a = doc.append(bar, Element::new("button"));
    doc.append_text(a, "One");
    let b = doc.append(bar, Element::new("button"));
    doc.append_text(b, "Two");
    let gone = doc.append(bar, Element::new("button").class("gone"));
    let disabled = doc.append(bar, Element::new("button").attr("disabled", ""));
    let field = doc.append(bar, Element::new("input"));
    let clip = doc.append(doc.root(), Element::new("div").class("clip"));
    let inner = doc.append(clip, Element::new("div").class("inner"));
    let mut stylist = Stylist::new(MediaEnv {
        width: 800.0,
        height: 600.0,
        ..MediaEnv::default()
    });
    stylist.add_stylesheet(Stylesheet::parse(CSS));
    let mut v = View::new(doc, stylist, FixedAdvance);
    v.update().expect("layout");
    (
        v,
        Ids {
            bar,
            a,
            b,
            gone,
            disabled,
            field,
            clip,
            inner,
        },
    )
}

fn centre(v: &View<FixedAdvance>, node: NodeId) -> (f32, f32) {
    let r = v
        .frame()
        .and_then(|f| f.layout.get(node))
        .expect("box")
        .border_box;
    (r.x + r.width / 2.0, r.y + r.height / 2.0)
}

fn send(v: &mut View<FixedAdvance>, event: Event) -> Vec<Action> {
    let mut actions = Vec::new();
    v.handle(&event, &mut actions);
    v.update().expect("layout");
    actions
}

fn move_to(v: &mut View<FixedAdvance>, (x, y): (f32, f32)) -> Vec<Action> {
    send(v, Event::PointerMoved { x, y })
}

fn move_over(v: &mut View<FixedAdvance>, node: NodeId) -> Vec<Action> {
    let at = centre(v, node);
    move_to(v, at)
}

fn button(v: &mut View<FixedAdvance>, pressed: bool) -> Vec<Action> {
    send(
        v,
        Event::PointerButton {
            button: Button::Left,
            pressed,
        },
    )
}

fn key(v: &mut View<FixedAdvance>, key: Key, shift: bool) -> Vec<Action> {
    send(
        v,
        Event::Key(KeyEvent {
            key,
            pressed: true,
            repeat: false,
            text: None,
            modifiers: Modifiers {
                shift,
                ..Modifiers::default()
            },
        }),
    )
}

#[test]
fn hover_covers_the_target_and_its_ancestors_and_moves_with_the_pointer() {
    let (mut v, ids) = view();
    let mut actions = Vec::new();
    let at = centre(&v, ids.a);
    let reply = v.handle(&Event::PointerMoved { x: at.0, y: at.1 }, &mut actions);
    assert!(reply.redraw);
    assert_eq!(reply.cursor, Some(Cursor::Pointer));
    for n in [ids.a, ids.bar, v.doc.root()] {
        assert!(v.doc.state(n).contains(State::HOVER), "{n}");
    }
    let revision = v.doc.revision();
    move_over(&mut v, ids.b);
    assert_eq!(v.doc.revision() - revision, 2);
    assert!(!v.doc.state(ids.a).contains(State::HOVER));
    assert!(v.doc.state(ids.b).contains(State::HOVER));
    send(&mut v, Event::PointerLeft);
    assert!(!v.doc.state(ids.b).contains(State::HOVER));
    assert!(!v.doc.state(ids.bar).contains(State::HOVER));
}

#[test]
fn a_button_clicks_only_when_press_and_release_both_land_on_it() {
    let (mut v, ids) = view();
    move_over(&mut v, ids.a);
    button(&mut v, true);
    assert!(v.doc.state(ids.a).contains(State::ACTIVE));
    assert_eq!(v.focused(), Some(ids.a));
    assert_eq!(button(&mut v, false), vec![Action::Click(ids.a)]);
    assert!(!v.doc.state(ids.a).contains(State::ACTIVE));

    button(&mut v, true);
    move_over(&mut v, ids.b);
    let released = button(&mut v, false);
    assert!(
        !released.contains(&Action::Click(ids.a)) && !released.contains(&Action::Click(ids.b)),
        "{released:?}"
    );
    assert!(!v.doc.state(ids.a).contains(State::ACTIVE));
}

#[test]
fn pressing_empty_space_clears_focus() {
    let (mut v, ids) = view();
    move_over(&mut v, ids.a);
    button(&mut v, true);
    button(&mut v, false);
    assert!(v.doc.state(ids.a).contains(State::FOCUS));
    move_to(&mut v, (700.0, 500.0));
    button(&mut v, true);
    assert_eq!(v.focused(), None);
    assert!(!v.doc.state(ids.a).contains(State::FOCUS));
}

#[test]
fn tab_follows_document_order_and_skips_hidden_and_disabled_controls() {
    let (mut v, ids) = view();
    assert!(v.frame().and_then(|f| f.layout.get(ids.gone)).is_none());
    let mut seen = Vec::new();
    for _ in 0..4 {
        key(&mut v, Key::Tab, false);
        seen.push(v.focused().expect("focus"));
    }
    assert_eq!(seen, [ids.a, ids.b, ids.field, ids.a]);
    assert!(v.doc.state(ids.a).contains(State::FOCUS_VISIBLE));
    assert!(!seen.contains(&ids.disabled));
    key(&mut v, Key::Tab, true);
    assert_eq!(v.focused(), Some(ids.field));
}

#[test]
fn enter_clicks_a_focused_button_but_types_into_a_field() {
    let (mut v, ids) = view();
    key(&mut v, Key::Tab, false);
    assert_eq!(key(&mut v, Key::Enter, false), vec![Action::Click(ids.a)]);
    key(&mut v, Key::Tab, false);
    key(&mut v, Key::Tab, false);
    assert_eq!(v.focused(), Some(ids.field));
    let typed = key(&mut v, Key::Enter, false);
    assert!(
        matches!(typed.as_slice(), [Action::Key { target: Some(t), .. }] if *t == ids.field),
        "{typed:?}"
    );
}

#[test]
fn overflow_clips_hit_testing_like_it_clips_paint() {
    let (v, ids) = view();
    let clip = v
        .frame()
        .and_then(|f| f.layout.get(ids.clip))
        .expect("box")
        .border_box;
    let y = clip.y + 20.0;
    assert_eq!(v.hit_test(clip.x + 50.0, y), Some(ids.inner));
    assert_eq!(v.hit_test(clip.x + 200.0, y), Some(v.doc.root()));
}

#[test]
fn positioned_layers_win_and_pointer_events_none_falls_through() {
    let (mut v, ids) = view();
    let at = centre(&v, ids.a);
    let over = v.doc.append(ids.clip, Element::new("div").class("over"));
    v.update().expect("layout");
    let over_box = v
        .frame()
        .and_then(|f| f.layout.get(over))
        .expect("box")
        .border_box;
    let inside = (over_box.x + 10.0, over_box.y + 10.0);
    assert_eq!(v.hit_test(inside.0, inside.1), Some(over));
    v.doc
        .element_mut(over)
        .expect("el")
        .classes
        .push("ghost".into());
    v.update().expect("layout");
    assert_ne!(v.hit_test(inside.0, inside.1), Some(over));
    v.doc.element_mut(over).expect("el").classes = vec!["over".into(), "hidden".into()];
    v.update().expect("layout");
    assert_ne!(v.hit_test(inside.0, inside.1), Some(over));
    assert_eq!(v.hit_test(at.0, at.1), Some(ids.a));
}

#[test]
fn resize_relays_out_at_the_new_viewport() {
    let (mut v, ids) = view();
    send(
        &mut v,
        Event::Resized {
            width: 300.0,
            height: 200.0,
            scale: 2.0,
        },
    );
    let frame = v.frame().expect("frame");
    let bar = frame.layout.get(ids.bar).expect("box").border_box;
    assert_eq!(bar.width, 300.0);
    assert_eq!(v.stylist.env.width, 300.0);
}

#[test]
fn hostile_pointer_input_never_panics() {
    let (mut v, _) = view();
    for (x, y) in [
        (f32::NAN, 1.0),
        (f32::INFINITY, f32::NEG_INFINITY),
        (-1e30, 1e30),
        (0.0, 0.0),
        (f32::MAX, f32::MIN),
    ] {
        move_to(&mut v, (x, y));
        button(&mut v, true);
        button(&mut v, false);
        send(&mut v, Event::Scroll { dx: x, dy: y });
    }
    send(
        &mut v,
        Event::Resized {
            width: 0.0,
            height: 0.0,
            scale: 1.0,
        },
    );
    send(
        &mut v,
        Event::Resized {
            width: f32::NAN,
            height: 1e30,
            scale: f32::INFINITY,
        },
    );
}

#[test]
fn disabled_controls_take_no_press_focus_or_click() {
    let (mut v, ids) = view();
    move_over(&mut v, ids.disabled);
    let pressed = button(&mut v, true);
    assert!(!v.doc.state(ids.disabled).contains(State::ACTIVE));
    assert_eq!(v.focused(), None, "{pressed:?}");
    let released = button(&mut v, false);
    assert!(
        !released.iter().any(|a| matches!(a, Action::Click(_))),
        "{released:?}"
    );
}

#[test]
fn a_press_and_release_on_different_elements_clicks_their_common_ancestor() {
    let (mut v, ids) = view();
    move_over(&mut v, ids.a);
    button(&mut v, true);
    move_over(&mut v, ids.b);
    assert_eq!(button(&mut v, false), vec![Action::Click(ids.bar)]);
    let label = v.doc.append(ids.a, Element::new("span").class("label"));
    v.doc.append_text(label, "x");
    v.update().expect("layout");
    move_over(&mut v, label);
    button(&mut v, true);
    let r = v
        .frame()
        .and_then(|f| f.layout.get(ids.a))
        .expect("box")
        .border_box;
    move_to(&mut v, (r.x + 2.0, r.y + 2.0));
    assert_eq!(button(&mut v, false), vec![Action::Click(ids.a)]);
}

#[test]
fn space_clicks_a_checkbox_and_positive_tabindex_comes_first() {
    let mut doc = Document::new();
    let root = doc.root();
    let check = doc.append(root, Element::new("input").attr("type", "checkbox"));
    let text = doc.append(root, Element::new("input").attr("type", "Password"));
    let late = doc.append(root, Element::new("div").attr("tabindex", "2"));
    let early = doc.append(root, Element::new("div").attr("tabindex", "1"));
    let mut stylist = Stylist::new(MediaEnv::default());
    stylist.add_stylesheet(Stylesheet::parse(
        "input, div { display: block; width: 50px; height: 20px }",
    ));
    let mut v = View::new(doc, stylist, FixedAdvance);
    v.update().expect("layout");
    let mut order = Vec::new();
    for _ in 0..4 {
        key(&mut v, Key::Tab, false);
        order.push(v.focused().expect("focus"));
    }
    assert_eq!(order, [early, late, check, text]);
    key(&mut v, Key::Tab, false);
    key(&mut v, Key::Tab, false);
    key(&mut v, Key::Tab, false);
    assert_eq!(v.focused(), Some(check));
    assert_eq!(key(&mut v, Key::Space, false), vec![Action::Click(check)]);
    key(&mut v, Key::Tab, false);
    assert!(matches!(
        key(&mut v, Key::Space, false).as_slice(),
        [Action::Key { target: Some(t), .. }] if *t == text
    ));
    assert!(!v.focusable(usize::MAX));
    v.focus(Some(usize::MAX), true);
    assert_eq!(v.focused(), None);
}

fn plain_view(build: impl FnOnce(&mut Document)) -> View<FixedAdvance> {
    let mut doc = Document::new();
    build(&mut doc);
    let mut stylist = Stylist::new(MediaEnv::default());
    stylist.add_stylesheet(Stylesheet::parse(
        "button, input, div, a, fieldset, legend { display: block; width: 60px; height: 20px; margin: 0; padding: 0; border: 0 }",
    ));
    let mut v = View::new(doc, stylist, FixedAdvance);
    v.update().expect("layout");
    v
}

fn click(v: &mut View<FixedAdvance>, node: NodeId) -> Vec<Action> {
    move_over(v, node);
    let mut all = button(v, true);
    all.extend(button(v, false));
    all
}

#[test]
fn a_control_disabled_while_focused_loses_focus_and_does_not_click() {
    let mut b = 0;
    let mut v = plain_view(|d| b = d.append(d.root(), Element::new("button")));
    key(&mut v, Key::Tab, false);
    assert_eq!(v.focused(), Some(b));
    v.doc
        .element_mut(b)
        .expect("el")
        .attrs
        .push(("disabled".into(), String::new()));
    v.update().expect("layout");
    assert_eq!(
        key(&mut v, Key::Enter, false)
            .iter()
            .filter(|a| matches!(a, Action::Click(_)))
            .count(),
        0
    );
    assert_eq!(v.focused(), None);
}

#[test]
fn negative_tabindex_is_clickable_focus_but_skipped_by_tab() {
    let (mut minus, mut zero) = (0, 0);
    let mut v = plain_view(|d| {
        minus = d.append(d.root(), Element::new("div").attr("tabindex", "-1"));
        zero = d.append(d.root(), Element::new("div").attr("tabindex", "0"));
    });
    click(&mut v, minus);
    assert_eq!(v.focused(), Some(minus));
    key(&mut v, Key::Tab, false);
    assert_eq!(v.focused(), Some(zero));
    key(&mut v, Key::Tab, false);
    assert_eq!(v.focused(), Some(zero));
}

#[test]
fn text_entry_follows_html_input_types_and_contenteditable_values() {
    let (mut off, mut odd) = (0, 0);
    let mut v = plain_view(|d| {
        off = d.append(
            d.root(),
            Element::new("div")
                .attr("tabindex", "0")
                .attr("role", "button")
                .attr("contenteditable", "false"),
        );
        odd = d.append(d.root(), Element::new("input").attr("type", "foo"));
    });
    key(&mut v, Key::Tab, false);
    assert_eq!(key(&mut v, Key::Enter, false), vec![Action::Click(off)]);
    key(&mut v, Key::Tab, false);
    assert_eq!(v.focused(), Some(odd));
    assert!(matches!(
        key(&mut v, Key::Space, false).as_slice(),
        [Action::Key { .. }]
    ));
}

#[test]
fn a_disabled_fieldset_disables_its_controls_but_not_its_first_legend_or_links() {
    let (mut legend_button, mut link, mut inner) = (0, 0, 0);
    let mut v = plain_view(|d| {
        let set = d.append(d.root(), Element::new("fieldset").attr("disabled", ""));
        let legend = d.append(set, Element::new("legend"));
        legend_button = d.append(legend, Element::new("button"));
        link = d.append(set, Element::new("a").attr("href", "#"));
        inner = d.append(set, Element::new("button"));
    });
    assert_eq!(
        click(&mut v, legend_button),
        vec![
            Action::FocusChanged(Some(legend_button)),
            Action::Click(legend_button)
        ]
    );
    assert_eq!(
        click(&mut v, link),
        vec![Action::FocusChanged(Some(link)), Action::Click(link)]
    );
    let pressed = click(&mut v, inner);
    assert!(!pressed.contains(&Action::Click(inner)), "{pressed:?}");
}

#[test]
fn tabindex_values_follow_html_parsing_and_editable_or_hidden_elements_are_handled() {
    let (mut bad, mut prefix, mut editable, mut hidden_input, mut invisible) = (0, 0, 0, 0, 0);
    let mut v = plain_view(|d| {
        let root = d.root();
        bad = d.append(root, Element::new("button").attr("tabindex", "x"));
        prefix = d.append(root, Element::new("div").attr("tabindex", " 1abc"));
        editable = d.append(root, Element::new("div").attr("contenteditable", ""));
        hidden_input = d.append(root, Element::new("input").attr("type", "hidden"));
        invisible = d.append(root, Element::new("button").style("visibility: hidden"));
    });
    assert!(v.focusable(bad));
    assert!(!v.focusable(hidden_input));
    assert!(!v.focusable(invisible));
    let mut order = Vec::new();
    for _ in 0..3 {
        key(&mut v, Key::Tab, false);
        order.push(v.focused().expect("focus"));
    }
    assert_eq!(order, [prefix, bad, editable]);
    assert!(matches!(
        key(&mut v, Key::Enter, false).as_slice(),
        [Action::Key { .. }]
    ));
}

#[test]
fn losing_focus_in_update_is_reported_and_tab_from_minus_one_moves_on_in_tree_order() {
    let (mut first, mut middle, mut last) = (0, 0, 0);
    let mut v = plain_view(|d| {
        let root = d.root();
        first = d.append(root, Element::new("button"));
        middle = d.append(root, Element::new("div").attr("tabindex", "-1"));
        last = d.append(root, Element::new("button"));
    });
    click(&mut v, middle);
    assert_eq!(v.focused(), Some(middle));
    key(&mut v, Key::Tab, false);
    assert_eq!(v.focused(), Some(last));
    v.doc
        .element_mut(last)
        .expect("el")
        .attrs
        .push(("disabled".into(), String::new()));
    v.update().expect("layout");
    assert_eq!(v.focused(), None);
    let next = send(&mut v, Event::PointerLeft);
    assert!(next.contains(&Action::FocusChanged(None)), "{next:?}");
    let _ = first;
}

#[test]
fn html_integers_parse_a_leading_number_and_saturate() {
    use latticeui::view::html_integer;
    assert_eq!(html_integer(" 1abc"), Some(1));
    assert_eq!(html_integer("-1"), Some(-1));
    assert_eq!(html_integer("+7"), Some(7));
    assert_eq!(html_integer("x"), None);
    assert_eq!(html_integer("-"), None);
    assert_eq!(html_integer(""), None);
    assert_eq!(html_integer("99999999999999999999"), Some(i32::MAX));
    assert_eq!(html_integer("-99999999999999999999"), Some(i32::MIN));
}

#[test]
fn removing_the_focused_button_reports_focus_loss_once_and_keys_go_nowhere() {
    let (mut v, ids) = view();
    click(&mut v, ids.a);
    assert_eq!(v.focused(), Some(ids.a));
    v.doc.remove(ids.a).expect("remove");
    let replacement = v.doc.append(ids.bar, Element::new("button"));
    let actions = key(&mut v, Key::Char('x'), false);
    assert_eq!(
        actions
            .iter()
            .filter(|a| **a == Action::FocusChanged(None))
            .count(),
        1,
        "{actions:?}"
    );
    assert!(actions.contains(&Action::Key {
        target: None,
        event: KeyEvent {
            key: Key::Char('x'),
            pressed: true,
            repeat: false,
            text: None,
            modifiers: Modifiers::default(),
        },
    }));
    assert_eq!(v.focused(), None);
    assert!(!v.doc.state(replacement).contains(State::FOCUS));
    let later = key(&mut v, Key::Char('y'), false);
    assert!(!later.contains(&Action::FocusChanged(None)), "{later:?}");
}

#[test]
fn removing_the_focused_button_between_draws_reports_focus_loss_from_update() {
    let (mut v, ids) = view();
    click(&mut v, ids.b);
    v.doc.remove(ids.b).expect("remove");
    v.update().expect("layout");
    let actions = send(&mut v, Event::PointerLeft);
    assert_eq!(
        actions
            .iter()
            .filter(|a| **a == Action::FocusChanged(None))
            .count(),
        1,
        "{actions:?}"
    );
}

#[test]
fn a_press_on_a_removed_button_never_clicks_its_replacement() {
    let (mut v, ids) = view();
    move_over(&mut v, ids.a);
    button(&mut v, true);
    v.doc.remove(ids.a).expect("remove");
    let replacement = v
        .doc
        .insert_before(ids.bar, Element::new("button"), Some(ids.b))
        .expect("insert");
    assert_eq!(replacement, ids.a, "the test needs the slot to be reused");
    v.update().expect("layout");
    move_over(&mut v, replacement);
    let actions = button(&mut v, false);
    assert!(
        !actions.iter().any(|a| matches!(a, Action::Click(_))),
        "{actions:?}"
    );
    assert!(!v.doc.state(replacement).contains(State::ACTIVE));
}

#[test]
fn removing_a_hovered_node_moves_hover_to_what_is_now_under_the_pointer() {
    let (mut v, ids) = view();
    move_over(&mut v, ids.clip);
    assert!(v.doc.state(ids.inner).contains(State::HOVER));
    v.doc.remove(ids.inner).expect("remove");
    let sibling = v.doc.append(ids.bar, Element::new("span"));
    assert_eq!(sibling, ids.inner, "the test needs the slot to be reused");
    v.update().expect("layout");
    assert!(!v.doc.state(sibling).contains(State::HOVER));
    assert!(v.doc.state(ids.clip).contains(State::HOVER));
    assert!(v.doc.state(v.doc.root()).contains(State::HOVER));
}

#[test]
fn input_after_a_tree_change_hits_the_new_layout_not_a_reused_slot() {
    let (mut v, ids) = view();
    let at = centre(&v, ids.a);
    v.doc.remove(ids.a).expect("remove");
    let late = v.doc.append(ids.bar, Element::new("button"));
    assert_eq!(late, ids.a, "the test needs the slot to be reused");
    let mut actions = Vec::new();
    for e in [
        Event::PointerMoved { x: at.0, y: at.1 },
        Event::PointerButton {
            button: Button::Left,
            pressed: true,
        },
        Event::PointerButton {
            button: Button::Left,
            pressed: false,
        },
    ] {
        v.handle(&e, &mut actions);
    }
    assert!(actions.contains(&Action::Click(ids.b)), "{actions:?}");
    assert!(!actions.contains(&Action::Click(late)), "{actions:?}");
}

#[test]
fn a_link_with_a_button_role_activates_on_enter_and_space() {
    let mut a = 0;
    let mut v = plain_view(|d| {
        a = d.append(
            d.root(),
            Element::new("a")
                .attr("role", "button")
                .attr("tabindex", "0"),
        );
    });
    assert!(v.focus(Some(a), true));
    assert_eq!(key(&mut v, Key::Space, false), vec![Action::Click(a)]);
    assert_eq!(key(&mut v, Key::Enter, false), vec![Action::Click(a)]);
}

#[test]
fn every_document_change_moves_the_revision_and_input_sees_it_before_the_next_draw() {
    let mut a = 0;
    let mut v = plain_view(|d| {
        a = d.append(d.root(), Element::new("div").attr("tabindex", "0"));
    });
    type Change = Box<dyn Fn(&mut Document)>;
    let changes: Vec<(bool, Change)> = vec![
        (true, Box::new(move |d| d.set_attr(a, "data-off", Some("")))),
        (
            true,
            Box::new(move |d| d.set_attrs(a, &[("title".into(), "t".into())])),
        ),
        (true, Box::new(move |d| d.set_classes(a, &["x".into()]))),
        (true, Box::new(move |d| d.set_id(a, Some("i")))),
        (
            true,
            Box::new(move |d| d.set_inline_style(a, Some("color: red"))),
        ),
        (true, Box::new(move |d| d.set_state(a, State::HOVER, true))),
        (
            false,
            Box::new(move |d| {
                d.append_text(a, "t");
            }),
        ),
    ];
    for (repeatable, change) in &changes {
        let before = v.doc.revision();
        change(&mut v.doc);
        assert_ne!(v.doc.revision(), before);
        let same = v.doc.revision();
        change(&mut v.doc);
        assert_eq!(*repeatable, v.doc.revision() == same);
    }

    let mut doc = Document::new();
    let hidden = doc.append(doc.root(), Element::new("div").class("a"));
    let mut stylist = Stylist::new(MediaEnv::default());
    stylist.add_stylesheet(Stylesheet::parse(
        ".a { width: 100px; height: 100px } .a[data-off] { display: none }",
    ));
    let mut v = View::new(doc, stylist, FixedAdvance);
    v.update().expect("layout");
    v.doc.set_attr(hidden, "data-off", Some(""));
    let mut actions = Vec::new();
    for e in [
        Event::PointerMoved { x: 50.0, y: 50.0 },
        Event::PointerButton {
            button: Button::Left,
            pressed: true,
        },
        Event::PointerButton {
            button: Button::Left,
            pressed: false,
        },
    ] {
        v.handle(&e, &mut actions);
    }
    assert!(!actions.contains(&Action::Click(hidden)), "{actions:?}");
}

#[test]
fn a_click_shows_focus_visible_on_text_entry_but_not_on_buttons() {
    let mut nodes = Vec::new();
    let mut v = plain_view(|d| {
        let r = d.root();
        nodes.push(d.append(
            r,
            Element::new("button").attr("style", "width: 80px; height: 20px"),
        ));
        nodes.push(d.append(r, Element::new("input").attr("type", "password")));
        nodes.push(d.append(
            r,
            Element::new("textarea").style("display: block; width: 60px; height: 20px"),
        ));
        nodes.push(d.append(r, Element::new("div").attr("contenteditable", "true")));
        nodes.push(d.append(r, Element::new("input").attr("type", "checkbox")));
    });
    let shown: Vec<bool> = nodes
        .iter()
        .map(|n| {
            click(&mut v, *n);
            assert_eq!(v.focused(), Some(*n));
            v.doc.state(*n).contains(State::FOCUS_VISIBLE)
        })
        .collect();
    assert_eq!(shown, [false, true, true, true, false]);
    key(&mut v, Key::Tab, true);
    let back = v.focused().expect("focus");
    assert!(v.doc.state(back).contains(State::FOCUS_VISIBLE));
    click(&mut v, nodes[0]);
    assert!(!v.doc.state(nodes[0]).contains(State::FOCUS_VISIBLE));
}

#[test]
fn key_release_does_not_force_synchronous_update_while_pointer_release_still_does() {
    let mut doc = Document::new();
    let btn = doc.append(doc.root(), Element::new("button").class("b"));
    let mut stylist = Stylist::new(MediaEnv::default());
    stylist.add_stylesheet(Stylesheet::parse(
        ".b { width: 100px; height: 40px; opacity: 1 } .b[data-dim] { opacity: 0.25 } .b[data-off] { display: none }",
    ));
    let mut v = View::new(doc, stylist, FixedAdvance);
    v.update().expect("layout");
    let c = centre(&v, btn);

    v.doc.set_attr(btn, "data-dim", Some(""));
    let mut actions = Vec::new();
    v.handle(
        &Event::Key(KeyEvent {
            key: Key::Char('a'),
            pressed: false,
            repeat: false,
            text: None,
            modifiers: Modifiers::default(),
        }),
        &mut actions,
    );
    assert!(
        (v.frame()
            .expect("frame")
            .styles
            .style(btn)
            .expect("style")
            .opacity
            - 1.0)
            .abs()
            < 1e-4
    );

    v.handle(&Event::PointerMoved { x: c.0, y: c.1 }, &mut actions);
    assert!(
        (v.frame()
            .expect("frame")
            .styles
            .style(btn)
            .expect("style")
            .opacity
            - 0.25)
            .abs()
            < 1e-4
    );

    v.handle(
        &Event::PointerButton {
            button: Button::Left,
            pressed: true,
        },
        &mut actions,
    );
    v.doc.set_attr(btn, "data-off", Some(""));
    actions.clear();
    v.handle(
        &Event::PointerButton {
            button: Button::Left,
            pressed: false,
        },
        &mut actions,
    );
    assert!(!actions.contains(&Action::Click(btn)), "{actions:?}");
}

struct CountingMeasure {
    generation: std::cell::Cell<u64>,
}

impl latticeui::layout::TextMeasure for CountingMeasure {
    fn measure(
        &mut self,
        text: &str,
        style: &latticeui::style::computed::ComputedStyle,
        max_width: Option<f32>,
    ) -> (f32, f32) {
        FixedAdvance.measure(text, style, max_width)
    }

    fn generation(&self) -> u64 {
        self.generation.get()
    }
}

#[test]
fn zero_damage_draw_skips_rerender_and_every_invalidation_rerenders() {
    let css = "
        body { background-color: rgb(250, 250, 250); margin: 0 }
        @media (prefers-color-scheme: dark) { body { background-color: rgb(20, 20, 20) } }
        .list { height: 60px; width: 120px; overflow: auto; scrollbar-width: none }
        .row { height: 40px; background-color: rgb(220, 220, 220) }
        .row:nth-child(2) { background-color: rgb(180, 200, 220) }
        .btn { display: block; width: 80px; height: 24px; background-color: rgb(100, 120, 140) }
        .btn.alt { background-color: rgb(200, 80, 80) }
        .btn:hover { background-color: rgb(140, 160, 180) }
        input { display: block; width: 100px; height: 24px; color: rgb(10, 10, 10); caret-color: rgb(200, 0, 0) }
    ";
    let mut doc = Document::new();
    let body = doc.append(doc.root(), Element::new("body"));
    let list = doc.append(body, Element::new("div").class("list"));
    for _ in 0..4 {
        doc.append(list, Element::new("div").class("row"));
    }
    let btn = doc.append(body, Element::new("button").class("btn"));
    doc.append_text(btn, "Go");
    let field = doc.append(body, Element::new("input").attr("value", "abc"));

    let mut stylist = Stylist::new(MediaEnv {
        width: 200.0,
        height: 200.0,
        ..MediaEnv::default()
    });
    stylist.add_stylesheet(Stylesheet::parse(css));
    let mut v = View::new(
        doc,
        stylist,
        CountingMeasure {
            generation: std::cell::Cell::new(1),
        },
    );
    let mut canvas =
        latticeui::raster::Canvas::new(200, 200, 1.0, latticeui::style::value::Rgba::WHITE);

    assert!(!v.draw(&mut canvas).is_empty());
    let first_serial = v.frame_serial();
    assert!(v.draw(&mut canvas).is_empty());
    assert_eq!(v.frame_serial(), first_serial);

    v.doc.set_classes(btn, &["btn".into(), "alt".into()]);
    assert!(!v.draw(&mut canvas).is_empty());
    assert!(v.frame_serial() > first_serial);
    assert!(v.draw(&mut canvas).is_empty());

    let btn_box = v
        .frame()
        .expect("frame")
        .layout
        .get(btn)
        .expect("btn")
        .border_box;
    let mut actions = Vec::new();
    v.handle(
        &Event::PointerMoved {
            x: btn_box.x + 5.0,
            y: btn_box.y + 5.0,
        },
        &mut actions,
    );
    assert!(!v.draw(&mut canvas).is_empty());
    assert!(v.draw(&mut canvas).is_empty());

    assert!(v.scroll_to(list, 0.0, 40.0));
    assert!(!v.draw(&mut canvas).is_empty());
    assert!(v.draw(&mut canvas).is_empty());

    assert!(v.focus(Some(field), true));
    assert!(!v.draw(&mut canvas).is_empty());
    let wake = v.wake().expect("blink wake");
    v.tick(wake + std::time::Duration::from_millis(200));
    assert!(!v.draw(&mut canvas).is_empty());

    v.stylist.env.dark = true;
    assert!(!v.draw(&mut canvas).is_empty());
    assert!(v.draw(&mut canvas).is_empty());

    v.handle(
        &Event::Resized {
            width: 240.0,
            height: 200.0,
            scale: 1.0,
        },
        &mut actions,
    );
    canvas.ensure(240, 200, 1.0, latticeui::style::value::Rgba::WHITE);
    assert!(!v.draw(&mut canvas).is_empty());
    assert!(v.draw(&mut canvas).is_empty());

    let before_gen = v.frame_serial();
    v.measure.generation.set(2);
    v.update().expect("layout");
    assert!(v.frame_serial() > before_gen);
    assert!(!v.frame().expect("frame").layout_reused);

    let mut fresh_canvas =
        latticeui::raster::Canvas::new(240, 200, 1.0, latticeui::style::value::Rgba::WHITE);
    assert!(!v.draw(&mut fresh_canvas).is_empty());
    assert!(v.draw(&mut fresh_canvas).is_empty());
}

#[test]
fn view_prepare_tracks_frame_serial_surface_changes_and_canvas_parity() {
    use latticeui::raster::{Canvas, SurfaceInfo};
    use latticeui::style::value::Rgba;
    use latticeui::view::PreparedFrame;

    let mut doc = Document::new();
    let box_node = doc.append(doc.root(), Element::new("div").class("card"));
    let mut stylist = Stylist::new(MediaEnv {
        width: 200.0,
        height: 120.0,
        ..MediaEnv::default()
    });
    stylist.add_stylesheet(Stylesheet::parse(
        ".card { width: 80px; height: 40px; background: #369 } .card:hover { background: #396 } .card.alt { background: #933 }",
    ));
    let mut view = View::new(doc, stylist, FixedAdvance);
    let s1 = SurfaceInfo::new(200, 120, 1.0, Rgba::WHITE);

    let first_serial = match view.prepare(s1) {
        PreparedFrame::Ready {
            display_list,
            frame_serial,
            surface,
        } => {
            assert!(!display_list.items.is_empty());
            assert_eq!(surface, s1);
            frame_serial
        }
        other => panic!("expected Ready, got {other:?}"),
    };
    assert!(matches!(
        view.prepare(s1),
        PreparedFrame::Unchanged { frame_serial, .. } if frame_serial == first_serial
    ));

    let s2 = SurfaceInfo::new(240, 120, 1.0, Rgba::WHITE);
    assert!(matches!(
        view.prepare(s2),
        PreparedFrame::Ready { frame_serial, surface, .. }
            if frame_serial == first_serial && surface == s2
    ));
    assert!(matches!(
        view.prepare(s2),
        PreparedFrame::Unchanged { frame_serial, .. } if frame_serial == first_serial
    ));

    let s2_tall = SurfaceInfo::new(240, 150, 1.0, Rgba::WHITE);
    assert!(matches!(
        view.prepare(s2_tall),
        PreparedFrame::Ready { frame_serial, surface, .. }
            if frame_serial == first_serial && surface == s2_tall
    ));

    let s3 = SurfaceInfo::new(240, 150, 2.0, Rgba::WHITE);
    assert!(matches!(
        view.prepare(s3),
        PreparedFrame::Ready { surface, .. } if surface == s3
    ));

    let s4 = SurfaceInfo::new(240, 150, 2.0, Rgba::BLACK);
    assert!(matches!(
        view.prepare(s4),
        PreparedFrame::Ready { surface, .. } if surface == s4
    ));

    let mut actions = Vec::new();
    view.handle(&Event::PointerMoved { x: 10.0, y: 10.0 }, &mut actions);
    let hover_serial = match view.prepare(s4) {
        PreparedFrame::Ready { frame_serial, .. } => {
            assert!(frame_serial > first_serial);
            frame_serial
        }
        other => panic!("expected Ready after hover state change, got {other:?}"),
    };
    assert!(matches!(
        view.prepare(s4),
        PreparedFrame::Unchanged { frame_serial, .. } if frame_serial == hover_serial
    ));

    view.doc
        .set_classes(box_node, &["card".into(), "alt".into()]);
    let next_serial = match view.prepare(s4) {
        PreparedFrame::Ready { frame_serial, .. } => {
            assert!(frame_serial > hover_serial);
            frame_serial
        }
        other => panic!("expected Ready after DOM change, got {other:?}"),
    };
    assert!(matches!(
        view.prepare(s4),
        PreparedFrame::Unchanged { frame_serial, .. } if frame_serial == next_serial
    ));

    let mut canvas_a = Canvas::new(240, 150, 2.0, Rgba::BLACK);
    assert_eq!(view.draw(&mut canvas_a), vec![canvas_a.full()]);
    assert!(view.draw(&mut canvas_a).is_empty());

    canvas_a.reset(240, 150, 2.0, Rgba::BLACK);
    assert_eq!(view.draw(&mut canvas_a), vec![canvas_a.full()]);
    assert!(view.draw(&mut canvas_a).is_empty());

    let mut canvas_b = Canvas::new(240, 150, 2.0, Rgba::BLACK);
    assert_eq!(view.draw(&mut canvas_b), vec![canvas_b.full()]);
    assert!(view.draw(&mut canvas_b).is_empty());
}

#[cfg(feature = "bench-metrics")]
#[test]
fn view_prepare_resets_render_metrics_between_calls() {
    use latticeui::raster::SurfaceInfo;
    use latticeui::style::value::Rgba;
    use latticeui::view::PreparedFrame;

    let mut doc = Document::new();
    doc.append(doc.root(), Element::new("div").class("card"));
    let mut stylist = Stylist::new(MediaEnv {
        width: 200.0,
        height: 120.0,
        ..MediaEnv::default()
    });
    stylist.add_stylesheet(Stylesheet::parse(
        ".card { width: 80px; height: 40px; background: #369 }",
    ));
    let mut view = View::new(doc, stylist, FixedAdvance);
    let surface = SurfaceInfo::new(200, 120, 1.0, Rgba::WHITE);

    assert!(matches!(view.prepare(surface), PreparedFrame::Ready { .. }));
    assert!(matches!(
        view.prepare(surface),
        PreparedFrame::Unchanged { .. }
    ));
    assert_eq!(view.take_render_metrics().passes, 0);
}
