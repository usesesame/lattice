use accesskit_consumer::{NodeRef, Tree, TreeChangeHandler};
use latticeui::accesskit as ak;
use latticeui::css::sheet::{MediaEnv, Stylesheet};
use latticeui::layout::inline::{InlineInput, InlineItem};
use latticeui::layout::{FixedAdvance, TextMeasure};
use latticeui::platform::{App, Event, Key, KeyEvent, Modifiers, access_request};
use latticeui::raster::Canvas;
use latticeui::secret::Secret;
use latticeui::style::cascade::Stylist;
use latticeui::style::computed::ComputedStyle;
use latticeui::style::value::Rgba;
use latticeui::svg::{Graphic, ViewBox};
use latticeui::text::SystemText;
use latticeui::ui::{Context, El, Program, Runtime, el};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

struct Watch;

static ARMED: AtomicBool = AtomicBool::new(false);
static HITS: AtomicUsize = AtomicUsize::new(0);

fn holds_marker(bytes: &[u8]) -> bool {
    bytes
        .windows(4)
        .any(|w| w[0] == 0xF0 && w[1] == 0x9D && w[2] == 0x90 && (0x80..=0x99).contains(&w[3]))
}

unsafe impl GlobalAlloc for Watch {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if ARMED.load(Ordering::SeqCst) {
            let bytes = unsafe { std::slice::from_raw_parts(ptr, layout.size()) };
            if holds_marker(bytes) {
                HITS.fetch_add(1, Ordering::SeqCst);
            }
        }
        unsafe {
            for i in 0..layout.size() {
                std::ptr::write_volatile(ptr.add(i), 0);
            }
            System.dealloc(ptr, layout);
        }
    }
}

#[global_allocator]
static GLOBAL: Watch = Watch;

fn marker(i: u32) -> char {
    char::from_u32(0x1D400 + i % 26).expect("letter")
}

fn marked(from: u32, n: u32) -> Box<str> {
    let mut text = String::with_capacity(n as usize * 4);
    for i in from..from + n {
        text.push(marker(i));
    }
    text.into_boxed_str()
}

fn hits_during(f: impl FnOnce()) -> usize {
    HITS.store(0, Ordering::SeqCst);
    ARMED.store(true, Ordering::SeqCst);
    f();
    ARMED.store(false, Ordering::SeqCst);
    HITS.load(Ordering::SeqCst)
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Accept,
    Refuse,
    Replace,
}

struct Login {
    password: Secret,
    mode: Mode,
}

enum Msg {
    Password(Secret),
    Generate,
}

const GENERATE: Key = Key::Other(77);

impl Program for Login {
    type Msg = Msg;

    fn view(&self) -> El<Msg> {
        el("form")
            .on_key(|e| (e.key == GENERATE).then_some(Msg::Generate))
            .child(
                el("input")
                    .id("p")
                    .attr("type", "password")
                    .attr("maxlength", "16")
                    .secret_value(&self.password)
                    .on_secret_input(Msg::Password),
            )
            .child(
                el("svg")
                    .attr("width", "16")
                    .attr("height", "16")
                    .attr("fill", "none")
                    .attr("stroke", "currentColor")
                    .attr("aria-hidden", "true")
                    .graphic(std::sync::Arc::new(
                        Graphic::new(ViewBox::new(0., 0., 24., 24.).expect("view box"))
                            .path("m9 5 7 7-7 7")
                            .expect("path"),
                    )),
            )
    }

    fn update(&mut self, msg: Msg, _: &mut Context<Self::Msg>) {
        let s = match msg {
            Msg::Password(s) => s,
            Msg::Generate => {
                let mut fresh = Secret::new();
                for i in 0..5 {
                    fresh.push(marker(20 + i));
                }
                self.password = fresh;
                return;
            }
        };
        match self.mode {
            Mode::Accept => self.password = s,
            Mode::Refuse => {}
            Mode::Replace => self.password = Secret::from("x"),
        }
    }
}

fn mods(ctrl: bool, shift: bool) -> Modifiers {
    Modifiers {
        ctrl,
        shift,
        ..Modifiers::default()
    }
}

struct Quiet;

impl TreeChangeHandler for Quiet {
    fn node_added(&mut self, _: &NodeRef) {}
    fn node_updated(&mut self, _: &NodeRef, _: &NodeRef) {}
    fn focus_moved(&mut self, _: Option<&NodeRef>, _: Option<&NodeRef>) {}
    fn node_removed(&mut self, _: &NodeRef) {}
}

struct Driver {
    rt: Runtime<Login, FixedAdvance>,
    canvas: Canvas,
    next: u32,
    tree: Option<Tree>,
    clock: Option<f64>,
}

impl Driver {
    fn step(&mut self, event: Event) {
        if let Some(t) = self.clock.as_mut() {
            *t += 0.07;
            let when = self.rt.view().origin() + std::time::Duration::from_secs_f64(*t);
            self.rt.tick(when);
        }
        self.rt.event(&event);
        self.rt.view_mut().update().expect("layout");
        self.rt.draw(&mut self.canvas);
        let update = self.rt.accessibility("Login", self.tree.is_none());
        match &mut self.tree {
            None => self.tree = Some(Tree::new(update, true)),
            Some(t) => t.update_and_process_changes(update, &mut Quiet),
        }
        let state = self.tree.as_ref().expect("tree").state();
        let mut stack = vec![state.root()];
        while let Some(n) = stack.pop() {
            drop((n.label(), n.value(), n.description()));
            if n.supports_text_ranges() {
                drop(n.document_range().text());
            }
            stack.extend(n.children());
        }
    }

    fn field_id(&self) -> u64 {
        let doc = &self.rt.view().doc;
        let n = doc
            .descendants(doc.root())
            .into_iter()
            .find(|n| doc.element(*n).and_then(|e| e.id.as_deref()) == Some("p"))
            .expect("field");
        doc.handle(n).expect("live").generation()
    }

    fn set_value(&mut self, graphemes: usize) {
        let text = marked(self.next, graphemes as u32);
        self.next += graphemes as u32;
        let request = ak::ActionRequest {
            action: ak::Action::SetValue,
            target_tree: ak::TreeId::ROOT,
            target_node: ak::NodeId(self.field_id()),
            data: Some(ak::ActionData::Value(text)),
        };
        let request = access_request(request).expect("converts");
        self.step(Event::Access(request));
    }

    fn select(&mut self, anchor: usize, focus: usize) {
        let run = self.field_id() | (1 << 63);
        let request = ak::ActionRequest {
            action: ak::Action::SetTextSelection,
            target_tree: ak::TreeId::ROOT,
            target_node: ak::NodeId(self.field_id()),
            data: Some(ak::ActionData::SetTextSelection(ak::TextSelection {
                anchor: ak::TextPosition {
                    node: ak::NodeId(run),
                    character_index: anchor,
                },
                focus: ak::TextPosition {
                    node: ak::NodeId(run),
                    character_index: focus,
                },
            })),
        };
        let request = access_request(request).expect("converts");
        self.step(Event::Access(request));
    }

    fn key(&mut self, key: Key, ctrl: bool, shift: bool) {
        self.step(Event::Key(KeyEvent {
            key,
            pressed: true,
            repeat: false,
            text: None,
            modifiers: mods(ctrl, shift),
        }));
    }

    fn typed(&mut self, graphemes: usize) {
        let mut text = Secret::new();
        for _ in 0..graphemes {
            text.push(marker(self.next));
            self.next += 1;
        }
        self.step(Event::Key(KeyEvent {
            key: Key::Char('x'),
            pressed: true,
            repeat: false,
            text: Some(text),
            modifiers: Modifiers::default(),
        }));
    }
}

const PLAIN: &str = "input { display: block; width: 200px; height: 20px; font-size: 16px }";

const MOTION: &str = "form {transform:translateX(4px)} @keyframes pulse { from { transform:rotate(2deg);opacity: 0.3; border-color: rgb(0, 0, 0) } to { transform:rotate(-2deg) scale(.95);opacity: 1; border-color: rgb(200, 0, 0) } }
input { display: block; width: 200px; height: 20px; font-size: 16px; border: 1px solid rgb(0, 0, 0);
  color: rgb(0, 0, 0); background-color: rgb(255, 255, 255);
  transition: all 0.3s linear; animation: pulse 0.5s infinite alternate }
input:focus { color: rgb(0, 0, 200); background-color: rgb(240, 240, 255); width: 220px;
  box-shadow: 0 0 0 3px rgba(0, 0, 200, 0.4) }
@keyframes tint { from { color: rgb(0, 0, 0) } to { color: rgb(200, 0, 0) } }
svg { display: block; overflow: visible; stroke-width: 2; animation: pulse 0.5s infinite alternate, tint 0.4s infinite alternate }";

fn session() {
    run_session(PLAIN, false);
}

fn motion_session() {
    run_session(MOTION, true);
}

fn run_session(css: &str, motion: bool) {
    let mut s = Stylist::new(MediaEnv {
        width: 400.0,
        height: 200.0,
        ..MediaEnv::default()
    });
    s.add_stylesheet(Stylesheet::parse(css));
    let program = Login {
        password: Secret::new(),
        mode: Mode::Accept,
    };
    let mut d = Driver {
        rt: Runtime::new(program, s, FixedAdvance),
        canvas: Canvas::new(400, 200, 1.0, Rgba::WHITE),
        next: 0,
        tree: None,
        clock: motion.then_some(0.0),
    };
    d.rt.view_mut().update().expect("layout");
    d.key(Key::Tab, false, false);
    if motion {
        let m = d.rt.view().motion();
        assert!(m.transition_count() > 0 && m.animation_count() > 0);
        assert!(
            d.rt.view()
                .frame()
                .unwrap()
                .display_list
                .hits
                .iter()
                .any(|h| h.matrix.0[1].abs() > 0.001)
        );
    }
    for _ in 0..8 {
        d.typed(1);
    }
    assert_eq!(d.rt.program.password.expose().chars().count(), 8);
    d.key(Key::Backspace, false, false);
    d.key(Key::Left, false, true);
    d.key(Key::Left, false, true);
    d.typed(1);
    d.key(Key::Home, false, false);
    d.key(Key::Delete, false, false);
    d.key(Key::End, false, false);
    d.key(Key::Backspace, true, false);
    assert!(d.rt.program.password.is_empty());
    for _ in 0..15 {
        d.typed(1);
    }
    assert_eq!(d.rt.program.password.expose().chars().count(), 8);
    d.key(Key::Home, false, false);
    d.typed(5);
    assert_eq!(d.rt.program.password.expose().chars().count(), 8);
    d.key(Key::Left, false, true);
    d.key(Key::End, false, false);
    d.key(Key::Backspace, false, false);
    d.key(Key::Backspace, false, false);
    d.key(Key::Home, false, false);
    d.typed(5);
    assert_eq!(d.rt.program.password.expose().chars().count(), 8);
    d.key(Key::Char('a'), true, false);
    d.typed(3);
    d.rt.program.mode = Mode::Refuse;
    d.typed(2);
    d.key(Key::Backspace, false, false);
    d.rt.program.mode = Mode::Replace;
    d.typed(1);
    d.rt.program.mode = Mode::Accept;
    d.typed(4);
    d.key(Key::Tab, false, true);
    d.key(Key::Tab, false, false);
    d.typed(2);
    assert_eq!(d.rt.program.password.expose().chars().count(), 2);
    d.key(GENERATE, false, false);
    assert_eq!(d.rt.program.password.expose().chars().count(), 5);
    d.key(Key::End, false, false);
    d.typed(1);
    d.key(GENERATE, false, false);
    assert_eq!(d.rt.program.password.expose().chars().count(), 5);
    d.set_value(7);
    assert_eq!(d.rt.program.password.expose().chars().count(), 7);
    d.select(2, 5);
    d.typed(1);
    assert_eq!(d.rt.program.password.expose().chars().count(), 5);
    d.set_value(20);
    assert_eq!(d.rt.program.password.expose().chars().count(), 8);
    d.rt.program.mode = Mode::Refuse;
    d.set_value(3);
    d.rt.program.mode = Mode::Replace;
    d.set_value(2);
    d.rt.program.mode = Mode::Accept;
    d.set_value(0);
    assert!(d.rt.program.password.is_empty());
    d.set_value(4);
    let warnings = d.rt.warnings().len();
    assert_eq!(warnings, 0);
    if motion {
        assert!(d.rt.view().motion().animation_count() > 0);
        assert!(d.rt.view().wake_time().is_some());
    }
    drop(d);
}

#[test]
fn freed_memory_never_holds_a_typed_password() {
    forgets();
    let plain = hits_during(|| {
        let s: String = (0..4).map(marker).collect();
        drop(s);
    });
    assert!(plain > 0, "the watch sees a freed String");
    let grown = hits_during(|| {
        let mut s = String::with_capacity(4);
        for i in 0..40 {
            s.push(marker(i));
        }
        s.clear();
        s.shrink_to_fit();
    });
    assert!(
        grown > 0,
        "the watch sees a String's old buffers after growth"
    );
    assert_eq!(
        hits_during(|| {
            let mut s = Secret::with_capacity(4);
            for i in 0..40 {
                s.push(marker(i));
            }
            s.push_str("tail");
            s.truncate(8);
            let copy = s.clone();
            drop(copy);
            s.truncate(0);
            let mut t = Secret::new();
            t.push(marker(1));
            drop(t);
        }),
        0,
        "a Secret wipes old buffers when it grows, is truncated or dropped"
    );
    assert_eq!(
        hits_during(|| {
            let mut buf = [0u8; 4];
            marker(3).encode_utf8(&mut buf);
            let mut bytes: Vec<u8> = Vec::with_capacity(16);
            bytes.extend_from_slice(&buf);
            bytes.push(0xff);
            assert!(Secret::from_utf8(bytes).is_none());
        }),
        0,
        "rejected bytes are wiped"
    );
    #[cfg(target_os = "linux")]
    assert_eq!(
        hits_during(pastes),
        0,
        "pasted bytes are wiped on every path"
    );
    assert_eq!(
        hits_during(|| {
            let request = ak::ActionRequest {
                action: ak::Action::SetValue,
                target_tree: ak::TreeId::ROOT,
                target_node: ak::NodeId(1),
                data: Some(ak::ActionData::Value(marked(0, 8))),
            };
            drop(access_request(request));
            let request = ak::ActionRequest {
                action: ak::Action::SetValue,
                target_tree: ak::TreeId::ROOT,
                target_node: ak::NodeId(1),
                data: Some(ak::ActionData::Value(marked(0, 20_000))),
            };
            assert!(access_request(request).is_none());
        }),
        0,
        "a set value from a screen reader is wiped when it is converted or refused"
    );
    assert_eq!(
        hits_during(session),
        0,
        "typing and screen reader edits never leave a password in freed memory"
    );
    assert_eq!(
        hits_during(motion_session),
        0,
        "transitions, animations and the caret blink never leave a password in freed memory"
    );
    assert_eq!(
        hits_during(composes),
        0,
        "an input method commit into a password field never leaves it in freed memory"
    );
}

struct Switch {
    password: Secret,
    masked: bool,
    plain: usize,
}

enum SwitchMsg {
    Plain,
    Secret(Secret),
    Mask,
}

const MASK: Key = Key::Other(78);

impl Program for Switch {
    type Msg = SwitchMsg;

    fn view(&self) -> El<SwitchMsg> {
        let field = el("input").id("p");
        let field = if self.masked {
            field
                .attr("type", "password")
                .attr("maxlength", "16")
                .secret_value(&self.password)
                .on_secret_input(SwitchMsg::Secret)
        } else {
            field.attr("value", "").on_input(|_| SwitchMsg::Plain)
        };
        el("form")
            .on_key(|e| (e.key == MASK).then_some(SwitchMsg::Mask))
            .child(field)
    }

    fn update(&mut self, msg: SwitchMsg, _: &mut Context<Self::Msg>) {
        match msg {
            SwitchMsg::Plain => self.plain += 1,
            SwitchMsg::Secret(s) => self.password = s,
            SwitchMsg::Mask => self.masked = true,
        }
    }
}

fn composes() {
    use latticeui::platform::ime::{MAX_IME_TEXT, Session};
    let mut s = Stylist::new(MediaEnv {
        width: 400.0,
        height: 200.0,
        ..MediaEnv::default()
    });
    s.add_stylesheet(Stylesheet::parse(
        "input { display: block; width: 200px; height: 20px; font-size: 16px }",
    ));
    let program = Switch {
        password: Secret::new(),
        masked: false,
        plain: 0,
    };
    let mut rt = Runtime::new(program, s, FixedAdvance);
    let mut canvas = Canvas::new(400, 200, 1.0, Rgba::WHITE);
    rt.view_mut().update().expect("layout");
    let mut ime = Session::new();
    ime.enter();
    let key = |rt: &mut Runtime<Switch, FixedAdvance>, key: Key| {
        rt.event(&Event::Key(KeyEvent {
            key,
            pressed: true,
            repeat: false,
            text: None,
            modifiers: Modifiers::default(),
        }));
    };
    key(&mut rt, Key::Tab);
    assert!(!ime.sync(rt.text_input()).is_empty());
    key(&mut rt, MASK);
    let mut next = 40;
    for (graphemes, preedit) in [(6, false), (3, true), (12, false)] {
        let text = marked(next, graphemes).into_string();
        next += graphemes;
        if preedit {
            ime.preedit_string(Some(text), 0, 0);
        } else {
            ime.commit_string(Some(text));
        }
        let done = ime.done(ime.commits()).expect("current serial");
        rt.event(&Event::Ime(done));
        rt.view_mut().update().expect("layout");
        rt.draw(&mut canvas);
    }
    assert_eq!(rt.program.password.expose().chars().count(), 8);
    assert_eq!(rt.program.plain, 0);
    ime.commit_string(Some(
        marked(next, MAX_IME_TEXT as u32 / 4 + 1).into_string(),
    ));
    ime.preedit_string(
        Some(marked(next, MAX_IME_TEXT as u32 / 4 + 1).into_string()),
        0,
        0,
    );
    assert!(ime.done(ime.commits()).is_some());
    assert!(
        ime.sync(rt.text_input()).len() == 2,
        "the field turned secret, so it is disabled"
    );
    drop(rt);
}

#[cfg(target_os = "linux")]
fn pastes() {
    use latticeui::platform::transfer::{Pump, Reader, TRANSFER_TIMEOUT};
    use rustix::pipe::{PipeFlags, pipe_with};
    use std::time::Instant;
    for tail in [None, Some(0xffu8), Some(b'.')] {
        let (r, w) = pipe_with(PipeFlags::CLOEXEC).expect("pipe");
        let now = Instant::now();
        let mut reader = Reader::new(r, now).expect("reader");
        let mut buf = [0u8; 4];
        for i in 0..6 {
            marker(i).encode_utf8(&mut buf);
            rustix::io::write(&w, &buf).expect("write");
            assert_eq!(reader.pump(now), Pump::Pending);
        }
        let expect_text = match tail {
            None => {
                drop(w);
                true
            }
            Some(b'.') => {
                assert_eq!(reader.pump(now), Pump::Pending);
                assert_eq!(reader.pump(now + TRANSFER_TIMEOUT), Pump::Done(None));
                drop(w);
                continue;
            }
            Some(b) => {
                rustix::io::write(&w, &[b]).expect("write");
                drop(w);
                false
            }
        };
        let got = loop {
            if let Pump::Done(v) = reader.pump(Instant::now()) {
                break v;
            }
        };
        assert_eq!(got.is_some(), expect_text);
        drop(got);
        drop(reader);
    }
}

fn forgets() {
    let style = ComputedStyle::default();
    let shown = marked(0, 24);
    let items = || {
        vec![
            InlineItem::Text {
                node: 0,
                style: &style,
                text: "Shown ",
            },
            InlineItem::Text {
                node: 1,
                style: &style,
                text: &shown,
            },
        ]
    };
    let draw = |text: &mut SystemText| {
        text.measure(&shown, &style, None);
        text.measure("", &style, None);
        text.inline(
            &InlineInput {
                root: &style,
                items: items(),
            },
            None,
        );
    };
    let mut text = SystemText::new();
    assert_eq!(
        hits_during(|| draw(&mut text)),
        0,
        "drawing text freed a copy"
    );
    assert_eq!(hits_during(|| text.forget()), 0, "forgotten text was freed");
    draw(&mut text);
    assert_eq!(hits_during(|| drop(text)), 0, "dropped text was freed");
}
