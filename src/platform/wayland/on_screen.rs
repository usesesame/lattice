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
    Placed(i32, i32),
    Fixed(u32, u32),
    Copied(Through),
    Uncopied(Through),
    Broken(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Through {
    Window,
    Control,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Offers {
    #[default]
    Windows,
    Layers {
        click: Option<Where>,
    },
    Clipboard(Clipboard),
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Clipboard {
    control: bool,
    keyboard: bool,
    steals: bool,
    retires: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Where {
    Inside,
    Outside,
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
    Subcompositor,
    Subsurface,
    Viewporter,
    LayerShell,
    Layer,
    Seat,
    Pointer,
    Keyboard,
    Data(Through),
    Device(Through),
    Source(Through),
    Offer,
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
    offers: Offers,
    limits: [Option<(u32, u32)>; 2],
    surface: u32,
    pointer: u32,
    keyboard: u32,
    offered: u32,
    retired: bool,
    backdrop: Backdrop,
}

#[derive(Default)]
struct Backdrop {
    surface: u32,
    layer: u32,
    covers: bool,
    takes_keys: bool,
    filled: bool,
    place: (i32, i32),
}

const SCREEN: [u32; 2] = [1280, 720];
const LEFT_BUTTON: u32 = 0x110;
const FIRST_OFFER: u32 = 0xff00_0000;

fn words(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_ne_bytes()).collect()
}

impl Desktop {
    fn new(stream: UnixStream, seen: Sender<Seen>, offers: Offers) -> Self {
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
            offers,
            limits: [None; 2],
            surface: 0,
            pointer: 0,
            keyboard: 0,
            offered: 0,
            retired: false,
            backdrop: Backdrop::default(),
        }
    }

    fn send(&mut self, object: u32, event: u32, body: &[u8]) {
        let size = 8 + body.len() as u32;
        let mut message = words(&[object, size << 16 | event]);
        message.extend_from_slice(body);
        let _ = self.stream.write_all(&message);
    }

    fn clipboard(&self) -> Clipboard {
        match self.offers {
            Offers::Clipboard(clipboard) => clipboard,
            _ => Clipboard::default(),
        }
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
        if self.step == Step::Opening && self.backdrop.surface == 0 {
            if let [Some(least), Some(most)] = self.limits
                && least == most
            {
                self.tell(Seen::Fixed(least.0, least.1));
            }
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
            if shown {
                self.click();
            }
        }
    }

    fn copied(&mut self, device: u32, source: u32) {
        let Some(Object::Source(through)) = self.objects.get(&source).copied() else {
            return self.tell(Seen::Broken("a copy from nowhere"));
        };
        self.tell(Seen::Copied(through));
        if through == Through::Control {
            let offer = FIRST_OFFER + self.offered;
            self.offered += 1;
            self.objects.insert(offer, Object::Offer);
            self.send(device, 0, &words(&[offer]));
            self.send(device, 1, &words(&[offer]));
        }
        if self.clipboard().retires {
            self.retired = true;
            self.send(device, 2, &[]);
        }
        if self.clipboard().steals {
            self.send(source, if through == Through::Control { 1 } else { 2 }, &[]);
        }
    }

    fn click(&mut self) {
        if self.keyboard != 0 {
            let enter = words(&[20, self.surface, 0]);
            self.send(self.keyboard, 1, &enter);
        }
        let Offers::Layers { click: Some(place) } = self.offers else {
            return;
        };
        let surface = match place {
            Where::Inside => self.surface,
            Where::Outside => self.backdrop.surface,
        };
        self.send(self.pointer, 0, &words(&[21, surface, 40 << 8, 30 << 8]));
        for pressed in [1, 0] {
            self.send(self.pointer, 3, &words(&[22, 500, LEFT_BUTTON, pressed]));
        }
    }

    fn change_backdrop(&mut self, request: u32, body: &[u32]) {
        match request {
            1 => self.backdrop.filled = body[0] != 0,
            6 if self.step == Step::Opening => {
                if !self.backdrop.covers || !self.backdrop.takes_keys {
                    self.tell(Seen::Broken("a panel that misses keys or clicks"));
                }
                self.step = Step::Configured;
                self.tell(OPENED);
                let size = words(&[9, SCREEN[0], SCREEN[1]]);
                self.send(self.backdrop.layer, 0, &size);
            }
            6 if self.backdrop.filled => {
                let (x, y) = self.backdrop.place;
                self.tell(Seen::Placed(x, y));
                self.look();
            }
            _ => {}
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
                    if let Offers::Clipboard(Clipboard { control, .. }) = self.offers {
                        self.global(body[0], 7, "wl_seat", 1);
                        self.global(body[0], 8, "wl_data_device_manager", 1);
                        if control {
                            self.global(body[0], 9, "ext_data_control_manager_v1", 1);
                        }
                    }
                    if matches!(self.offers, Offers::Layers { .. }) {
                        self.global(body[0], 4, "wl_subcompositor", 1);
                        self.global(body[0], 5, "wp_viewporter", 1);
                        self.global(body[0], 6, "zwlr_layer_shell_v1", 4);
                        self.global(body[0], 7, "wl_seat", 1);
                    }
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
                    3 => Object::WmBase,
                    4 => Object::Subcompositor,
                    5 => Object::Viewporter,
                    6 => Object::LayerShell,
                    7 => Object::Seat,
                    8 => Object::Data(Through::Window),
                    _ => Object::Data(Through::Control),
                };
                let id = *body.last().unwrap();
                self.objects.insert(id, made);
                if made == Object::Seat {
                    let keyboard = self.clipboard().keyboard;
                    self.send(id, 0, &words(&[if keyboard { 2 } else { 1 }]));
                }
            }
            (Object::Seat, 1) => {
                self.objects.insert(body[0], Object::Keyboard);
                self.keyboard = body[0];
            }
            (Object::Data(through), 0) => {
                self.objects.insert(body[0], Object::Source(through));
            }
            (Object::Data(through), 1) => {
                self.objects.insert(body[0], Object::Device(through));
            }
            (Object::Device(Through::Window), 1) | (Object::Device(Through::Control), 0) => {
                self.copied(object, body[0]);
            }
            (Object::Device(Through::Control), 1) => {
                if !std::mem::take(&mut self.retired) {
                    self.tell(Seen::Broken(
                        "a clipboard left while an offer was on its way",
                    ));
                }
                self.forget(object);
            }
            (Object::Source(through), 1) => {
                self.tell(Seen::Uncopied(through));
                self.forget(object);
            }
            (Object::Seat, 0) => {
                self.objects.insert(body[0], Object::Pointer);
                self.pointer = body[0];
            }
            (Object::LayerShell, 0) => {
                self.objects.insert(body[0], Object::Layer);
                self.step = Step::Opening;
                self.backdrop = Backdrop {
                    surface: body[1],
                    layer: body[0],
                    ..Backdrop::default()
                };
            }
            (Object::Layer, 1) => self.backdrop.covers = body[0] == 15,
            (Object::Layer, 4) => self.backdrop.takes_keys = body[0] == 1,
            (Object::Layer, 6) => self.step = Step::Acknowledged,
            (Object::Layer, 7) => {
                self.step = Step::None;
                self.look();
                self.tell(Seen::Closed);
                self.forget(object);
            }
            (Object::Subcompositor, 1) => {
                self.objects.insert(body[0], Object::Subsurface);
                self.surface = body[1];
            }
            (Object::Subsurface, 1) => {
                self.backdrop.place = (body[0].cast_signed(), body[1].cast_signed());
            }
            (Object::Surface, _) if object == self.backdrop.surface => {
                self.change_backdrop(request, body);
            }
            (Object::Compositor, 0) => {
                self.objects.insert(body[0], Object::Surface);
                self.surface = body[0];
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
            (Object::Toplevel, 7 | 8) => {
                self.limits[request as usize - 7] = Some((body[0], body[1]));
            }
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
    backgrounds: Sender<Rgba>,
    copies: Receiver<Option<Duration>>,
    copied: Sender<bool>,
    in_background: Sender<bool>,
}

impl App for Page {
    fn copies_in_background(&mut self, available: bool) {
        self.in_background.send(available).unwrap();
    }

    fn clipboard_written(&mut self, success: bool) {
        self.copied.send(success).unwrap();
    }

    fn event(&mut self, event: &Event) -> Reply {
        let _ = self.events.send(event.clone());
        Reply::default()
    }

    fn draw(&mut self, canvas: &mut Canvas) -> Vec<PixelRect> {
        if self.drawn.replace(canvas.stamp()) == Some(canvas.stamp()) {
            return Vec::new();
        }
        let _ = self.backgrounds.send(canvas.surface_info().background);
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
        self.copies
            .try_iter()
            .map(|clear_after| ClipboardRequest::Copy {
                text: "fictional".into(),
                sensitive: true,
                clear_after,
            })
            .collect()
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
    backgrounds: Receiver<Rgba>,
    copies: Sender<Option<Duration>>,
    copied: Receiver<bool>,
    in_background: Receiver<bool>,
    waker: Waker,
    window: std::thread::JoinHandle<Result<(), PlatformError>>,
}

impl Session {
    fn start() -> Self {
        Self::open(Offers::Windows, false)
    }

    fn open(offers: Offers, panel: bool) -> Self {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let (tell, seen) = mpsc::channel();
        std::thread::spawn(move || Desktop::new(theirs, tell, offers).serve());
        let (commands, orders) = mpsc::channel();
        let (wakers, woken) = mpsc::channel();
        let (sent, events) = mpsc::channel();
        let (changed, maximized) = mpsc::channel();
        let (painted, backgrounds) = mpsc::channel();
        let (copies, wanted) = mpsc::channel();
        let (wrote, copied) = mpsc::channel();
        let (told, in_background) = mpsc::channel();
        let window = std::thread::spawn(move || {
            let mut page = Page {
                commands: orders,
                wakers,
                waker: None,
                drawn: None,
                events: sent,
                maximized: changed,
                backgrounds: painted,
                copies: wanted,
                copied: wrote,
                in_background: told,
            };
            let conn = Connection::from_socket(ours).expect("libwayland-client must be installed");
            let options = WindowOptions {
                panel,
                ..WindowOptions::new("Harbour", "dev.lattice.harbour", 320, 200)
            };
            run_on(conn, RendererChoice::Cpu, options, &mut page)
        });
        let waker = woken.recv_timeout(PATIENCE).unwrap();
        Self {
            seen,
            commands,
            events,
            maximized,
            backgrounds,
            copies,
            copied,
            in_background,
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

    fn focus(&self, wanted: bool) {
        while self.events.recv_timeout(PATIENCE).unwrap() != Event::Focus(wanted) {}
    }

    fn copy(&self, clear_after: Option<Duration>) -> bool {
        self.copies.send(clear_after).unwrap();
        self.waker.wake();
        self.copied.recv_timeout(PATIENCE).unwrap()
    }

    fn copies_in_background(&self) -> bool {
        self.in_background.recv_timeout(PATIENCE).unwrap()
    }

    fn turns_maximized(&self) {
        while !self.maximized.recv_timeout(PATIENCE).unwrap() {}
    }

    fn background(&self) -> Rgba {
        self.backgrounds.recv_timeout(PATIENCE).unwrap()
    }

    fn press_or_close(&self) -> Event {
        loop {
            let event = self.events.recv_timeout(PATIENCE).unwrap();
            if matches!(event, Event::PointerButton { .. } | Event::CloseRequested) {
                return event;
            }
        }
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
    session.focus(false);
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

const PLACED: Seen = Seen::Placed(480, 144);

#[test]
fn a_panel_floats_over_the_screen_and_shows_what_is_behind_it() {
    let session = Session::open(Offers::Layers { click: None }, true);
    session.sees(&[OPENED, PLACED, Seen::Shown]);
    assert_eq!(session.background(), Rgba::TRANSPARENT);
    session.order(WindowCommand::Hide);
    session.sees(&[Seen::Hidden, Seen::Closed]);
    session.order(WindowCommand::ShowAndFocus);
    session.sees(&[OPENED, PLACED, Seen::Shown]);
    session.end();
}

#[test]
fn a_click_beside_a_panel_asks_it_to_close() {
    let click = |place| Offers::Layers { click: Some(place) };
    let session = Session::open(click(Where::Outside), true);
    assert_eq!(session.press_or_close(), Event::CloseRequested);
    session.end();
    let session = Session::open(click(Where::Inside), true);
    for pressed in [true, false] {
        let button = Button::Left;
        assert_eq!(
            session.press_or_close(),
            Event::PointerButton { button, pressed }
        );
    }
    session.end();
}

#[test]
fn a_desktop_without_overlays_gets_a_panel_of_one_size() {
    let session = Session::open(Offers::Windows, true);
    session.sees(&[Seen::Fixed(320, 200), OPENED, Seen::Shown]);
    assert_eq!(session.background(), Rgba::TRANSPARENT);
    session.end();
}

#[test]
fn a_window_stays_a_window_where_overlays_exist() {
    let session = Session::open(Offers::Layers { click: None }, false);
    session.sees(&[OPENED, Seen::Shown]);
    assert_eq!(session.background(), Rgba::WHITE);
    session.end();
}

fn with_clipboard(clipboard: Clipboard) -> Session {
    let session = Session::open(Offers::Clipboard(clipboard), false);
    session.sees(&[OPENED, Seen::Shown]);
    if clipboard.keyboard {
        session.focus(true);
    }
    session
}

#[test]
fn a_window_without_the_keyboard_copies_and_clears_again() {
    let session = with_clipboard(Clipboard {
        control: true,
        ..Clipboard::default()
    });
    assert!(session.copies_in_background());
    assert!(session.copy(Some(Duration::from_millis(20))));
    session.sees(&[
        Seen::Copied(Through::Control),
        Seen::Uncopied(Through::Control),
    ]);
    session.end();
}

#[test]
fn a_hidden_window_copies_in_the_background() {
    let session = with_clipboard(Clipboard {
        control: true,
        keyboard: true,
        ..Clipboard::default()
    });
    session.order(WindowCommand::Hide);
    session.sees(&[Seen::Hidden, Seen::Closed]);
    session.focus(false);
    assert!(session.copy(None));
    session.sees(&[Seen::Copied(Through::Control)]);
    assert!(session.copy(None));
    session.sees(&[
        Seen::Copied(Through::Control),
        Seen::Uncopied(Through::Control),
    ]);
    session.end();
}

#[test]
fn a_clipboard_the_desktop_retires_is_replaced_before_the_next_copy() {
    let session = with_clipboard(Clipboard {
        control: true,
        retires: true,
        ..Clipboard::default()
    });
    for _ in 0..3 {
        assert!(session.copy(Some(Duration::from_millis(1))));
        session.sees(&[
            Seen::Copied(Through::Control),
            Seen::Uncopied(Through::Control),
        ]);
    }
    session.end();
}

#[test]
fn a_window_with_the_keyboard_copies_as_the_window() {
    let session = with_clipboard(Clipboard {
        control: true,
        keyboard: true,
        ..Clipboard::default()
    });
    assert!(session.copy(None));
    session.sees(&[Seen::Copied(Through::Window)]);
    session.end();
}

#[test]
fn a_copy_replaced_by_another_app_is_given_up() {
    let session = with_clipboard(Clipboard {
        control: true,
        steals: true,
        ..Clipboard::default()
    });
    assert!(session.copy(Some(Duration::from_secs(60))));
    session.sees(&[
        Seen::Copied(Through::Control),
        Seen::Uncopied(Through::Control),
    ]);
    session.end();
}

#[test]
fn a_desktop_without_clipboard_control_says_so() {
    let session = with_clipboard(Clipboard::default());
    assert!(!session.copies_in_background());
    assert!(!session.copy(None));
    session.end();
}
