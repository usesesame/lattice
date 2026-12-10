use latticeui::css::sheet::{MediaEnv, Stylesheet};
use latticeui::layout::FixedAdvance;
use latticeui::platform::{App, Event, Key, KeyEvent, Modifiers};
use latticeui::raster::Canvas;
use latticeui::secret::Secret;
use latticeui::style::cascade::Stylist;
use latticeui::style::value::Rgba;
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
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: Watch = Watch;

fn marker(i: u32) -> char {
    char::from_u32(0x1D400 + i % 26).expect("letter")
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
    }

    fn update(&mut self, msg: Msg, _: &mut Context) {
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

struct Driver {
    rt: Runtime<Login, FixedAdvance>,
    canvas: Canvas,
    next: u32,
}

impl Driver {
    fn step(&mut self, event: Event) {
        self.rt.event(&event);
        self.rt.view_mut().update().expect("layout");
        self.rt.draw(&mut self.canvas);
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

fn session() {
    let mut s = Stylist::new(MediaEnv {
        width: 400.0,
        height: 200.0,
        ..MediaEnv::default()
    });
    s.add_stylesheet(Stylesheet::parse(
        "input { display: block; width: 200px; height: 20px; font-size: 16px }",
    ));
    let program = Login {
        password: Secret::new(),
        mode: Mode::Accept,
    };
    let mut d = Driver {
        rt: Runtime::new(program, s, FixedAdvance),
        canvas: Canvas::new(400, 200, 1.0, Rgba::WHITE),
        next: 0,
    };
    d.rt.view_mut().update().expect("layout");
    d.key(Key::Tab, false, false);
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
    let warnings = d.rt.warnings().len();
    assert_eq!(warnings, 0);
}

#[test]
fn freed_memory_never_holds_a_typed_password() {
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
        hits_during(session),
        0,
        "typing never leaves a password in freed memory"
    );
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
