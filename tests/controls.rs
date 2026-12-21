use latticeui::{
    accesskit as ak,
    css::sheet::{MediaEnv, Stylesheet},
    layout::FixedAdvance,
    platform::*,
    style::cascade::Stylist,
    ui::*,
};
use std::time::Duration;

#[derive(Clone)]
enum Msg {
    Number(String),
    Choose(usize),
    Flip,
    Parent,
    Disable,
    Replace,
    Cover,
}
#[derive(Default)]
struct Form {
    number: Option<String>,
    selected: usize,
    checked: bool,
    disabled: bool,
    replacement: bool,
    modal: bool,
    updates: usize,
    leaked: usize,
}
impl Program for Form {
    type Msg = Msg;
    fn view(&self) -> El<Msg> {
        let radio = |i: usize| {
            el("input")
                .id(&format!("r{i}"))
                .attr("type", "radio")
                .attr("name", "layout")
                .attr_if("checked", "", self.selected == i)
                .attr_if("disabled", "", i == 1)
                .on_click(Msg::Choose(i))
        };
        el("main")
            .id("content")
            .child(
                el("div").on_click(Msg::Parent).child(
                    el("input")
                        .key(self.replacement)
                        .id("size")
                        .attr("type", "range")
                        .attr("min", "-1")
                        .attr("max", "1")
                        .attr("step", "0.25")
                        .attr("value", self.number.as_deref().unwrap_or("0"))
                        .attr_if("disabled", "", self.disabled)
                        .on_input(Msg::Number),
                ),
            )
            .child(
                el("form")
                    .attr("role", "radiogroup")
                    .attr("aria-label", "Layout")
                    .child(radio(0))
                    .child(radio(1))
                    .child(radio(2)),
            )
            .child(el("form").child(radio(3)))
            .child(
                el("label")
                    .id("wrap")
                    .child(
                        el("input")
                            .key(self.replacement)
                            .id("toggle")
                            .checkbox(self.checked, false)
                            .attr("role", "switch")
                            .attr_if("disabled", "", self.disabled)
                            .on_click(Msg::Flip),
                    )
                    .child(el("span").id("labeltext").text("Auto refresh")),
            )
            .child(
                el("label")
                    .id("linked")
                    .attr("for", "toggle")
                    .text("Refresh"),
            )
            .child(
                el("label")
                    .id("blocked")
                    .attr("for", "toggle")
                    .child(el("button").id("nested").on_click(Msg::Parent).text("Help")),
            )
            .child(
                el("input")
                    .id("password")
                    .attr("type", "password")
                    .on_secret_input(|_| Msg::Parent),
            )
            .children(self.modal.then(|| {
                el("section")
                    .key("dialog")
                    .modal("title", "ok", "size", Msg::Cover)
                    .child(el("h2").id("title").text("Dialog"))
                    .child(el("button").id("ok").text("Continue"))
                    .child(
                        el("label")
                            .id("outside")
                            .attr("for", "toggle")
                            .text("Outside"),
                    )
            }))
    }
    fn update(&mut self, msg: Msg, _: &mut Context<Msg>) {
        match msg {
            Msg::Number(n) => {
                self.number = Some(n);
                self.updates += 1
            }
            Msg::Choose(i) => {
                self.selected = i;
                self.updates += 1
            }
            Msg::Flip => {
                self.checked = !self.checked;
                self.updates += 1
            }
            Msg::Parent => self.leaked += 1,
            Msg::Disable => self.disabled = !self.disabled,
            Msg::Replace => self.replacement = !self.replacement,
            Msg::Cover => self.modal = !self.modal,
        }
    }
}
type Rt = Runtime<Form, FixedAdvance>;
fn start() -> Rt {
    let mut css = Stylist::new(MediaEnv {
        width: 450.,
        height: 640.,
        ..Default::default()
    });
    css.add_stylesheet(Stylesheet::parse("main,form,div,label,input,button,span{display:block;margin:0;padding:0;border:0}
        input{width:24px;height:24px;accent-color:red} #size{width:216px;height:32px;transform:translateX(24px)}
        #toggle{width:44px} label,span,button{width:200px;min-height:28px}
        section{position:fixed;inset:0;background:white}"));
    let mut rt = Runtime::new(Form::default(), css, FixedAdvance);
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
    let n = id(rt, name);
    let r = rt.view().frame().unwrap().layout.get(n).unwrap().border_box;
    point(rt, r.x + 10., r.y + 10.);
    button(rt, true);
    button(rt, false)
}
fn value(rt: &Rt) -> f64 {
    rt.program.number.as_deref().unwrap_or("0").parse().unwrap()
}

#[test]
fn keyboard_steps_and_clamps_without_double_dispatch() {
    let mut rt = start();
    key(&mut rt, Key::Tab);
    focus(&rt, "size");
    key(&mut rt, Key::Right);
    assert_eq!(value(&rt), 0.25);
    key(&mut rt, Key::Down);
    assert_eq!(value(&rt), 0.);
    key(&mut rt, Key::Home);
    assert_eq!(value(&rt), -1.);
    key(&mut rt, Key::Left);
    assert_eq!(rt.program.updates, 3);
    key(&mut rt, Key::End);
    assert_eq!(value(&rt), 1.);
    key(&mut rt, Key::PageDown);
    assert!(value(&rt) < 1.);
    assert_eq!(rt.program.leaked, 0)
}

#[test]
fn transformed_pointer_drag_tracks_the_thumb_outside_without_parent_click() {
    let mut rt = start();
    point(&mut rt, 82., 16.);
    button(&mut rt, true);
    assert_eq!(value(&rt), -0.5);
    point(&mut rt, 182., 70.);
    assert_eq!(value(&rt), 0.5);
    point(&mut rt, 390., 140.);
    button(&mut rt, false);
    assert_eq!(value(&rt), 1.);
    point(&mut rt, 35., 16.);
    assert_eq!(value(&rt), 1.);
    assert_eq!(rt.program.leaked, 0);
}

#[test]
fn touch_drag_and_tap_cancel_on_conflict() {
    let mut rt = start();
    event(
        &mut rt,
        Event::TouchDown {
            id: 1,
            x: 32.,
            y: 16.,
        },
    );
    event(&mut rt, Event::TouchUp { id: 1 });
    assert_eq!(value(&rt), -1.);
    event(
        &mut rt,
        Event::TouchDown {
            id: 2,
            x: 32.,
            y: 16.,
        },
    );
    event(
        &mut rt,
        Event::TouchMoved {
            id: 2,
            x: 182.,
            y: 16.,
        },
    );
    assert_eq!(value(&rt), 0.5);
    event(
        &mut rt,
        Event::TouchDown {
            id: 3,
            x: 45.,
            y: 16.,
        },
    );
    event(
        &mut rt,
        Event::TouchMoved {
            id: 2,
            x: 228.,
            y: 16.,
        },
    );
    event(&mut rt, Event::TouchUp { id: 2 });
    assert_eq!(value(&rt), 0.5);
    assert_eq!(rt.program.leaked, 0)
}

#[test]
fn capture_stops_at_retirement_disable_modal_focus_change_and_resize() {
    for stop in 0..5 {
        let mut rt = start();
        point(&mut rt, 32., 16.);
        button(&mut rt, true);
        assert_eq!(value(&rt), -1.);
        match stop {
            0 => send(&mut rt, Msg::Replace),
            1 => send(&mut rt, Msg::Disable),
            2 => send(&mut rt, Msg::Cover),
            3 => event(&mut rt, Event::Focus(false)),
            _ => event(
                &mut rt,
                Event::Resized {
                    width: 430.,
                    height: 620.,
                    scale: 1.25,
                },
            ),
        }
        point(&mut rt, 232., 16.);
        button(&mut rt, false);
        assert_eq!(value(&rt), -1.);
        assert_eq!(rt.program.leaked, 0)
    }
}

#[test]
fn radio_groups_tab_once_wrap_skip_disabled_and_stop_at_other_forms() {
    let mut rt = start();
    key(&mut rt, Key::Tab);
    key(&mut rt, Key::Tab);
    focus(&rt, "r0");
    key(&mut rt, Key::Right);
    focus(&rt, "r2");
    assert_eq!(rt.program.selected, 2);
    key(&mut rt, Key::Down);
    focus(&rt, "r0");
    assert_eq!(rt.program.selected, 0);
    key(&mut rt, Key::Left);
    focus(&rt, "r2");
    key(&mut rt, Key::Tab);
    focus(&rt, "r3");
    key(&mut rt, Key::Tab);
    focus(&rt, "toggle");
    assert_eq!(rt.program.updates, 3);
}

#[test]
fn explicit_and_wrapping_labels_forward_once_and_respect_boundaries() {
    let mut rt = start();
    click(&mut rt, "labeltext");
    assert!(rt.program.checked);
    focus(&rt, "toggle");
    click(&mut rt, "linked");
    assert!(!rt.program.checked);
    focus(&rt, "toggle");
    click(&mut rt, "nested");
    assert_eq!(rt.program.leaked, 1);
    send(&mut rt, Msg::Disable);
    click(&mut rt, "linked");
    send(&mut rt, Msg::Disable);
    send(&mut rt, Msg::Cover);
    click(&mut rt, "outside");
    assert_eq!(rt.program.updates, 2);
}

fn request(target: u64, action: ak::Action, data: Option<ak::ActionData>) -> Option<AccessRequest> {
    access_request(ak::ActionRequest {
        target_tree: ak::TreeId::ROOT,
        target_node: ak::NodeId(target),
        action,
        data,
    })
}
#[test]
fn accesskit_slider_exposes_bounds_and_rejects_stale_malformed_or_wrong_role_actions() {
    use ak::{Action as A, ActionData as Data};
    let mut rt = start();
    let tree = rt.accessibility("Settings", true);
    let (n, slider) = tree
        .nodes
        .iter()
        .find(|(_, n)| n.role() == ak::Role::Slider)
        .unwrap();
    let n = n.0;
    assert_eq!(slider.numeric_value(), Some(0.));
    assert_eq!(slider.min_numeric_value(), Some(-1.));
    assert_eq!(slider.max_numeric_value(), Some(1.));
    assert_eq!(slider.numeric_value_step(), Some(0.25));
    for action in [A::Increment, A::Decrement, A::SetValue] {
        assert!(slider.supports_action(action))
    }
    let numeric = |v| request(n, A::SetValue, Some(Data::NumericValue(v)));
    assert!(numeric(f64::NAN).is_none() && numeric(f64::INFINITY).is_none());
    assert!(request(n, A::Increment, Some(Data::NumericValue(1.))).is_none());
    event(&mut rt, Event::Access(numeric(0.63).unwrap()));
    assert_eq!(value(&rt), 0.75);
    event(
        &mut rt,
        Event::Access(request(n, A::Decrement, None).unwrap()),
    );
    assert_eq!(value(&rt), 0.5);
    let pw = rt
        .view()
        .doc
        .handle(id(&rt, "password"))
        .unwrap()
        .generation();
    event(
        &mut rt,
        Event::Access(request(pw, A::SetValue, Some(Data::NumericValue(1.))).unwrap()),
    );
    assert_eq!(rt.program.leaked, 0);
    send(&mut rt, Msg::Disable);
    event(
        &mut rt,
        Event::Access(request(n, A::Increment, None).unwrap()),
    );
    send(&mut rt, Msg::Disable);
    send(&mut rt, Msg::Replace);
    event(&mut rt, Event::Access(numeric(-0.25).unwrap()));
    assert_eq!(rt.program.updates, 2);
}

#[test]
fn switch_exposes_and_paints_the_controlled_thumb_on_the_correct_side() {
    use latticeui::{raster::Canvas, style::value::Rgba};
    let mut rt = start();
    let mut c = Canvas::new(450, 640, 1., Rgba::WHITE);
    for expected in [false, true, false] {
        let n = id(&rt, "toggle");
        let target = rt.view().doc.handle(n).unwrap().generation();
        rt.draw(&mut c);
        let b = rt
            .view()
            .frame()
            .unwrap()
            .layout
            .get(n)
            .unwrap()
            .content_box();
        let tree = rt.accessibility("Settings", true);
        let node = &tree.nodes.iter().find(|(i, _)| i.0 == target).unwrap().1;
        assert_eq!(node.role(), ak::Role::Switch);
        assert_eq!(
            node.toggled(),
            Some(if expected {
                ak::Toggled::True
            } else {
                ak::Toggled::False
            })
        );
        let x = b.x as usize;
        let y = b.y as usize + 12;
        assert_eq!(c.pixel(x + 12, y) == [255; 4], !expected);
        assert_eq!(c.pixel(x + 32, y) == [255; 4], expected);
        event(
            &mut rt,
            Event::Access(request(target, ak::Action::Click, None).unwrap()),
        );
    }
}

#[test]
fn disabling_then_reenabling_does_not_restore_drag_authority() {
    let mut rt = start();
    point(&mut rt, 32., 16.);
    button(&mut rt, true);
    send(&mut rt, Msg::Disable);
    send(&mut rt, Msg::Disable);
    point(&mut rt, 232., 16.);
    button(&mut rt, false);
    assert_eq!(value(&rt), -1.);
}

#[test]
fn a_label_cannot_activate_a_replacement_with_the_same_id() {
    let mut rt = start();
    let r = rt
        .view()
        .frame()
        .unwrap()
        .layout
        .get(id(&rt, "linked"))
        .unwrap()
        .border_box;
    point(&mut rt, r.x + 10., r.y + 10.);
    button(&mut rt, true);
    send(&mut rt, Msg::Replace);
    button(&mut rt, false);
    assert!(!rt.program.checked);
}

#[test]
fn thumb_press_preserves_the_grab_offset() {
    let mut rt = start();
    let n = id(&rt, "size");
    rt.view_mut().doc.set_attr(n, "step", Some("0.01"));
    rt.view_mut().update().unwrap();
    point(&mut rt, 138., 16.);
    button(&mut rt, true);
    assert_eq!(rt.program.updates, 0);
    point(&mut rt, 148., 16.);
    button(&mut rt, false);
    assert!((value(&rt) - 0.1).abs() < 1e-8);
}

#[test]
fn vertical_swipes_starting_on_a_range_scroll_the_page() {
    let mut rt = start();
    rt.view_mut()
        .stylist
        .add_stylesheet(Stylesheet::parse("main{height:120px;overflow:auto}"));
    rt.view_mut().update().unwrap();
    event(
        &mut rt,
        Event::TouchDown {
            id: 1,
            x: 32.,
            y: 25.,
        },
    );
    event(
        &mut rt,
        Event::TouchMoved {
            id: 1,
            x: 36.,
            y: 1.,
        },
    );
    event(&mut rt, Event::TouchUp { id: 1 });
    assert_eq!(rt.program.updates, 0);
    assert!(rt.view().scroll_offset(id(&rt, "content")).1 > 0.);
}

#[test]
fn explicit_radio_group_has_an_accessible_name_and_role() {
    let mut rt = start();
    let tree = rt.accessibility("Settings", true);
    assert!(
        tree.nodes
            .iter()
            .any(|(_, n)| n.role() == ak::Role::RadioGroup && n.label() == Some("Layout"))
    );
}

#[test]
fn an_unadvertised_slider_click_cannot_invoke_the_containing_row() {
    let mut rt = start();
    let n = rt.view().doc.handle(id(&rt, "size")).unwrap().generation();
    rt.accessibility("Settings", true);
    event(
        &mut rt,
        Event::Access(request(n, ak::Action::Click, None).unwrap()),
    );
    assert_eq!(rt.program.leaked, 0);
}

#[test]
fn a_readonly_slider_cannot_activate_the_containing_row() {
    let mut rt = start();
    let n = id(&rt, "size");
    rt.view_mut().doc.set_attr(n, "readonly", Some(""));
    point(&mut rt, 32., 16.);
    button(&mut rt, true);
    button(&mut rt, false);
    assert_eq!(rt.program.leaked, 0);
    assert_eq!(rt.program.updates, 0);
}
