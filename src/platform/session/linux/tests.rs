use super::*;
use crate::platform::Waker;
use crate::{layout::FixedAdvance, platform::App, style::cascade::Stylist, ui::*, view::Action};
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use zbus::zvariant::Value;

const OBJECT: &str = "/org/freedesktop/login1/session/c1";
const OTHER: &str = "/org/freedesktop/login1/session/c2";

struct Manager;
#[zbus::interface(name = "org.freedesktop.login1.Manager")]
impl Manager {
    #[zbus(name = "GetSessionByPID")]
    fn session(&self, pid: u32) -> OwnedObjectPath {
        assert_eq!(pid, std::process::id());
        OBJECT.try_into().unwrap()
    }
    #[zbus(property)]
    fn preparing_for_sleep(&self) -> bool {
        false
    }
}

struct Session(bool);
#[zbus::interface(name = "org.freedesktop.login1.Session")]
impl Session {
    #[zbus(property)]
    fn active(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn locked_hint(&self) -> bool {
        self.0
    }
}

struct Bus(Child, String);
impl Bus {
    fn new() -> Self {
        let mut daemon = Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address=1"])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut address = String::new();
        BufReader::new(daemon.stdout.take().unwrap())
            .read_line(&mut address)
            .unwrap();
        Self(daemon, address.trim().to_owned())
    }
    fn builder(&self) -> Builder<'_> {
        Builder::address(self.1.as_str()).unwrap()
    }
    fn login(&self, locked: bool) -> Connection {
        self.builder()
            .name(LOGIN)
            .unwrap()
            .serve_at(PATH, Manager)
            .unwrap()
            .serve_at(OBJECT, Session(locked))
            .unwrap()
            .build()
            .unwrap()
    }
    fn watch(&self) -> (Monitor, Receiver<()>) {
        let monitor = Monitor::connect(self.builder()).unwrap();
        let (tx, rx) = mpsc::channel();
        monitor.attach(Waker(Arc::new(move || {
            let _ = tx.send(());
        })));
        (monitor, rx)
    }
}
impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn wait(rx: &Receiver<()>) {
    rx.recv_timeout(Duration::from_secs(3)).unwrap();
}

fn hint(conn: &Connection, key: &str, value: Value<'_>) {
    conn.emit_signal(
        None::<&str>,
        OBJECT,
        PROPERTIES,
        "PropertiesChanged",
        &(SESSION, HashMap::from([(key, value)]), Vec::<&str>::new()),
    )
    .unwrap();
}

#[test]
fn unavailable_manager_refuses_start_and_shutdown_revokes_jobs() {
    let bus = Bus::new();
    assert!(Monitor::connect(bus.builder()).is_err());
    let _service = bus.login(false);
    let (monitor, rx) = bus.watch();
    let gate = monitor.gate();
    assert_eq!(gate.generation(), Some(0));
    drop(monitor);
    wait(&rx);
    assert_eq!(gate.generation(), None);
}

#[derive(Default)]
struct Model(usize, usize);
#[derive(Clone)]
enum Msg {
    Reset,
    Act,
}
impl Program for Model {
    type Msg = Msg;
    fn view(&self) -> El<Msg> {
        el("button").on_click(Msg::Act).text("Continue")
    }
    fn update(&mut self, msg: Msg, _: &mut Context<Msg>) {
        match msg {
            Msg::Reset => self.0 += 1,
            Msg::Act => self.1 += 1,
        }
    }
}
fn act(rt: &mut Runtime<Model, FixedAdvance>) {
    let root = rt.view().doc.root();
    let button = rt
        .view()
        .doc
        .descendants(root)
        .into_iter()
        .find(|&n| rt.view().doc.element(n).is_some_and(|e| e.tag == "button"))
        .unwrap();
    rt.apply(vec![Action::Click(button)]);
}

#[test]
fn startup_block_preempts_input_and_repeated_locks_retire_queued_work() {
    let bus = Bus::new();
    let service = bus.login(true);
    let (monitor, rx) = bus.watch();
    wait(&rx);
    let gate = monitor.gate();
    let mut rt = Runtime::new(
        Model::default(),
        Stylist::new(Default::default()),
        FixedAdvance,
    );
    rt.watch_session(monitor, || Msg::Reset);
    assert_eq!(rt.program.0, 1);
    act(&mut rt);
    assert_eq!(rt.program.1, 0);
    service
        .emit_signal(None::<&str>, OBJECT, SESSION, "Unlock", &())
        .unwrap();
    hint(&service, "LockedHint", Value::Bool(false));
    for expected in [2, 4] {
        if expected == 4 {
            service
                .emit_signal(None::<&str>, OBJECT, SESSION, "Unlock", &())
                .unwrap();
        }
        wait(&rx);
        assert!(gate.pending());
        assert_eq!(gate.generation(), None);
        assert!(rt.advance(Duration::ZERO).session_reset);
        assert_eq!(rt.program.0, expected);
        assert!(gate.generation().is_some());
        act(&mut rt);
        let old = rt.sender();
        for _ in 0..MESSAGE_CAPACITY {
            old.send(Msg::Act).unwrap();
        }
        rt.context().after(Duration::ZERO, Msg::Act).unwrap();
        service
            .emit_signal(None::<&str>, OBJECT, SESSION, "Lock", &())
            .unwrap();
        wait(&rx);
        assert_eq!(gate.generation(), None);
        assert!(rt.task_deadline().is_some());
        assert!(rt.advance(Duration::ZERO).session_reset);
        assert!(old.send(Msg::Act).is_err());
        act(&mut rt);
        assert_eq!(rt.program.0, expected + 1);
        assert_eq!(rt.program.1, expected / 2);
    }
    rt.shutdown();
}

#[test]
fn coalesced_sleep_and_resume_invalidate_jobs_before_the_runtime_pumps() {
    let bus = Bus::new();
    let service = bus.login(false);
    let (monitor, rx) = bus.watch();
    let gate = monitor.gate();
    let initial = gate.generation().unwrap();
    for sleeping in [true, false] {
        service
            .emit_signal(None::<&str>, PATH, MANAGER, "PrepareForSleep", &(sleeping,))
            .unwrap();
        wait(&rx);
        assert_eq!(gate.generation(), None);
    }
    assert!(monitor.take());
    assert!(gate.generation().unwrap() > initial);
    assert!(!monitor.take());
}

#[test]
fn only_the_pinned_sender_and_session_can_change_the_gate() {
    let bus = Bus::new();
    let service = bus.login(false);
    let (monitor, rx) = bus.watch();
    let impostor = bus.builder().build().unwrap();
    let target = monitor
        .listener
        .as_ref()
        .unwrap()
        .connection
        .as_ref()
        .unwrap()
        .unique_name()
        .unwrap()
        .as_str();
    impostor
        .emit_signal(Some(target), OBJECT, SESSION, "Lock", &())
        .unwrap();
    service
        .emit_signal(None::<&str>, OTHER, SESSION, "Lock", &())
        .unwrap();
    hint(&service, "Active", Value::Bool(true));
    hint(&service, "Active", Value::Bool(false));
    wait(&rx);
    assert!(monitor.take() && monitor.blocked());
    hint(&service, "LockedHint", Value::Bool(true));
    wait(&rx);
    hint(&service, "Active", Value::Bool(true));
    wait(&rx);
    assert!(monitor.take() && monitor.blocked());
    hint(&service, "LockedHint", Value::Bool(false));
    wait(&rx);
    assert!(monitor.take());
    assert_eq!(monitor.gate().generation(), Some(4));
}

#[test]
fn loss_removal_or_unreadable_state_blocks_permanently() {
    for case in 0..6 {
        let mut bus = Bus::new();
        let service = bus.login(false);
        let (monitor, rx) = bus.watch();
        match case {
            0 => {
                assert!(service.release_name(LOGIN).unwrap());
            }
            1 => bus.0.kill().unwrap(),
            2 => service
                .emit_signal(
                    None::<&str>,
                    PATH,
                    MANAGER,
                    "SessionRemoved",
                    &("c1", OwnedObjectPath::try_from(OBJECT).unwrap()),
                )
                .unwrap(),
            3 => hint(&service, "Active", Value::U32(1)),
            4 => service
                .emit_signal(
                    None::<&str>,
                    OBJECT,
                    PROPERTIES,
                    "PropertiesChanged",
                    &(SESSION, HashMap::<&str, Value>::new(), vec!["LockedHint"]),
                )
                .unwrap(),
            _ => service
                .emit_signal(None::<&str>, OBJECT, SESSION, "Unlock", &(true,))
                .unwrap(),
        }
        wait(&rx);
        assert!(monitor.take() && monitor.blocked());
        if case != 1 {
            service
                .emit_signal(None::<&str>, OBJECT, SESSION, "Unlock", &())
                .unwrap();
            assert!(monitor.blocked());
        }
    }
}

#[test]
fn unlock_request_cannot_override_a_locked_hint() {
    let bus = Bus::new();
    let service = bus.login(true);
    let (monitor, rx) = bus.watch();
    wait(&rx);
    assert!(monitor.take());
    service
        .emit_signal(None::<&str>, OBJECT, SESSION, "Unlock", &())
        .unwrap();
    service
        .emit_signal(None::<&str>, PATH, MANAGER, "PrepareForSleep", &(false,))
        .unwrap();
    wait(&rx);
    assert!(monitor.take() && monitor.blocked());
    hint(&service, "LockedHint", Value::Bool(false));
    wait(&rx);
    assert!(monitor.take() && !monitor.blocked());
    assert_eq!(monitor.gate().generation(), Some(3));
}

const USER_OBJECT: &str = "/org/freedesktop/login1/user/_1000";

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.freedesktop.login1")]
enum LookupError {
    #[zbus(name = "NoSessionForPID")]
    NoSession(String),
    Denied(String),
    #[zbus(error)]
    Bus(zbus::Error),
}

struct Managed(bool);
#[zbus::interface(name = "org.freedesktop.login1.Manager")]
impl Managed {
    #[zbus(name = "GetSessionByPID")]
    fn session(&self, _pid: u32) -> Result<OwnedObjectPath, LookupError> {
        Err(if self.0 {
            LookupError::Denied("denied".into())
        } else {
            LookupError::NoSession("no session".into())
        })
    }
    #[zbus(name = "GetUserByPID")]
    fn user(&self, pid: u32) -> OwnedObjectPath {
        assert_eq!(pid, std::process::id());
        USER_OBJECT.try_into().unwrap()
    }
    #[zbus(property)]
    fn preparing_for_sleep(&self) -> bool {
        false
    }
}

struct DesktopUser(bool);
#[zbus::interface(name = "org.freedesktop.login1.User")]
impl DesktopUser {
    #[zbus(property)]
    fn display(&self) -> (String, OwnedObjectPath) {
        ("c1".into(), OBJECT.try_into().unwrap())
    }
    #[zbus(property)]
    fn sessions(&self) -> Vec<(String, OwnedObjectPath)> {
        let mut sessions = vec![("c2".into(), OTHER.try_into().unwrap())];
        if self.0 {
            sessions.push(self.display());
        }
        sessions
    }
}

struct DesktopSession(&'static str, bool, &'static str);
#[zbus::interface(name = "org.freedesktop.login1.Session")]
impl DesktopSession {
    #[zbus(property)]
    fn class(&self) -> &str {
        self.0
    }
    #[zbus(property)]
    fn remote(&self) -> bool {
        self.1
    }
    #[zbus(property, name = "Type")]
    fn kind(&self) -> &str {
        self.2
    }
    #[zbus(property)]
    fn active(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn locked_hint(&self) -> bool {
        false
    }
}

impl Bus {
    fn managed(
        &self,
        denied: bool,
        remote: bool,
        kind: &'static str,
        other: &'static str,
    ) -> Connection {
        self.display_service(
            denied,
            true,
            Some(DesktopSession("user", remote, kind)),
            other,
        )
    }

    fn display_service(
        &self,
        denied: bool,
        present: bool,
        selected: Option<DesktopSession>,
        other: &'static str,
    ) -> Connection {
        let builder = self
            .builder()
            .name(LOGIN)
            .unwrap()
            .serve_at(PATH, Managed(denied))
            .unwrap()
            .serve_at(USER_OBJECT, DesktopUser(present))
            .unwrap()
            .serve_at(OTHER, DesktopSession(other, false, "unspecified"))
            .unwrap();
        let builder = if let Some(display) = selected {
            builder.serve_at(OBJECT, display).unwrap()
        } else {
            builder
        };
        builder.build().unwrap()
    }
}

#[test]
fn managed_window_watches_the_display_and_loses_access_on_session_change() {
    for new_session in [true, false] {
        let bus = Bus::new();
        let service = bus.managed(false, false, "wayland", "manager");
        assert!(Monitor::connect(bus.builder()).is_err());
        let monitor = Monitor::connect_display(bus.builder(), true).unwrap();
        let (tx, rx) = mpsc::channel();
        monitor.attach(Waker(Arc::new(move || {
            let _ = tx.send(());
        })));
        assert_eq!(monitor.gate().generation(), Some(0));
        service
            .emit_signal(None::<&str>, OBJECT, SESSION, "Lock", &())
            .unwrap();
        wait(&rx);
        assert!(monitor.take() && monitor.blocked());
        service
            .emit_signal(None::<&str>, OBJECT, SESSION, "Unlock", &())
            .unwrap();
        wait(&rx);
        assert!(monitor.take() && !monitor.blocked());
        if new_session {
            service
                .emit_signal(
                    None::<&str>,
                    PATH,
                    MANAGER,
                    "SessionNew",
                    &("c3", OwnedObjectPath::try_from(OTHER).unwrap()),
                )
                .unwrap();
        } else {
            service
                .emit_signal(
                    None::<&str>,
                    USER_OBJECT,
                    PROPERTIES,
                    "PropertiesChanged",
                    &(
                        "org.freedesktop.login1.User",
                        HashMap::<&str, Value>::new(),
                        vec!["Display"],
                    ),
                )
                .unwrap();
        }
        wait(&rx);
        assert!(monitor.take() && monitor.blocked());
        assert_eq!(monitor.gate().generation(), None);
    }
}

#[test]
fn display_lookup_rejects_denied_remote_text_and_ambiguous_sessions() {
    for (denied, remote, kind, other) in [
        (true, false, "wayland", "manager"),
        (false, true, "x11", "manager"),
        (false, false, "tty", "manager"),
        (false, false, "wayland", "user"),
        (false, false, "wayland", "background"),
    ] {
        let bus = Bus::new();
        let _service = bus.managed(denied, remote, kind, other);
        assert!(Monitor::connect_display(bus.builder(), true).is_err());
    }
}

#[test]
fn managed_window_retires_when_its_selected_session_changes() {
    for (key, value) in [
        ("Type", Some(Value::from("tty"))),
        ("Display", Some(Value::from(":1"))),
        ("Remote", Some(Value::Bool(true))),
        ("Class", Some(Value::from("background"))),
        ("Type", None),
        ("Display", None),
    ] {
        let bus = Bus::new();
        let service = bus.managed(false, false, "x11", "manager");
        let monitor = Monitor::connect_display(bus.builder(), true).unwrap();
        let (tx, rx) = mpsc::channel();
        monitor.attach(Waker(Arc::new(move || {
            let _ = tx.send(());
        })));
        if let Some(value) = value {
            hint(&service, key, value);
        } else {
            service
                .emit_signal(
                    None::<&str>,
                    OBJECT,
                    PROPERTIES,
                    "PropertiesChanged",
                    &(SESSION, HashMap::<&str, Value>::new(), vec![key]),
                )
                .unwrap();
        }
        service
            .emit_signal(None::<&str>, PATH, MANAGER, "PrepareForSleep", &(false,))
            .unwrap();
        wait(&rx);
        assert!(monitor.take());
        assert_eq!(monitor.gate().generation(), None, "changed {key}");
        assert!(monitor.blocked());
    }
}

#[test]
fn managed_window_requires_a_readable_user_display_in_the_session_list() {
    for (listed, display) in [
        (false, Some(DesktopSession("user", false, "wayland"))),
        (true, Some(DesktopSession("greeter", false, "wayland"))),
        (true, None),
    ] {
        let bus = Bus::new();
        let _service = bus.display_service(false, listed, display, "manager");
        assert!(Monitor::connect_display(bus.builder(), true).is_err());
    }
}

#[test]
fn managed_window_retires_on_display_replacement_or_session_list_invalidation() {
    for replacement in [true, false] {
        let bus = Bus::new();
        let service = bus.managed(false, false, "x11", "manager");
        let monitor = Monitor::connect_display(bus.builder(), true).unwrap();
        let (tx, rx) = mpsc::channel();
        monitor.attach(Waker(Arc::new(move || {
            let _ = tx.send(());
        })));
        let (changed, invalid) = if replacement {
            (
                HashMap::from([(
                    "Display",
                    Value::from(("c2", OwnedObjectPath::try_from(OTHER).unwrap())),
                )]),
                Vec::new(),
            )
        } else {
            (HashMap::new(), vec!["Sessions"])
        };
        service
            .emit_signal(
                None::<&str>,
                USER_OBJECT,
                PROPERTIES,
                "PropertiesChanged",
                &(USER, changed, invalid),
            )
            .unwrap();
        service
            .emit_signal(None::<&str>, PATH, MANAGER, "PrepareForSleep", &(false,))
            .unwrap();
        wait(&rx);
        assert!(monitor.take() && monitor.blocked());
        assert_eq!(monitor.gate().generation(), None);
    }
}

#[test]
fn managed_window_retires_when_either_session_is_removed() {
    for (id, object) in [("c1", OBJECT), ("c2", OTHER)] {
        let bus = Bus::new();
        let service = bus.managed(false, false, "wayland", "manager");
        let monitor = Monitor::connect_display(bus.builder(), true).unwrap();
        let (tx, rx) = mpsc::channel();
        monitor.attach(Waker(Arc::new(move || {
            let _ = tx.send(());
        })));
        assert_eq!(monitor.gate().generation(), Some(0));
        service
            .emit_signal(
                None::<&str>,
                PATH,
                MANAGER,
                "SessionRemoved",
                &(id, OwnedObjectPath::try_from(object).unwrap()),
            )
            .unwrap();
        service
            .emit_signal(None::<&str>, PATH, MANAGER, "PrepareForSleep", &(false,))
            .unwrap();
        wait(&rx);
        assert!(monitor.take() && monitor.blocked());
        assert_eq!(monitor.gate().generation(), None);
    }
}
