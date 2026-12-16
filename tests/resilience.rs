use latticeui::{
    css::sheet::{MediaEnv, Stylesheet},
    layout::FixedAdvance,
    platform::{App, Button, Event, Key, KeyEvent},
    raster::Canvas,
    style::{cascade::Stylist, value::Rgba},
    ui::{Anchor, Context, El, Program, Runtime, el},
    view::{ContextRequest, HOLD_DELAY},
};
use std::time::Duration;

#[derive(Clone, Copy)]
enum Msg {
    Context(usize, ContextRequest),
    Choose(usize),
    Dismiss,
    Remove,
    Reorder,
    Theme,
    Lock,
}
#[derive(Default)]
struct Board {
    rows: Vec<usize>,
    locked: bool,
    dark: bool,
    open: Option<(usize, ContextRequest)>,
    chosen: Vec<usize>,
    opens: usize,
}
impl Program for Board {
    type Msg = Msg;
    fn view(&self) -> El<Msg> {
        if self.locked {
            return el("div").key("locked").id("locked");
        }
        let mut page =
            el("main")
                .key("board")
                .class_if("dark", self.dark)
                .child(el("section").children(self.rows.iter().map(|&id| {
                    el("button")
                        .id(&format!("row{id}"))
                        .key(id)
                        .on_click(Msg::Choose(id))
                        .on_context(move |r| Msg::Context(id, r))
                })));
        if let Some((id, r)) = self.open {
            page = page.child(
                el("div")
                    .key(self.opens)
                    .id("menu")
                    .overlay(Anchor::Context(r), Msg::Dismiss)
                    .child(
                        el("button")
                            .id("pick")
                            .attr("role", "menuitem")
                            .on_click(Msg::Choose(id)),
                    ),
            );
        }
        page
    }
    fn update(&mut self, msg: Msg, cx: &mut Context<Msg>) {
        cx.cancel_press();
        let previous = self.open.take();
        match msg {
            Msg::Context(id, r) => {
                assert!(self.rows.contains(&id) && !self.locked);
                self.open = Some((id, r));
                self.opens += 1;
                cx.focus("pick");
            }
            Msg::Choose(id) => {
                assert!(self.rows.contains(&id) && !self.locked);
                if let Some((wanted, _)) = previous {
                    assert_eq!(id, wanted);
                }
                self.chosen.push(id);
            }
            Msg::Dismiss => {}
            Msg::Theme => self.dark = !self.dark,
            Msg::Lock => self.locked = !self.locked,
            Msg::Reorder => self.rows.reverse(),
            Msg::Remove => {
                self.rows.remove(0);
                self.rows.push(self.rows.iter().max().unwrap() + 1);
            }
        }
    }
}

fn one(seed: u64) {
    let mut random = seed;
    let mut s = Stylist::new(MediaEnv {
        width: 128.,
        height: 86.,
        ..Default::default()
    });
    s.add_stylesheet(Stylesheet::parse("section{height:80px;overflow:auto}button{width:100%;height:28px;background:#546}.dark button{background:#345}button:hover{background:#234}#menu{width:62px;background:white;padding:4px;border-radius:4px;box-shadow:0 2px 6px #0005}#menu button{background:green}#locked{height:50px;background:#abc}"));
    let mut rt = Runtime::new(
        Board {
            rows: (0..7).collect(),
            ..Default::default()
        },
        s,
        FixedAdvance,
    );
    let mut c = Canvas::new(128, 86, 1., Rgba::WHITE);
    let mut trace = std::collections::VecDeque::new();
    rt.draw(&mut c);
    let mut counts = [0usize; 17];
    for step in 0..2500 {
        random ^= random << 13;
        random ^= random >> 7;
        random ^= random << 17;
        let op = (random % 17) as usize;
        let x = 10. + ((random >> 24) % 90) as f32;
        let y = 5. + ((random >> 32) % 68) as f32;
        counts[op] += 1;
        if trace.len() == 16 {
            trace.pop_front();
        }
        let kind = [
            "secondary",
            "press",
            "release",
            "wheel",
            "hold",
            "pan",
            "cancel",
            "resize",
            "remove",
            "reverse",
            "blur",
            "theme",
            "lock",
            "touch",
            "tap",
            "drag",
            "enter",
        ][op];
        trace.push_back((kind, rt.program.rows[0]));
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let before = rt.program.chosen.len() + rt.program.opens;
            let button = |button, pressed| Event::PointerButton { button, pressed };
            let down = Event::TouchDown { id: 1, x, y };
            let events = match op {
                0 => vec![
                    Event::PointerMoved { x, y },
                    button(Button::Right, true),
                    button(Button::Right, false),
                ],
                1 => vec![Event::PointerMoved { x, y }, button(Button::Left, true)],
                2 => vec![button(Button::Left, false)],
                3 => vec![
                    Event::PointerMoved { x, y },
                    Event::Scroll { dx: 0., dy: 22. },
                ],
                4 => {
                    rt.dispatch(&Event::TouchCancel);
                    rt.dispatch(&down);
                    rt.advance(HOLD_DELAY);
                    vec![Event::TouchUp { id: 1 }]
                }
                5 => vec![
                    down,
                    Event::TouchMoved {
                        id: 1,
                        x,
                        y: y - 18.,
                    },
                    Event::TouchUp { id: 1 },
                ],
                6 => vec![Event::TouchCancel, Event::PointerLeft],
                7 => {
                    let w = 120 + random as usize % 16;
                    c.ensure(w, 86, 1., Rgba::WHITE);
                    vec![Event::Resized {
                        width: w as f32,
                        height: 86.,
                        scale: 1.,
                    }]
                }
                10 => vec![Event::Focus(false), Event::Focus(true)],
                13 => vec![down],
                14 => vec![Event::TouchUp { id: 1 }],
                15 => vec![
                    Event::PointerMoved { x, y },
                    button(Button::Left, true),
                    Event::PointerMoved { x: 116., y: 80. },
                    Event::PointerLeft,
                    button(Button::Left, false),
                ],
                16 => vec![Event::Key(KeyEvent {
                    key: Key::Enter,
                    pressed: true,
                    repeat: false,
                    text: None,
                    modifiers: Default::default(),
                })],
                _ => {
                    assert!(
                        rt.sender()
                            .send(match op {
                                8 => Msg::Remove,
                                9 => Msg::Reorder,
                                11 => Msg::Theme,
                                _ => Msg::Lock,
                            })
                            .is_ok()
                    );
                    vec![]
                }
            };
            for e in events {
                rt.dispatch(&e);
            }
            rt.advance(Duration::from_millis(8));
            rt.draw(&mut c);
            assert!(rt.program.chosen.len() + rt.program.opens <= before + 1);
            if matches!(op, 5 | 6 | 7 | 8 | 9 | 10 | 11 | 12 | 15) {
                assert_eq!(rt.program.chosen.len() + rt.program.opens, before);
                assert!(rt.task_deadline().is_none());
            }
            let v = rt.view();
            assert!(v.doc.len() <= 16);
            assert!(
                v.focused()
                    .is_none_or(|n| v.doc.is_live(n) && v.focusable(n))
            );
            if rt.program.locked {
                assert!(
                    v.focused().is_none()
                        && rt.program.open.is_none()
                        && rt.task_deadline().is_none()
                );
            }
            let dl = &v.frame().unwrap().display_list;
            assert!(dl.items.len() < 128);
            let mut fresh = Canvas::new(c.full().width, 86, 1., Rgba::WHITE);
            fresh.draw(dl);
            let (mut a, mut b) = (vec![], vec![]);
            fresh.write_argb8888(&mut a);
            c.write_argb8888(&mut b);
            assert!(a == b);
            if let Some((account, r)) = rt.program.open {
                assert!(v.doc.resolve(r.target).is_some());
                assert!(rt.program.rows.contains(&account));
            }
        }));
        if result.is_err() {
            panic!("seed {seed} step {step} recent events {trace:?}");
        }
    }
    assert!(counts.iter().all(|n| *n > 0));
    assert!(rt.program.opens > 0 && !rt.program.chosen.is_empty());
    println!(
        "seed {seed} 2500 transitions {} opens {} activations",
        rt.program.opens,
        rt.program.chosen.len()
    );
}
#[test]
fn seeded_input_and_frame_replay() {
    for seed in [107, 943, 1801, 65537] {
        one(seed);
    }
}
