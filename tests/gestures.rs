use latticeui::accesskit as ak;
use latticeui::{
    css::sheet::{MediaEnv, Stylesheet},
    layout::FixedAdvance,
    platform::*,
    style::cascade::Stylist,
    ui::*,
};
#[test]
fn show_context_converts() {
    assert!(
        access_request(ak::ActionRequest {
            action: ak::Action::ShowContextMenu,
            target_node: ak::NodeId(1),
            target_tree: ak::TreeId::ROOT,
            data: None
        })
        .is_some()
    );
}
#[derive(Default)]
struct Demo {
    pan: Option<&'static str>,
    clicks: usize,
    requests: Vec<latticeui::view::ContextRequest>,
}
impl Program for Demo {
    type Msg = Option<latticeui::view::ContextRequest>;
    fn view(&self) -> El<Self::Msg> {
        let button = el("button")
            .on_context(Some)
            .on_click(None)
            .child(el("span").text("Nested"));
        if let Some(action) = self.pan {
            el("section")
                .style(&format!(
                    "width:180px;height:60px;overflow:auto;touch-action:{action}"
                ))
                .child(button)
                .child(el("div").style("height:400px"))
        } else {
            button
        }
    }
    fn update(&mut self, msg: Self::Msg, _: &mut Context<Self::Msg>) {
        if let Some(r) = msg {
            self.requests.push(r);
        } else {
            self.clicks += 1
        }
    }
}
fn setup() -> Runtime<Demo, FixedAdvance> {
    build(Demo::default())
}
fn build(program: Demo) -> Runtime<Demo, FixedAdvance> {
    let mut s = Stylist::new(MediaEnv {
        width: 320.,
        height: 240.,
        ..Default::default()
    });
    s.add_stylesheet(Stylesheet::parse(
        "button{width:128px;height:40px}span{display:block;width:60px;height:32px}",
    ));
    let mut rt = Runtime::new(program, s, FixedAdvance);
    rt.view_mut().update().unwrap();
    rt.dispatch(&Event::PointerMoved { x: 12., y: 18. });
    rt
}
fn button(button: Button, pressed: bool) -> Event {
    Event::PointerButton { button, pressed }
}
#[test]
fn away_and_back_cancels() {
    let mut rt = setup();
    for e in [
        button(Button::Left, true),
        Event::PointerMoved { x: 210., y: 18. },
        Event::PointerMoved { x: 12., y: 18. },
        button(Button::Left, false),
    ] {
        rt.dispatch(&e);
    }
    assert_eq!(rt.program.clicks, 0);
}
#[test]
fn a_press_counts_the_places_the_pointer_passed_over() {
    for (x, counted) in [(210., 0), (16., 1)] {
        let mut rt = setup();
        for side in [Button::Left, Button::Right] {
            for e in [
                button(side, true),
                Event::PointerPassed { x, y: 18. },
                Event::PointerMoved { x: 12., y: 18. },
                button(side, false),
            ] {
                rt.dispatch(&e);
            }
        }
        assert_eq!(rt.program.clicks, counted, "over {x}");
        assert_eq!(rt.program.requests.len(), counted, "over {x}");
    }
}
#[test]
fn chord_cancels() {
    let mut rt = setup();
    for e in [
        button(Button::Left, true),
        button(Button::Right, true),
        button(Button::Left, false),
        button(Button::Right, false),
    ] {
        rt.dispatch(&e);
    }
    assert_eq!(rt.program.clicks, 0);
}
use latticeui::view::{ContextSource, HOLD_DELAY, TOUCH_SLOP};
use std::time::Duration;
fn down() -> Event {
    Event::TouchDown {
        id: 4,
        x: 12.,
        y: 18.,
    }
}
fn up() -> Event {
    Event::TouchUp { id: 4 }
}
fn key(key: Key, repeat: bool) -> Event {
    let shift = key == Key::F10;
    Event::Key(KeyEvent {
        key,
        modifiers: Modifiers {
            shift,
            ..Default::default()
        },
        repeat,
        pressed: true,
        text: None,
    })
}
#[test]
fn one_request_per_invocation() {
    let mut rt = setup();
    let tree = rt.accessibility("Fixture", true);
    let actions = tree
        .nodes
        .iter()
        .filter(|(_, n)| n.supports_action(ak::Action::ShowContextMenu))
        .collect::<Vec<_>>();
    assert_eq!(actions.len(), 1);
    let target = actions[0].0.0;
    let node = rt.view().doc.children(0)[0];
    rt.view_mut().focus(Some(node), true);
    for k in [Key::Menu, Key::F10] {
        rt.dispatch(&key(k.clone(), false));
        rt.dispatch(&key(k, true));
    }
    rt.dispatch(&Event::Access(AccessRequest {
        target,
        action: AccessAction::ShowContextMenu,
    }));
    for pressed in [true, false] {
        rt.dispatch(&button(Button::Right, pressed));
    }
    rt.dispatch(&down());
    rt.advance(HOLD_DELAY);
    rt.dispatch(&up());
    assert_eq!(
        rt.program
            .requests
            .iter()
            .map(|r| r.source)
            .collect::<Vec<_>>(),
        [
            ContextSource::Keyboard,
            ContextSource::Keyboard,
            ContextSource::Accessibility,
            ContextSource::Pointer,
            ContextSource::Hold
        ]
    );
    for (i, r) in rt.program.requests.iter().enumerate() {
        assert_eq!(r.target.id(), node);
        assert_eq!((r.x, r.y), if i < 3 { (64., 20.) } else { (12., 18.) });
    }
    assert_eq!(rt.program.clicks, 0);
}
#[test]
fn time_and_distance_boundaries() {
    for ms in [499, 500, 501] {
        for dx in [TOUCH_SLOP - 0.01, TOUCH_SLOP, TOUCH_SLOP + 0.01] {
            let mut rt = setup();
            rt.dispatch(&down());
            assert_eq!(rt.task_deadline(), Some(rt.view().origin() + HOLD_DELAY));
            rt.dispatch(&Event::TouchMoved {
                id: 4,
                x: 12. + dx,
                y: 18.,
            });
            rt.dispatch(&Event::TouchMoved {
                id: 4,
                x: 12.,
                y: 18.,
            });
            rt.advance(Duration::from_millis(ms));
            rt.dispatch(&up());
            rt.advance(HOLD_DELAY);
            assert_eq!(
                rt.program.requests.len(),
                usize::from(dx <= TOUCH_SLOP && ms >= 500)
            );
            assert_eq!(rt.program.clicks, usize::from(dx <= TOUCH_SLOP && ms < 500));
            assert!(rt.task_deadline().is_none());
        }
    }
}
#[test]
fn interruption_and_replacement() {
    for event in [
        Event::TouchCancel,
        Event::TouchDown {
            id: 6,
            x: 14.,
            y: 20.,
        },
        Event::TouchMoved {
            id: 4,
            x: f32::NAN,
            y: 18.,
        },
        Event::PointerLeft,
        Event::Focus(false),
        Event::Resized {
            width: 300.,
            height: 240.,
            scale: 1.,
        },
        Event::Scroll { dx: 0., dy: 20. },
    ] {
        let mut rt = setup();
        rt.dispatch(&down());
        rt.dispatch(&event);
        rt.advance(HOLD_DELAY);
        rt.dispatch(&up());
        rt.dispatch(&Event::TouchUp { id: 6 });
        assert_eq!(rt.program.clicks + rt.program.requests.len(), 0);
        assert!(rt.task_deadline().is_none());
    }
    let mut rt = setup();
    rt.dispatch(&down());
    rt.view_mut().doc = setup().view().doc.clone();
    rt.advance(HOLD_DELAY);
    rt.dispatch(&up());
    assert_eq!(rt.program.clicks + rt.program.requests.len(), 0);
}
#[test]
fn malformed_foreign_and_retired_targets() {
    let mut rt = setup();
    let tree = rt.accessibility("test", true);
    let target = tree
        .nodes
        .iter()
        .find(|(_, n)| n.supports_action(ak::Action::ShowContextMenu))
        .unwrap()
        .0;
    let req = |target| {
        Event::Access(AccessRequest {
            target,
            action: AccessAction::ShowContextMenu,
        })
    };
    rt.dispatch(&req(u64::MAX));
    assert!(
        access_request(ak::ActionRequest {
            action: ak::Action::ShowContextMenu,
            target_tree: ak::TreeId::ROOT,
            target_node: target,
            data: Some(ak::ActionData::NumericValue(1.))
        })
        .is_none()
    );
    let n = rt.view().doc.children(0)[0];
    rt.view_mut().doc.set_attr(n, "disabled", Some(""));
    rt.dispatch(&req(target.0));
    rt.view_mut().doc.set_attr(n, "disabled", None);
    rt.view_mut().doc.set_inline_style(n, Some("display:none"));
    rt.dispatch(&req(target.0));
    rt.view_mut().doc.remove(n).unwrap();
    rt.dispatch(&req(target.0));
    assert!(rt.program.requests.is_empty());
}
#[test]
fn touch_selection_releases_before_next_mouse_click() {
    let mut rt = setup();
    let doc = &mut rt.view_mut().doc;
    doc.append(
        doc.root(),
        latticeui::dom::Element::new("input")
            .style("position:fixed;top:80px;left:0;width:170px;height:40px"),
    );
    rt.dispatch(&Event::TouchDown {
        id: 4,
        x: 20.,
        y: 100.,
    });
    rt.dispatch(&Event::TouchMoved {
        id: 4,
        x: 100.,
        y: 100.,
    });
    rt.dispatch(&up());
    rt.dispatch(&Event::PointerMoved { x: 12., y: 18. });
    rt.dispatch(&button(Button::Left, true));
    rt.dispatch(&button(Button::Left, false));
    assert_eq!(rt.program.clicks, 1);
}

#[test]
fn panning_respects_touch_action_and_consumes_the_tap() {
    for (action, scrolls) in [("pan-y", true), ("none", false), ("pan-x", false)] {
        let mut rt = build(Demo {
            pan: Some(action),
            ..Default::default()
        });
        let n = rt.view().doc.children(0)[0];
        rt.dispatch(&down());
        assert!(rt.task_deadline().is_some());
        assert!(
            rt.view()
                .frame()
                .unwrap()
                .layout
                .scrollers
                .iter()
                .any(|sc| sc.node == n)
        );
        rt.dispatch(&Event::TouchMoved {
            id: 4,
            x: 12.,
            y: 1.,
        });
        assert!(rt.task_deadline().is_none());
        rt.advance(HOLD_DELAY);
        rt.dispatch(&up());
        assert_eq!(rt.view().scroll_offset(n).1 > 0., scrolls, "{action}");
        assert_eq!(rt.program.requests.len() + rt.program.clicks, 0);
    }
}
