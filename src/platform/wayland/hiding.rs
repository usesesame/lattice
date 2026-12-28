use super::*;
use crate::platform::{Reply, Waker, WindowCommand};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{self, Receiver, Sender};

const PATIENCE: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Seen {
    Opened { maximized: bool },
    Shown,
    Hidden,
    Closed,
    Broken(&'static str),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Object {
    Registry,
    Compositor,
    Shm,
    Pool,
    Buffer,
    Surface,
    WmBase,
    Xdg,
    Toplevel,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Step {
    #[default]
    None,
    Opening,
    Configured,
    Acknowledged,
}

struct Desktop {
    stream: UnixStream,
    seen: Sender<Seen>,
    objects: HashMap<u32, Object>,
    step: Step,
    maximized: bool,
    toplevel: u32,
    xdg: u32,
    attached: Option<u32>,
    content: bool,
    shown: bool,
    frames: Vec<u32>,
}

fn words(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_ne_bytes()).collect()
}

impl Desktop {
    fn new(stream: UnixStream, seen: Sender<Seen>) -> Self {
        Self {
            stream,
            seen,
            objects: HashMap::new(),
            step: Step::None,
            maximized: false,
            toplevel: 0,
            xdg: 0,
            attached: None,
            content: false,
            shown: false,
            frames: Vec::new(),
        }
    }

    fn send(&mut self, object: u32, event: u32, body: &[u8]) {
        let size = 8 + body.len() as u32;
        let mut message = words(&[object, size << 16 | event]);
        message.extend_from_slice(body);
        let _ = self.stream.write_all(&message);
    }

    fn tell(&self, seen: Seen) {
        let _ = self.seen.send(seen);
    }

    fn global(&mut self, registry: u32, name: u32, interface: &str, version: u32) {
        let mut body = words(&[name, interface.len() as u32 + 1]);
        body.extend_from_slice(interface.as_bytes());
        body.resize(8 + (interface.len() + 4) / 4 * 4, 0);
        body.extend(words(&[version]));
        self.send(registry, 0, &body);
    }

    fn finish(&mut self, callback: u32) {
        self.send(callback, 0, &words(&[0]));
        self.send(1, 1, &words(&[callback]));
    }

    fn forget(&mut self, object: u32) {
        self.objects.remove(&object);
        self.send(1, 1, &words(&[object]));
    }

    fn commit(&mut self) {
        if let Some(buffer) = self.attached.take() {
            self.content = buffer != 0;
            if self.content {
                self.send(buffer, 0, &[]);
            }
        }
        if self.content && self.step != Step::Acknowledged {
            self.tell(Seen::Broken("a picture before the desktop was ready"));
        }
        if self.step == Step::Opening {
            self.step = Step::Configured;
            self.tell(Seen::Opened {
                maximized: self.maximized,
            });
            self.configure();
        }
        self.look();
        for callback in std::mem::take(&mut self.frames) {
            self.finish(callback);
        }
    }

    fn configure(&mut self) {
        let mut size = words(&[0, 0, 4 * u32::from(self.maximized)]);
        if self.maximized {
            size.extend(words(&[xdg_toplevel::State::Maximized as u32]));
        }
        self.send(self.toplevel, 0, &size);
        self.send(self.xdg, 0, &words(&[7]));
    }

    fn look(&mut self) {
        let shown = self.content && self.step == Step::Acknowledged;
        if shown != self.shown {
            self.shown = shown;
            self.tell(if shown { Seen::Shown } else { Seen::Hidden });
        }
    }

    fn request(&mut self, object: u32, request: u32, body: &[u32]) {
        if object == 1 {
            match request {
                0 => self.finish(body[0]),
                _ => {
                    self.objects.insert(body[0], Object::Registry);
                    self.global(body[0], 1, "wl_compositor", 4);
                    self.global(body[0], 2, "wl_shm", 1);
                    self.global(body[0], 3, "xdg_wm_base", 1);
                }
            }
            return;
        }
        let Some(kind) = self.objects.get(&object).copied() else {
            return;
        };
        match (kind, request) {
            (Object::Registry, 0) => {
                let made = match body[0] {
                    1 => Object::Compositor,
                    2 => Object::Shm,
                    _ => Object::WmBase,
                };
                self.objects.insert(*body.last().unwrap(), made);
            }
            (Object::Compositor, 0) => {
                self.objects.insert(body[0], Object::Surface);
            }
            (Object::Shm, 0) => {
                self.objects.insert(body[0], Object::Pool);
            }
            (Object::Pool, 0) => {
                self.objects.insert(body[0], Object::Buffer);
            }
            (Object::Pool, 1) | (Object::Buffer, 0) => self.forget(object),
            (Object::Surface, 1) => self.attached = Some(body[0]),
            (Object::Surface, 3) => self.frames.push(body[0]),
            (Object::Surface, 6) => self.commit(),
            (Object::WmBase, 2) => {
                if self.content {
                    self.tell(Seen::Broken("a new window over an old picture"));
                }
                self.objects.insert(body[0], Object::Xdg);
                self.xdg = body[0];
            }
            (Object::Xdg, 1) => {
                self.objects.insert(body[0], Object::Toplevel);
                self.toplevel = body[0];
                self.step = Step::Opening;
                self.maximized = false;
            }
            (Object::Xdg, 4) => self.step = Step::Acknowledged,
            (Object::Xdg, 0) => self.forget(object),
            (Object::Toplevel, 9) => {
                self.maximized = true;
                if self.step == Step::Acknowledged {
                    self.configure();
                }
            }
            (Object::Toplevel, 0) => {
                self.step = Step::None;
                self.look();
                self.tell(Seen::Closed);
                self.forget(object);
            }
            _ => {}
        }
    }

    fn serve(mut self) {
        let mut head = [0; 8];
        while self.stream.read_exact(&mut head).is_ok() {
            let word = |at: usize| u32::from_ne_bytes(head[at..at + 4].try_into().unwrap());
            let (object, size) = (word(0), word(4));
            let mut body = vec![0; (size >> 16) as usize - 8];
            if self.stream.read_exact(&mut body).is_err() {
                return;
            }
            let body: Vec<u32> = body
                .as_chunks::<4>()
                .0
                .iter()
                .map(|chunk| u32::from_ne_bytes(*chunk))
                .collect();
            self.request(object, size & 0xffff, &body);
        }
    }
}

struct Page {
    commands: Receiver<WindowCommand>,
    wakers: Sender<Waker>,
    waker: Option<Waker>,
    drawn: Option<u64>,
    events: Sender<Event>,
    maximized: Sender<bool>,
}

impl App for Page {
    fn event(&mut self, event: &Event) -> Reply {
        let _ = self.events.send(event.clone());
        Reply::default()
    }

    fn draw(&mut self, canvas: &mut Canvas) -> Vec<PixelRect> {
        if self.drawn.replace(canvas.stamp()) == Some(canvas.stamp()) {
            return Vec::new();
        }
        vec![canvas.full()]
    }

    fn title_bar_changed(&mut self, state: TitleBarState) {
        let _ = self.maximized.send(state.maximized);
    }

    fn take_window_command(&mut self) -> Option<WindowCommand> {
        let command = self.commands.try_recv().ok()?;
        self.waker.as_ref().unwrap().wake();
        Some(command)
    }

    fn connect(&mut self, waker: Waker) {
        self.waker = Some(waker.clone());
        self.wakers.send(waker).unwrap();
    }

    fn clipboard(&mut self) -> Vec<ClipboardRequest> {
        Vec::new()
    }

    fn accessibility(&mut self, _: &str, _: bool) -> accesskit::TreeUpdate {
        accesskit::TreeUpdate {
            nodes: Vec::new(),
            tree: None,
            tree_id: accesskit::TreeId::ROOT,
            focus: accesskit::NodeId(0),
        }
    }

    fn text_input(&mut self) -> Option<crate::platform::ime::TextInput> {
        None
    }

    fn tick(&mut self, _: Instant) -> Reply {
        Reply::default()
    }

    fn wake(&mut self) -> Option<Instant> {
        None
    }
}

struct Session {
    seen: Receiver<Seen>,
    commands: Sender<WindowCommand>,
    events: Receiver<Event>,
    maximized: Receiver<bool>,
    waker: Waker,
    window: std::thread::JoinHandle<Result<(), PlatformError>>,
}

impl Session {
    fn start() -> Self {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let (tell, seen) = mpsc::channel();
        std::thread::spawn(move || Desktop::new(theirs, tell).serve());
        let (commands, orders) = mpsc::channel();
        let (wakers, woken) = mpsc::channel();
        let (sent, events) = mpsc::channel();
        let (changed, maximized) = mpsc::channel();
        let window = std::thread::spawn(move || {
            let mut page = Page {
                commands: orders,
                wakers,
                waker: None,
                drawn: None,
                events: sent,
                maximized: changed,
            };
            let conn = Connection::from_socket(ours).expect("libwayland-client must be installed");
            let options = WindowOptions::new("Harbour", "dev.lattice.harbour", 320, 200);
            run_on(conn, RendererChoice::Cpu, options, &mut page)
        });
        let waker = woken.recv_timeout(PATIENCE).unwrap();
        Self {
            seen,
            commands,
            events,
            maximized,
            waker,
            window,
        }
    }

    fn order(&self, command: WindowCommand) {
        self.commands.send(command).unwrap();
        self.waker.wake();
    }

    fn sees(&self, expected: &[Seen]) {
        for expected in expected {
            assert_eq!(self.seen.recv_timeout(PATIENCE).as_ref(), Ok(expected));
        }
    }

    fn loses_focus(&self) {
        while !matches!(
            self.events.recv_timeout(PATIENCE).unwrap(),
            Event::Focus(false)
        ) {}
    }

    fn turns_maximized(&self) {
        while !self.maximized.recv_timeout(PATIENCE).unwrap() {}
    }

    fn end(self) {
        self.order(WindowCommand::Close);
        self.window.join().unwrap().unwrap();
    }
}

const OPENED: Seen = Seen::Opened { maximized: false };

#[test]
fn a_hidden_window_leaves_the_screen_and_comes_back() {
    let session = Session::start();
    session.sees(&[OPENED, Seen::Shown]);
    for _ in 0..3 {
        session.order(WindowCommand::Hide);
        session.sees(&[Seen::Hidden, Seen::Closed]);
        session.order(WindowCommand::ShowAndFocus);
        session.sees(&[OPENED, Seen::Shown]);
    }
    session.end();
}

#[test]
fn a_hidden_window_takes_orders_and_stays_hidden() {
    let session = Session::start();
    session.sees(&[OPENED, Seen::Shown]);
    session.order(WindowCommand::Hide);
    session.sees(&[Seen::Hidden, Seen::Closed]);
    session.loses_focus();
    for command in [
        WindowCommand::Hide,
        WindowCommand::Minimize,
        WindowCommand::ToggleMaximize,
    ] {
        session.order(command);
    }
    session.order(WindowCommand::ShowAndFocus);
    session.sees(&[OPENED, Seen::Shown]);
    session.order(WindowCommand::Hide);
    session.sees(&[Seen::Hidden, Seen::Closed]);
    session.end();
}

#[test]
fn a_maximized_window_comes_back_maximized() {
    let session = Session::start();
    session.sees(&[OPENED, Seen::Shown]);
    session.order(WindowCommand::ToggleMaximize);
    session.turns_maximized();
    session.order(WindowCommand::Hide);
    session.sees(&[Seen::Hidden, Seen::Closed]);
    session.order(WindowCommand::ShowAndFocus);
    session.sees(&[Seen::Opened { maximized: true }, Seen::Shown]);
    session.end();
}
