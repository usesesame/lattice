use latticeui::{
    accesskit as ak,
    css::sheet::{MediaEnv, Stylesheet},
    layout::FixedAdvance,
    platform::*,
    style::cascade::Stylist,
    ui::*,
};
use std::time::Duration;

#[derive(Clone, Debug)]
enum Msg {
    Pick(PickerEvent),
    Disable,
    Replace,
    Other,
}
struct Form {
    picker: Picker<usize>,
    value: usize,
    changes: usize,
    other: usize,
    last: Option<PickerEvent>,
}
fn choices(count: usize) -> Picker<usize> {
    Picker::new(
        "city",
        "City",
        (0..count).map(|i| {
            let name = match i {
                0 => "Aarhus".into(),
                1 => "Berlin".into(),
                2 => "Athens".into(),
                3 => "Oslo".into(),
                4 => "Ålesund".into(),
                5 => "Tokyo".into(),
                6 => "Austin".into(),
                _ => format!("Place {i}"),
            };
            Choice::new(i, name).disabled(i == 1)
        }),
    )
}
impl Program for Form {
    type Msg = Msg;
    fn view(&self) -> El<Msg> {
        let p = self.picker.view(Some(&self.value), Msg::Pick);
        el("main")
            .child(p.trigger)
            .child(el("button").id("next").text("Next").on_click(Msg::Other))
            .children(p.popup)
    }
    fn update(&mut self, msg: Msg, cx: &mut Context<Msg>) {
        match msg {
            Msg::Pick(e) => {
                self.last = Some(e.clone());
                if let Some(v) = self.picker.update(e, cx) {
                    self.value = v;
                    self.changes += 1;
                }
            }
            Msg::Disable => self.picker.set_disabled(true),
            Msg::Replace => self.picker = choices(3),
            Msg::Other => self.other += 1,
        }
    }
}
type Rt = Runtime<Form, FixedAdvance>;
fn start(count: usize, value: usize) -> Rt {
    let mut css = Stylist::new(MediaEnv {
        width: 360.,
        height: 360.,
        ..Default::default()
    });
    css.add_stylesheet(Stylesheet::parse("main,div,button,span{display:block;margin:0;padding:0;border:0}button{width:152px;height:32px} #next{position:fixed;right:0;top:0} #city-list{width:152px;height:128px;background:white}"));
    let mut rt = Runtime::new(
        Form {
            picker: choices(count),
            value,
            changes: 0,
            other: 0,
            last: None,
        },
        css,
        FixedAdvance,
    );
    rt.view_mut().update().unwrap();
    rt
}
fn id(rt: &Rt, name: &str) -> usize {
    let d = &rt.view().doc;
    d.descendants(d.root())
        .into_iter()
        .find(|&n| d.element(n).is_some_and(|e| e.id.as_deref() == Some(name)))
        .unwrap()
}
fn focus(rt: &Rt, name: &str) {
    assert_eq!(rt.view().focused(), Some(id(rt, name)), "{name}")
}
fn send(rt: &mut Rt, m: Msg) {
    rt.sender().send(m).unwrap();
    rt.advance(Duration::ZERO);
    rt.view_mut().update().unwrap();
}
fn event(rt: &mut Rt, e: Event) {
    rt.dispatch(&e);
    rt.view_mut().update().unwrap();
}
fn key(rt: &mut Rt, key: Key) {
    event(
        rt,
        Event::Key(KeyEvent {
            key,
            modifiers: Default::default(),
            pressed: true,
            text: None,
            repeat: false,
        }),
    )
}
fn point(rt: &mut Rt, x: f32, y: f32) {
    event(rt, Event::PointerMoved { x, y })
}
fn button(rt: &mut Rt, pressed: bool) {
    event(
        rt,
        Event::PointerButton {
            button: Button::Left,
            pressed,
        },
    )
}
fn click(rt: &mut Rt, name: &str) {
    let r = rt.view().visible_bounds(id(rt, name)).unwrap();
    point(rt, r.x + 10., r.y + 10.);
    button(rt, true);
    button(rt, false)
}
fn open(rt: &mut Rt) {
    key(rt, Key::Tab);
    focus(rt, "city");
    key(rt, Key::Down);
    assert!(rt.program.picker.is_open());
}
fn row(rt: &Rt, i: usize) {
    focus(rt, &format!("city-option-{i}"))
}
#[test]
fn keyboard_explores_before_committing_once() {
    let mut rt = start(7, 2);
    open(&mut rt);
    row(&rt, 2);
    key(&mut rt, Key::Up);
    row(&rt, 0);
    key(&mut rt, Key::Up);
    row(&rt, 6);
    key(&mut rt, Key::Down);
    row(&rt, 0);
    key(&mut rt, Key::Down);
    row(&rt, 2);
    key(&mut rt, Key::End);
    row(&rt, 6);
    key(&mut rt, Key::Home);
    row(&rt, 0);
    assert_eq!(rt.program.value, 2);
    assert_eq!(rt.program.changes, 0);
    key(&mut rt, Key::Space);
    focus(&rt, "city");
    assert_eq!((rt.program.value, rt.program.changes), (0, 1));
    key(&mut rt, Key::Enter);
    row(&rt, 0);
    key(&mut rt, Key::Tab);
    focus(&rt, "next");
    assert_eq!(rt.program.changes, 1);
}
#[test]
fn prefix_cycles_expires_and_resets_on_reopen() {
    let mut rt = start(7, 3);
    open(&mut rt);
    key(&mut rt, Key::Char('a'));
    row(&rt, 6);
    key(&mut rt, Key::Char('t'));
    row(&rt, 2);
    key(&mut rt, Key::Char('h'));
    row(&rt, 2);
    rt.advance(Duration::from_secs(2));
    key(&mut rt, Key::Char('t'));
    row(&rt, 5);
    key(&mut rt, Key::Char('Å'));
    row(&rt, 4);
    key(&mut rt, Key::Char('a'));
    row(&rt, 6);
    key(&mut rt, Key::Char('a'));
    row(&rt, 0);
    key(&mut rt, Key::Escape);
    focus(&rt, "city");
    key(&mut rt, Key::Up);
    row(&rt, 3);
    key(&mut rt, Key::Char('t'));
    row(&rt, 5);
}
#[test]
fn page_navigation_reveals_focus_in_a_long_list() {
    let mut rt = start(100, 82);
    open(&mut rt);
    row(&rt, 82);
    for (key, n) in [
        (Key::PageDown, 86),
        (Key::PageUp, 82),
        (Key::End, 99),
        (Key::PageDown, 99),
        (Key::Home, 0),
        (Key::PageUp, 0),
    ] {
        self::key(&mut rt, key);
        row(&rt, n);
        let r = rt
            .view()
            .visible_bounds(rt.view().focused().unwrap())
            .unwrap();
        let port = rt.view().visible_bounds(id(&rt, "city-list")).unwrap();
        assert!(
            r.y >= port.y && r.y + r.height <= port.y + port.height && r.height >= 32.,
            "{r:?} {port:?}"
        );
    }
}
#[test]
fn pointer_dismissal_and_blur_do_not_commit_or_click_through() {
    let mut rt = start(4, 1);
    click(&mut rt, "city");
    row(&rt, 0);
    click(&mut rt, "next");
    assert!(!rt.program.picker.is_open());
    assert_eq!(rt.program.other, 0);
    click(&mut rt, "city");
    event(&mut rt, Event::Focus(false));
    assert!(!rt.program.picker.is_open());
    event(&mut rt, Event::Focus(true));
    click(&mut rt, "city");
    click(&mut rt, "city-option-2");
    assert_eq!((rt.program.value, rt.program.changes), (2, 1));
    focus(&rt, "city");
}
#[test]
fn empty_and_disabled_pickers_are_inert() {
    let mut rt = start(0, 0);
    key(&mut rt, Key::Tab);
    focus(&rt, "next");
    click(&mut rt, "city");
    assert!(!rt.program.picker.is_open());
    let mut rt = start(4, 0);
    open(&mut rt);
    send(&mut rt, Msg::Disable);
    click(&mut rt, "city");
    assert!(!rt.program.picker.is_open());
    assert_eq!(rt.program.changes, 0);
}
#[test]
fn replay_cannot_open_or_commit_again_or_cross_replacement() {
    let mut rt = start(7, 0);
    open(&mut rt);
    let opening = rt.program.last.clone().unwrap();
    key(&mut rt, Key::Down);
    key(&mut rt, Key::Enter);
    let choice = rt.program.last.clone().unwrap();
    send(&mut rt, Msg::Pick(opening));
    assert!(!rt.program.picker.is_open());
    key(&mut rt, Key::Space);
    row(&rt, 2);
    send(&mut rt, Msg::Pick(choice.clone()));
    assert!(rt.program.picker.is_open());
    send(&mut rt, Msg::Replace);
    click(&mut rt, "city");
    send(&mut rt, Msg::Pick(choice));
    assert!(rt.program.picker.is_open());
    assert_eq!(rt.program.changes, 1);
}
fn activate(rt: &mut Rt, n: ak::NodeId) {
    let req = access_request(ak::ActionRequest {
        target_tree: ak::TreeId::ROOT,
        target_node: n,
        action: ak::Action::Click,
        data: None,
    })
    .unwrap();
    event(rt, Event::Access(req))
}
#[test]
fn accesskit_links_the_list_and_rejects_disabled_background_and_retired_targets() {
    let mut rt = start(4, 2);
    let tree = rt.accessibility("Settings", true);
    let (trigger, node) = tree
        .nodes
        .iter()
        .find(|(_, n)| n.role() == ak::Role::ComboBox)
        .unwrap();
    assert_eq!(node.label(), Some("City"));
    assert_eq!(node.value(), Some("Athens"));
    assert_eq!(node.description(), Some("Athens"));
    assert_eq!(node.is_expanded(), Some(false));
    assert_eq!(node.has_popup(), Some(ak::HasPopup::Listbox));
    assert!(node.controls().is_empty());
    let next = tree
        .nodes
        .iter()
        .find(|(_, n)| n.label() == Some("Next"))
        .unwrap()
        .0;
    activate(&mut rt, *trigger);
    row(&rt, 2);
    let tree = rt.accessibility("Settings", true);
    let get = |label| {
        tree.nodes
            .iter()
            .find(|(_, n)| n.label() == Some(label))
            .unwrap()
    };
    let list = tree
        .nodes
        .iter()
        .find(|(_, n)| n.role() == ak::Role::ListBox)
        .unwrap()
        .0;
    let expanded = tree.nodes.iter().find(|(id, _)| id == trigger).unwrap();
    assert_eq!(expanded.1.is_expanded(), Some(true));
    assert_eq!(expanded.1.controls(), &[list]);
    assert_eq!(get("Athens").1.is_selected(), Some(true));
    assert_eq!(get("Berlin").1.role(), ak::Role::ListBoxOption);
    assert!(get("Berlin").1.is_disabled());
    activate(&mut rt, get("Berlin").0);
    activate(&mut rt, next);
    assert_eq!((rt.program.changes, rt.program.other), (0, 0));
    let old = get("Aarhus").0;
    key(&mut rt, Key::Escape);
    key(&mut rt, Key::Enter);
    activate(&mut rt, old);
    assert_eq!(rt.program.changes, 0);
    assert!(rt.program.picker.is_open());
    let tree = rt.accessibility("Settings", true);
    activate(
        &mut rt,
        tree.nodes
            .iter()
            .find(|(_, n)| n.label() == Some("Oslo"))
            .unwrap()
            .0,
    );
    assert_eq!((rt.program.changes, rt.program.value), (1, 3));
    let tree = rt.accessibility("Settings", true);
    let closed = tree.nodes.iter().find(|(id, _)| id == trigger).unwrap();
    assert_eq!(closed.1.description(), Some("Oslo"));
}

#[test]
fn long_list_keeps_trigger_clear_and_reveals_focus_after_resize() {
    let mut rt = start(60, 0);
    rt.view_mut().stylist.add_stylesheet(Stylesheet::parse(
        "#city-list{height:auto}#city{margin-top:100px}",
    ));
    rt.view_mut().update().unwrap();
    open(&mut rt);
    key(&mut rt, Key::End);
    for height in [360., 240., 480.] {
        event(
            &mut rt,
            Event::Resized {
                width: 320.,
                height,
                scale: 1.25,
            },
        );
        let trigger = rt.view().visible_bounds(id(&rt, "city")).unwrap();
        let popup = rt.view().visible_bounds(id(&rt, "city-list")).unwrap();
        assert!(
            popup.y + popup.height <= trigger.y || popup.y >= trigger.y + trigger.height,
            "{trigger:?} {popup:?}"
        );
        row(&rt, 59);
        let r = rt
            .view()
            .visible_bounds(rt.view().focused().unwrap())
            .unwrap();
        assert!(
            r.height >= 32. && r.y >= popup.y && r.y + 32. <= popup.y + popup.height,
            "{r:?} {popup:?}"
        );
    }
}

#[test]
fn touch_cancel_and_reverse_tab_leave_value_unchanged() {
    let mut rt = start(8, 0);
    let touch = |rt: &mut Rt, name: &str| {
        let r = rt.view().visible_bounds(id(rt, name)).unwrap();
        event(
            rt,
            Event::TouchDown {
                id: 1,
                x: r.x + 6.,
                y: r.y + 6.,
            },
        );
    };
    touch(&mut rt, "city");
    event(&mut rt, Event::TouchUp { id: 1 });
    row(&rt, 0);
    touch(&mut rt, "city-option-2");
    event(&mut rt, Event::TouchCancel);
    event(&mut rt, Event::TouchUp { id: 1 });
    assert_eq!(rt.program.changes, 0);
    event(
        &mut rt,
        Event::Key(KeyEvent {
            key: Key::Tab,
            modifiers: Modifiers {
                shift: true,
                ..Default::default()
            },
            pressed: true,
            text: None,
            repeat: false,
        }),
    );
    focus(&rt, "next");
    assert!(!rt.program.picker.is_open());
    touch(&mut rt, "city");
    event(&mut rt, Event::TouchUp { id: 1 });
    touch(&mut rt, "city-option-2");
    event(&mut rt, Event::TouchUp { id: 1 });
    assert_eq!((rt.program.value, rt.program.changes), (2, 1));
}

#[test]
fn replacing_choices_retires_accessibility_and_mid_press_targets() {
    let mut rt = start(7, 0);
    let tree = rt.accessibility("Settings", true);
    let trigger = tree
        .nodes
        .iter()
        .find(|(_, n)| n.role() == ak::Role::ComboBox)
        .unwrap()
        .0;
    click(&mut rt, "city");
    let r = rt.view().visible_bounds(id(&rt, "city-option-2")).unwrap();
    point(&mut rt, r.x + 10., r.y + 10.);
    button(&mut rt, true);
    send(&mut rt, Msg::Replace);
    button(&mut rt, false);
    assert_eq!(rt.program.changes, 0);
    rt.accessibility("Settings", true);
    activate(&mut rt, trigger);
    assert!(!rt.program.picker.is_open());
    click(&mut rt, "city");
    row(&rt, 0);
}
