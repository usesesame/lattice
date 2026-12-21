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
