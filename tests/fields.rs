use latticeui::css::sheet::{MediaEnv, Stylesheet};
use latticeui::dom::NodeId;
use latticeui::layout::{FixedAdvance, Rect, TextMeasure};
use latticeui::paint::Item;
use latticeui::platform::{Button, Event, Key, KeyEvent, Modifiers};
use latticeui::raster::Canvas;
use latticeui::secret::Secret;
use latticeui::style::cascade::Stylist;
use latticeui::style::value::Rgba;
use latticeui::text::SystemText;
use latticeui::ui::{Context, El, Program, Runtime, el};
use latticeui::view::Action;

const CSS: &str = "
body, html { margin: 0 }
input { display: block; width: 100px; height: 20px; padding: 0 4px; border: 0;
  font-size: 16px; line-height: 20px; color: rgb(0, 0, 0) }
.red { caret-color: rgb(255, 0, 0) }
";

const SELECTION: Rgba = Rgba::new(0.21, 0.52, 0.89, 0.4);

#[derive(Clone)]
struct Spec {
    key: String,
    value: String,
    attrs: Vec<(String, String)>,
}

fn spec(key: &str, value: &str, attrs: &[(&str, &str)]) -> Spec {
    Spec {
        key: key.into(),
        value: value.into(),
        attrs: attrs
            .iter()
            .map(|(n, v)| (n.to_string(), v.to_string()))
            .collect(),
    }
}

struct Form {
    fields: Vec<Spec>,
    accept: bool,
    seen: Vec<(String, String)>,
}

enum Msg {
    Input(String, String),
    Refresh,
}

const REFRESH: Key = Key::Other(99);

impl Program for Form {
    type Msg = Msg;

    fn view(&self) -> El<Msg> {
        el("div")
            .on_key(|e| (e.key == REFRESH || e.key == Key::Char('#')).then_some(Msg::Refresh))
            .children(self.fields.iter().map(|f| {
                let key = f.key.clone();
                let password = f.attrs.iter().any(|(n, v)| n == "type" && v == "password");
                let e: El<String> = el("input").key(&f.key).id(&f.key);
                let mut e = if password {
                    e.secret_value(&Secret::from(f.value.as_str()))
                        .on_secret_input(|v| v.expose().to_string())
                } else {
                    e.attr("value", &f.value).on_input(|v| v)
                };
                for (n, v) in &f.attrs {
                    e = match n.as_str() {
                        "class" => e.class(v),
                        "style" => e.style(v),
                        _ => e.attr(n, v),
                    };
                }
                e.map(move |v| Msg::Input(key.clone(), v))
            }))
    }

    fn update(&mut self, msg: Msg, _: &mut Context<Self::Msg>) {
        if let Msg::Input(k, v) = msg {
            self.seen.push((k.clone(), v.clone()));
            if self.accept
                && let Some(f) = self.fields.iter_mut().find(|f| f.key == k)
            {
                let has = |name: &str| f.attrs.iter().any(|(n, _)| n == name);
                f.value = if has("data-upper") {
                    v.to_uppercase()
                } else if has("data-digits") {
                    v.chars().filter(|c| c.is_ascii_digit()).collect()
                } else {
                    v
                };
            }
        }
    }
}

type Rt<M> = Runtime<Form, M>;

fn form<M: TextMeasure>(fields: Vec<Spec>, measure: M) -> Rt<M> {
    let mut s = Stylist::new(MediaEnv {
        width: 400.0,
        height: 300.0,
        ..MediaEnv::default()
    });
    s.add_stylesheet(Stylesheet::parse(CSS));
    let program = Form {
        fields,
        accept: true,
        seen: Vec::new(),
    };
    let mut rt = Runtime::new(program, s, measure);
    rt.view_mut().update().expect("layout");
    rt
}

fn node<M: TextMeasure>(rt: &Rt<M>, id: &str) -> NodeId {
    let doc = &rt.view().doc;
    doc.descendants(doc.root())
        .into_iter()
        .find(|n| doc.element(*n).and_then(|e| e.id.as_deref()) == Some(id))
        .unwrap_or_else(|| panic!("no #{id}"))
}

fn ev<M: TextMeasure>(rt: &mut Rt<M>, e: Event) {
    rt.dispatch(&e);
    rt.view_mut().update().expect("layout");
}

fn none() -> Modifiers {
    Modifiers::default()
}

fn shift() -> Modifiers {
    Modifiers {
        shift: true,
        ..none()
    }
}

fn ctrl() -> Modifiers {
    Modifiers {
        ctrl: true,
        ..none()
    }
}

fn ctrl_shift() -> Modifiers {
    Modifiers {
        ctrl: true,
        shift: true,
        ..none()
    }
}

fn key_text(k: &Key) -> Option<String> {
    match k {
        Key::Char(c) => Some(c.to_string()),
        Key::Space => Some(" ".into()),
        Key::Enter => Some("\r".into()),
        Key::Backspace => Some("\u{8}".into()),
        Key::Delete => Some("\u{7f}".into()),
        Key::Escape => Some("\u{1b}".into()),
        _ => None,
    }
}

fn press<M: TextMeasure>(rt: &mut Rt<M>, k: Key, modifiers: Modifiers) {
    let text = key_text(&k);
    ev(
        rt,
        Event::Key(KeyEvent {
            key: k,
            pressed: true,
            repeat: false,
            text: text.map(Into::into),
            modifiers,
        }),
    );
}

fn press_text<M: TextMeasure>(rt: &mut Rt<M>, text: &str) {
    ev(
        rt,
        Event::Key(KeyEvent {
            key: Key::Char(text.chars().next().unwrap_or('x')),
            pressed: true,
            repeat: false,
            text: Some(text.into()),
            modifiers: none(),
        }),
    );
}

fn typed<M: TextMeasure>(rt: &mut Rt<M>, s: &str) {
    for c in s.chars() {
        press(rt, Key::Char(c), none());
    }
}

fn focus<M: TextMeasure>(rt: &mut Rt<M>, id: &str) {
    let n = node(rt, id);
    rt.view_mut().focus(Some(n), true);
    rt.view_mut().update().expect("layout");
}

fn refresh<M: TextMeasure>(rt: &mut Rt<M>) {
    press(rt, REFRESH, none());
}

fn set<M: TextMeasure>(rt: &mut Rt<M>, id: &str, value: &str) {
    if let Some(f) = rt.program.fields.iter_mut().find(|f| f.key == id) {
        f.value = value.into();
    }
    refresh(rt);
}

fn sel<M: TextMeasure>(rt: &Rt<M>, id: &str) -> (usize, usize) {
    let f = rt.view().field(node(rt, id)).expect("field state");
    (f.anchor, f.caret)
}

fn value<M: TextMeasure>(rt: &Rt<M>, id: &str) -> String {
    rt.program
        .fields
        .iter()
        .find(|f| f.key == id)
        .map(|f| f.value.clone())
        .expect("field")
}

fn content<M: TextMeasure>(rt: &Rt<M>, id: &str) -> Rect {
    rt.view()
        .frame()
        .and_then(|f| f.layout.get(node(rt, id)))
        .expect("box")
        .content_box()
}

fn button<M: TextMeasure>(rt: &mut Rt<M>, pressed: bool) {
    ev(
        rt,
        Event::PointerButton {
            button: Button::Left,
            pressed,
        },
    );
}

fn click_at<M: TextMeasure>(rt: &mut Rt<M>, x: f32, y: f32) {
    ev(rt, Event::PointerMoved { x, y });
    button(rt, true);
    button(rt, false);
}

fn items<M: TextMeasure>(rt: &Rt<M>) -> Vec<Item> {
    rt.view().frame().expect("frame").display_list.items.clone()
}

fn carets(items: &[Item]) -> Vec<(Rect, Rgba)> {
    items
        .iter()
        .filter_map(|i| match i {
            Item::Fill { rect, color, .. } if rect.width == 1.0 => Some((*rect, *color)),
            _ => None,
        })
        .collect()
}

fn selections(items: &[Item]) -> Vec<Rect> {
    items
        .iter()
        .filter_map(|i| match i {
            Item::Fill { rect, color, .. } if *color == SELECTION => Some(*rect),
            _ => None,
        })
        .collect()
}

fn texts(items: &[Item]) -> Vec<(String, Rect, Rgba)> {
    items
        .iter()
        .filter_map(|i| match i {
            Item::Text {
                text, rect, color, ..
            } => Some((text.clone(), *rect, *color)),
            _ => None,
        })
        .collect()
}

#[test]
fn arrows_move_by_grapheme_ctrl_by_word_and_shift_extends_from_the_anchor() {
    let v = "ab c\u{301}d ef";
    let mut rt = form(vec![spec("a", v, &[])], FixedAdvance);
    focus(&mut rt, "a");
    assert_eq!(sel(&rt, "a"), (10, 10));
    let mut seen = Vec::new();
    for _ in 0..5 {
        press(&mut rt, Key::Left, none());
        seen.push(sel(&rt, "a").1);
    }
    assert_eq!(seen, vec![9, 8, 7, 6, 3]);
    let steps: Vec<(Key, Modifiers, (usize, usize))> = vec![
        (Key::Left, ctrl(), (0, 0)),
        (Key::Right, ctrl(), (2, 2)),
        (Key::End, shift(), (2, 10)),
        (Key::Home, none(), (0, 0)),
        (Key::Right, shift(), (0, 1)),
        (Key::Right, shift(), (0, 2)),
        (Key::Right, none(), (2, 2)),
        (Key::Left, shift(), (2, 1)),
        (Key::Left, none(), (1, 1)),
        (Key::Down, none(), (10, 10)),
        (Key::Right, none(), (10, 10)),
        (Key::Up, none(), (0, 0)),
        (Key::Left, none(), (0, 0)),
        (Key::Right, ctrl_shift(), (0, 2)),
        (Key::Right, ctrl_shift(), (0, 7)),
        (Key::Left, ctrl_shift(), (0, 3)),
    ];
    for (k, m, want) in steps {
        press(&mut rt, k.clone(), m);
        assert_eq!(sel(&rt, "a"), want, "{k:?} {m:?}");
        assert!(v.is_char_boundary(want.0) && v.is_char_boundary(want.1));
    }
    assert!(rt.program.seen.is_empty());
}

#[test]
fn typing_replaces_the_selection_and_deletion_takes_a_grapheme_or_a_word() {
    let mut rt = form(
        vec![
            spec("a", "one two", &[]),
            spec("p", "pa ss wd", &[("type", "password")]),
        ],
        FixedAdvance,
    );
    focus(&mut rt, "a");
    press(&mut rt, Key::Char('a'), ctrl());
    assert_eq!(sel(&rt, "a"), (0, 7));
    typed(&mut rt, "x");
    assert_eq!((value(&rt, "a").as_str(), sel(&rt, "a")), ("x", (1, 1)));
    typed(&mut rt, "y z");
    press(&mut rt, Key::Backspace, none());
    assert_eq!(value(&rt, "a"), "xy ");
    press(&mut rt, Key::Home, none());
    press(&mut rt, Key::Delete, none());
    assert_eq!(value(&rt, "a"), "y ");
    let before = rt.program.seen.len();
    press(&mut rt, Key::Home, none());
    press(&mut rt, Key::Backspace, none());
    press(&mut rt, Key::End, none());
    press(&mut rt, Key::Delete, none());
    assert_eq!(rt.program.seen.len(), before);
    set(&mut rt, "a", "say hi there");
    press(&mut rt, Key::End, none());
    press(&mut rt, Key::Backspace, ctrl());
    assert_eq!(value(&rt, "a"), "say hi ");
    press(&mut rt, Key::Home, none());
    press(&mut rt, Key::Delete, ctrl());
    assert_eq!(value(&rt, "a"), " hi ");
    press(&mut rt, Key::Char('a'), ctrl());
    press(&mut rt, Key::Delete, none());
    assert_eq!((value(&rt, "a").as_str(), sel(&rt, "a")), ("", (0, 0)));
    let before = rt.program.seen.len();
    typed(&mut rt, "#");
    assert_eq!(
        (value(&rt, "a").as_str(), rt.program.seen.len()),
        ("", before)
    );

    focus(&mut rt, "p");
    press(&mut rt, Key::Left, ctrl());
    assert_eq!(sel(&rt, "p"), (0, 0));
    press(&mut rt, Key::Right, ctrl());
    assert_eq!(sel(&rt, "p"), (8, 8));
    press(&mut rt, Key::Backspace, ctrl());
    assert_eq!(value(&rt, "p"), "");
}

#[test]
fn the_app_decides_the_value_and_an_outside_change_moves_the_caret_to_a_boundary() {
    let mut rt = form(vec![spec("a", "ab", &[])], FixedAdvance);
    rt.program.accept = false;
    focus(&mut rt, "a");
    typed(&mut rt, "x");
    assert_eq!(rt.program.seen, vec![("a".to_string(), "abx".to_string())]);
    assert_eq!((value(&rt, "a").as_str(), sel(&rt, "a")), ("ab", (2, 2)));
    assert_eq!(texts(&items(&rt))[0].0, "ab");
    press(&mut rt, Key::Home, shift());
    typed(&mut rt, "Q");
    assert_eq!(rt.program.seen[1].1, "Q");
    assert_eq!((value(&rt, "a").as_str(), sel(&rt, "a")), ("ab", (2, 0)));
    set(&mut rt, "a", "xyz");
    assert_eq!(sel(&rt, "a"), (0, 0));
    assert_eq!(texts(&items(&rt))[0].0, "xyz");
    set(&mut rt, "a", "ab");

    rt.program.accept = true;
    press(&mut rt, Key::End, none());
    typed(&mut rt, "c");
    assert_eq!((value(&rt, "a").as_str(), sel(&rt, "a")), ("abc", (3, 3)));
    set(&mut rt, "a", "Z");
    assert_eq!(sel(&rt, "a"), (1, 1));
    set(&mut rt, "a", "abc");
    press(&mut rt, Key::Right, none());
    press(&mut rt, Key::Right, none());
    assert_eq!(sel(&rt, "a"), (3, 3));
    press(&mut rt, Key::Left, none());
    press(&mut rt, Key::Left, none());
    set(&mut rt, "a", "e\u{301}\u{301}x");
    assert_eq!(sel(&rt, "a"), (0, 0));
    press(&mut rt, Key::Char('a'), ctrl());
    assert_eq!(sel(&rt, "a"), (0, 6));
    set(&mut rt, "a", "hello");
    assert_eq!(sel(&rt, "a"), (5, 5));
}

#[test]
fn edit_state_follows_the_node_handle() {
    let mut rt = form(
        vec![spec("a", "first", &[]), spec("b", "second", &[])],
        FixedAdvance,
    );
    focus(&mut rt, "a");
    press(&mut rt, Key::Home, none());
    press(&mut rt, Key::Right, shift());
    let a = node(&rt, "a");
    rt.program.fields.swap(0, 1);
    refresh(&mut rt);
    assert_eq!(node(&rt, "a"), a);
    assert_eq!(rt.view().focused(), Some(a));
    assert_eq!((sel(&rt, "a"), sel(&rt, "b")), ((0, 1), (6, 6)));
    assert_eq!(rt.view().field_count(), 2);

    rt.program.fields.retain(|f| f.key != "a");
    refresh(&mut rt);
    assert_eq!(rt.view().field_count(), 1);
    rt.program.fields.push(spec("c", "new", &[]));
    refresh(&mut rt);
    assert_eq!(sel(&rt, "c"), (3, 3));
    assert_eq!(rt.view().field_count(), 2);

    focus(&mut rt, "b");
    assert_eq!(carets(&items(&rt)).len(), 1);
    rt.view_mut().focus(None, false);
    rt.view_mut().update().expect("layout");
    assert!(carets(&items(&rt)).is_empty());
    assert_eq!(value(&rt, "b"), "second");
    assert_eq!(texts(&items(&rt))[0].0, "second");
}

#[test]
fn a_click_places_the_caret_a_drag_selects_and_shift_click_extends() {
    let mut rt = form(
        vec![
            spec("a", "hello", &[]),
            spec("r", "hello", &[("readonly", "")]),
            spec("d", "hello", &[("disabled", "")]),
        ],
        FixedAdvance,
    );
    let c = content(&rt, "a");
    let y = c.y + 10.0;
    click_at(&mut rt, c.x + 17.0, y);
    assert_eq!(rt.view().focused(), Some(node(&rt, "a")));
    assert_eq!(sel(&rt, "a"), (2, 2));
    click_at(&mut rt, c.x + 90.0, y);
    assert_eq!(sel(&rt, "a"), (5, 5));
    click_at(&mut rt, c.x - 3.0, y);
    assert_eq!(sel(&rt, "a"), (0, 0));

    ev(&mut rt, Event::PointerMoved { x: c.x + 1.0, y });
    button(&mut rt, true);
    ev(&mut rt, Event::PointerMoved { x: c.x + 33.0, y });
    assert_eq!(sel(&rt, "a"), (0, 4));
    button(&mut rt, false);
    ev(&mut rt, Event::PointerMoved { x: c.x + 9.0, y });
    assert_eq!(sel(&rt, "a"), (0, 4));

    ev(&mut rt, Event::Modifiers(shift()));
    click_at(&mut rt, c.x + 23.0, y);
    assert_eq!(sel(&rt, "a"), (0, 3));
    ev(&mut rt, Event::Modifiers(none()));
    click_at(&mut rt, c.x + 9.0, y);
    assert_eq!(sel(&rt, "a"), (1, 1));

    let r = content(&rt, "r");
    click_at(&mut rt, r.x + 17.0, r.y + 10.0);
    assert_eq!(rt.view().focused(), Some(node(&rt, "r")));
    assert_eq!(sel(&rt, "r"), (2, 2));
    press(&mut rt, Key::End, shift());
    assert_eq!(sel(&rt, "r"), (2, 5));
    typed(&mut rt, "x");
    press(&mut rt, Key::Backspace, none());
    press(&mut rt, Key::Delete, ctrl());
    assert!(rt.program.seen.is_empty());
    assert_eq!(value(&rt, "r"), "hello");

    let d = content(&rt, "d");
    click_at(&mut rt, d.x + 17.0, d.y + 10.0);
    assert_eq!(rt.view().focused(), None);
    let dn = node(&rt, "d");
    assert!(!rt.view_mut().focus(Some(dn), true));
    typed(&mut rt, "x");
    assert!(rt.program.seen.is_empty());

    focus(&mut rt, "a");
    let an = node(&rt, "a");
    rt.view_mut().doc.set_attr(an, "disabled", Some(""));
    let k = KeyEvent {
        key: Key::Char('x'),
        pressed: true,
        repeat: false,
        text: Some("x".into()),
        modifiers: none(),
    };
    let mut actions = Vec::new();
    assert!(!rt.view_mut().edit_key(&k, &mut actions));
    assert!(actions.is_empty());
}

#[test]
fn a_field_scrolls_its_text_to_keep_the_caret_inside_the_content_box() {
    let long = "abcdefghij".repeat(4);
    let mut rt = form(vec![spec("a", &long, &[])], FixedAdvance);
    let c = content(&rt, "a");
    assert_eq!((c.x, c.width), (4.0, 100.0));
    focus(&mut rt, "a");
    let clipped = |items: &[Item]| {
        let mut clips: Vec<Rect> = Vec::new();
        let mut found = 0;
        for i in items {
            match i {
                Item::PushClip { rect, .. } => clips.push(*rect),
                Item::PopClip => {
                    clips.pop();
                }
                Item::Text { text, .. } if *text == long => {
                    assert_eq!(clips.last(), Some(&c));
                    found += 1;
                }
                _ => {}
            }
        }
        found
    };
    let list = items(&rt);
    assert_eq!(clipped(&list), 1);
    let (caret, _) = carets(&list)[0];
    assert_eq!(caret.x, c.x + c.width - 1.0);
    assert_eq!(texts(&list)[0].1.x, c.x - (320.0 + 1.0 - c.width));
    press(&mut rt, Key::Home, none());
    let list = items(&rt);
    assert_eq!(clipped(&list), 1);
    assert_eq!(carets(&list)[0].0.x, c.x);
    assert_eq!(texts(&list)[0].1.x, c.x);
    for _ in 0..13 {
        press(&mut rt, Key::Right, none());
    }
    let x = carets(&items(&rt))[0].0.x;
    assert!(x >= c.x && x <= c.x + c.width - 1.0, "{x}");
    press(&mut rt, Key::End, none());
    click_at(&mut rt, c.x + 3.0, c.y + 10.0);
    assert_eq!(sel(&rt, "a").1, 28);
    press(&mut rt, Key::End, none());
    set(&mut rt, "a", "ab");
    let list = items(&rt);
    assert_eq!(texts(&list)[0].1.x, c.x);
    assert_eq!(carets(&list)[0].0.x, c.x + 16.0);
}

#[test]
fn a_long_value_draws_no_pixel_outside_the_field() {
    let long = "WWWWWWWWWW".repeat(8);
    let mut rt = form(vec![spec("a", &long, &[])], SystemText::new());
    focus(&mut rt, "a");
    for step in 0..2 {
        if step == 1 {
            press(&mut rt, Key::Home, none());
        }
        let mut canvas = Canvas::new(400, 300, 1.0, Rgba::WHITE);
        canvas.draw(&rt.view().frame().expect("frame").display_list);
        let mut inked = 0;
        for y in 0..300 {
            for x in 0..400 {
                let inside = (4..104).contains(&x) && y < 20;
                let px = canvas.pixel(x, y);
                if inside {
                    inked += usize::from(px != [255, 255, 255, 255]);
                } else {
                    assert_eq!(px, [255, 255, 255, 255], "{x},{y} step {step}");
                }
            }
        }
        assert!(inked > 100, "{inked}");
    }
}

#[test]
fn paint_shows_the_placeholder_the_selection_and_a_caret_only_with_focus() {
    let mut rt = form(
        vec![
            spec("a", "", &[("placeholder", "Find\nit"), ("class", "red")]),
            spec("b", "hello", &[]),
            spec("t", "a\tb\u{85}c\u{2028}d", &[]),
        ],
        FixedAdvance,
    );
    let list = items(&rt);
    let t = texts(&list);
    assert_eq!((t[0].0.as_str(), t[1].0.as_str()), ("Findit", "hello"));
    assert_eq!(t[2].0, "a b\u{a0}c\u{2007}d");
    assert_eq!(t[2].0.len(), "a\tb\u{85}c\u{2028}d".len());
    assert!((t[0].2.a - 0.54).abs() < 1e-6 && t[1].2.a == 1.0);
    assert!(carets(&list).is_empty());

    focus(&mut rt, "a");
    let a = content(&rt, "a");
    let c = carets(&items(&rt));
    assert_eq!(c.len(), 1);
    assert_eq!((c[0].0.x, c[0].1), (a.x, Rgba::new(1.0, 0.0, 0.0, 1.0)));

    focus(&mut rt, "b");
    press(&mut rt, Key::Char('a'), ctrl());
    let b = content(&rt, "b");
    let list = items(&rt);
    assert_eq!(
        selections(&list),
        vec![Rect {
            x: b.x,
            y: b.y,
            width: 40.0,
            height: 20.0
        }]
    );
    let c = carets(&list);
    assert_eq!(c, vec![(c[0].0, Rgba::new(0.0, 0.0, 0.0, 1.0))]);
    assert_eq!(c[0].0.x, b.x + 40.0);
    ev(&mut rt, Event::Focus(false));
    let list = items(&rt);
    assert!(carets(&list).is_empty() && selections(&list).is_empty());
    ev(&mut rt, Event::Focus(true));
    assert_eq!(carets(&items(&rt)).len(), 1);
}

#[test]
fn a_password_reaches_paint_and_debug_output_only_as_bullets() {
    let secret = "hunt\u{e9}r2e\u{301}";
    let mut rt = form(
        vec![spec("p", secret, &[("type", "password")])],
        FixedAdvance,
    );
    focus(&mut rt, "p");
    press(&mut rt, Key::Char('a'), ctrl());
    let frame = rt.view().frame().expect("frame");
    let t = texts(&frame.display_list.items);
    assert_eq!(t[0].0, "\u{2022}".repeat(8));
    assert_eq!(selections(&frame.display_list.items)[0].width, 64.0);
    let dump = format!("{:?} {:?}", frame.display_list, frame.warnings);
    for leak in ["hunt", "r2e", "\u{e9}"] {
        assert!(!dump.contains(leak), "{leak}");
    }

    let p = node(&rt, "p");
    let mut actions = Vec::new();
    let view = rt.view_mut();
    for c in ['Q', 'Z'] {
        let k = KeyEvent {
            key: Key::Char(c),
            pressed: true,
            repeat: false,
            text: Some(c.to_string().into()),
            modifiers: none(),
        };
        view.handle(&Event::Key(k.clone()), &mut actions);
        assert!(view.edit_key(&k, &mut actions));
    }
    assert!(actions.iter().any(|a| matches!(
        a,
        Action::Input { target, value } if *target == p && value.expose() == "Z"
    )));
    let dump = format!("{actions:?}");
    for leak in ["Q", "Z", "hunt"] {
        assert!(!dump.contains(leak), "{leak} in {dump}");
    }

    let mut rt = form(
        vec![spec("p", "hunter2", &[("type", "password")])],
        SystemText::new(),
    );
    focus(&mut rt, "p");
    let glyphs: Vec<u32> = items(&rt)
        .iter()
        .filter_map(|i| match i {
            Item::Glyphs { runs, .. } => Some(runs),
            _ => None,
        })
        .flatten()
        .flat_map(|r| r.glyphs.iter().map(|g| g.id))
        .collect();
    assert_eq!(glyphs.len(), 7);
    assert!(glyphs.iter().all(|g| *g == glyphs[0]));
}

#[test]
fn maxlength_counts_utf16_units_and_typed_control_characters_are_dropped() {
    let mut rt = form(
        vec![
            spec("m", "a", &[("maxlength", "3")]),
            spec("n", "", &[("maxlength", "-1")]),
            spec("g", "", &[("maxlength", "x")]),
            spec("o", "abcdef", &[("maxlength", "3")]),
            spec("c", "", &[]),
        ],
        FixedAdvance,
    );
    focus(&mut rt, "m");
    press_text(&mut rt, "\u{1F600}b");
    assert_eq!(value(&rt, "m"), "a\u{1F600}");
    let before = rt.program.seen.len();
    typed(&mut rt, "c");
    assert_eq!(rt.program.seen.len(), before);
    focus(&mut rt, "n");
    typed(&mut rt, "abcd");
    assert_eq!(value(&rt, "n"), "abcd");
    focus(&mut rt, "g");
    typed(&mut rt, "abcd");
    assert_eq!(value(&rt, "g"), "abcd");
    focus(&mut rt, "o");
    typed(&mut rt, "x");
    assert_eq!(value(&rt, "o"), "abcdef");
    press(&mut rt, Key::Backspace, none());
    assert_eq!(value(&rt, "o"), "abcde");
    focus(&mut rt, "c");
    press_text(&mut rt, "x\ny\u{7}\u{2028}\u{85}z");
    assert_eq!(value(&rt, "c"), "xyz");
    let before = rt.program.seen.len();
    for k in [Key::Enter, Key::Escape, Key::Tab] {
        press(&mut rt, k, none());
        focus(&mut rt, "c");
    }
    assert_eq!(rt.program.seen.len(), before);
}

#[test]
fn hostile_values_keys_and_pointer_positions_never_panic() {
    let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
    let values = [
        "a".repeat(20_000),
        format!("e{}", "\u{301}".repeat(300)),
        family.repeat(100),
        "\u{5e9}\u{5dc}\u{5d5}\u{5dd} \u{5e2}\u{5d5}\u{5dc}\u{5dd} abc".to_string(),
        "\u{202e}abc\u{202c}def".to_string(),
        "a\nb\r\n\tc\u{2028}d\u{85}e\u{0}".to_string(),
    ];
    let xs = [
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        1e30,
        -1e30,
        5.0,
        50.0,
    ];
    for masked in [false, true] {
        for v in &values {
            let attrs: &[(&str, &str)] = if masked { &[("type", "password")] } else { &[] };
            let mut rt = form(vec![spec("a", v, attrs)], SystemText::new());
            let mut canvas = Canvas::new(400, 300, 1.5, Rgba::WHITE);
            click_at(&mut rt, 10.0, 10.0);
            for x in xs {
                ev(&mut rt, Event::PointerMoved { x, y: 10.0 });
                button(&mut rt, true);
                ev(&mut rt, Event::PointerMoved { x: -x, y: 10.0 });
                button(&mut rt, false);
                click_at(&mut rt, x, x);
                rt.view_mut().draw(&mut canvas);
            }
            focus(&mut rt, "a");
            for k in [
                Key::Left,
                Key::Right,
                Key::Home,
                Key::End,
                Key::Backspace,
                Key::Delete,
            ] {
                for m in [none(), shift(), ctrl(), ctrl_shift()] {
                    press(&mut rt, k.clone(), m);
                    typed(&mut rt, "\u{e9}");
                }
            }
            let now = value(&rt, "a");
            let mut cut = now.len() / 2;
            while !now.is_char_boundary(cut) {
                cut -= 1;
            }
            set(&mut rt, "a", &now[..cut]);
            rt.view_mut().draw(&mut canvas);
            let (anchor, caret) = sel(&rt, "a");
            let now = value(&rt, "a");
            assert!(now.is_char_boundary(anchor) && now.is_char_boundary(caret));
        }
    }
}

#[test]
fn a_partial_redraw_after_any_edit_matches_a_full_redraw() {
    for scale in [1.0, 1.5] {
        let mut rt = form(
            vec![
                spec("a", "hello world", &[]),
                spec("p", "secret", &[("type", "password")]),
            ],
            SystemText::new(),
        );
        let (w, h) = ((400.0 * scale) as usize, (300.0 * scale) as usize);
        let mut canvas = Canvas::new(w, h, scale, Rgba::WHITE);
        let mut check = |rt: &mut Rt<SystemText>, step: &str| {
            rt.view_mut().draw(&mut canvas);
            let mut whole = Canvas::new(w, h, scale, Rgba::WHITE);
            whole.draw(&rt.view().frame().expect("frame").display_list);
            let (mut a, mut b) = (Vec::new(), Vec::new());
            canvas.write_argb8888(&mut a);
            whole.write_argb8888(&mut b);
            assert!(a == b, "{step} at {scale}");
        };
        check(&mut rt, "first");
        focus(&mut rt, "a");
        check(&mut rt, "focus");
        press(&mut rt, Key::End, none());
        typed(&mut rt, "!");
        check(&mut rt, "type");
        press(&mut rt, Key::Home, shift());
        check(&mut rt, "select");
        press(&mut rt, Key::Left, none());
        check(&mut rt, "collapse");
        let c = content(&rt, "a");
        click_at(&mut rt, c.x + 30.0, c.y + 10.0);
        check(&mut rt, "click");
        typed(&mut rt, &"long ".repeat(10));
        check(&mut rt, "scroll");
        press(&mut rt, Key::Char('a'), ctrl());
        typed(&mut rt, "x");
        check(&mut rt, "replace");
        focus(&mut rt, "p");
        typed(&mut rt, "zz");
        check(&mut rt, "password");
        ev(&mut rt, Event::Focus(false));
        check(&mut rt, "blur");
    }
}

#[test]
fn tab_into_a_field_selects_its_value_and_a_click_does_not() {
    let mut rt = form(
        vec![spec("a", "one", &[]), spec("b", "two words", &[])],
        FixedAdvance,
    );
    focus(&mut rt, "a");
    press(&mut rt, Key::Tab, none());
    assert_eq!(rt.view().focused(), Some(node(&rt, "b")));
    assert_eq!(sel(&rt, "b"), (0, 9));
    press(&mut rt, Key::Tab, shift());
    assert_eq!(sel(&rt, "a"), (0, 3));
    let b = content(&rt, "b");
    click_at(&mut rt, b.x + 9.0, b.y + 10.0);
    assert_eq!(sel(&rt, "b"), (1, 1));
}

#[test]
fn a_value_the_app_changes_keeps_the_caret_where_the_edit_put_it() {
    let mut rt = form(
        vec![
            spec("u", "", &[("data-upper", "")]),
            spec("d", "12", &[("data-digits", "")]),
        ],
        FixedAdvance,
    );
    focus(&mut rt, "u");
    typed(&mut rt, "abc");
    assert_eq!((value(&rt, "u").as_str(), sel(&rt, "u")), ("ABC", (3, 3)));
    press(&mut rt, Key::Left, none());
    typed(&mut rt, "x");
    assert_eq!((value(&rt, "u").as_str(), sel(&rt, "u")), ("ABXC", (3, 3)));
    focus(&mut rt, "d");
    press(&mut rt, Key::Left, none());
    typed(&mut rt, "a");
    assert_eq!((value(&rt, "d").as_str(), sel(&rt, "d")), ("12", (1, 1)));
    typed(&mut rt, "9");
    assert_eq!((value(&rt, "d").as_str(), sel(&rt, "d")), ("192", (2, 2)));
    press(&mut rt, Key::End, none());
    typed(&mut rt, " 3");
    assert_eq!((value(&rt, "d").as_str(), sel(&rt, "d")), ("1923", (4, 4)));
}

#[test]
fn a_long_right_to_left_value_scrolls_to_keep_the_caret_inside() {
    let rtl = "\u{5e9}\u{5dc}\u{5d5}\u{5dd} ".repeat(10);
    let mixed = format!("abc {}", rtl);
    for v in [rtl, mixed] {
        let mut rt = form(vec![spec("a", &v, &[])], SystemText::new());
        let c = content(&rt, "a");
        focus(&mut rt, "a");
        for k in [Key::Home, Key::End, Key::Home] {
            press(&mut rt, k.clone(), none());
            let caret = carets(&items(&rt))[0].0;
            assert!(
                caret.x >= c.x - 0.01 && caret.x <= c.x + c.width - 1.0 + 0.01,
                "{k:?} {} in {c:?}",
                caret.x
            );
        }
    }
}

#[test]
fn field_state_and_edits_leave_the_text_out_of_debug_output() {
    let mut rt = form(
        vec![spec("p", "hunter2", &[("type", "password")])],
        FixedAdvance,
    );
    focus(&mut rt, "p");
    let dump = format!("{:?}", rt.view().field(node(&rt, "p")));
    assert!(!dump.contains("hunter") && dump.contains("Field"), "{dump}");
    let edit = latticeui::field::Edit::Insert("hunter2".into());
    assert!(!format!("{edit:?}").contains("hunter"));
}
