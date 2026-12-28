#![cfg(target_os = "linux")]

use latticeui::platform::shell::{TrayConfig, create_tray};
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};
use zbus::blocking::{Connection, connection::Builder, fdo::DBusProxy};

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const PATIENCE: Duration = Duration::from_secs(5);

struct Watcher(Sender<String>);

#[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
impl Watcher {
    fn register_status_notifier_item(&self, name: &str) {
        self.0.send(name.to_owned()).unwrap();
    }
}

struct Bus {
    daemon: Child,
    address: String,
}

impl Bus {
    fn start() -> Self {
        let mut daemon = Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address=1"])
            .stdout(Stdio::piped())
            .spawn()
            .expect("dbus-daemon must be installed to run this test");
        let mut address = String::new();
        BufReader::new(daemon.stdout.take().unwrap())
            .read_line(&mut address)
            .unwrap();
        let address = address.trim().to_owned();
        Self { daemon, address }
    }

    fn bar(&self) -> (Connection, Receiver<String>) {
        let (sent, names) = mpsc::channel();
        let bar = Builder::address(self.address.as_str())
            .unwrap()
            .serve_at("/StatusNotifierWatcher", Watcher(sent))
            .unwrap()
            .name(WATCHER)
            .unwrap()
            .build()
            .unwrap();
        (bar, names)
    }
}

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}

#[test]
fn the_icon_returns_when_the_bar_restarts_and_leaves_with_its_handle() {
    let bus = Bus::start();
    unsafe { std::env::set_var("DBUS_SESSION_BUS_ADDRESS", &bus.address) };
    let (first, names) = bus.bar();
    let config = TrayConfig {
        app_id: "dev.lattice.harbour".into(),
        title: "Harbour".into(),
        tooltip: "Harbour".into(),
    };
    let tray = create_tray(config, |_| {}).unwrap();
    let name = names.recv_timeout(PATIENCE).unwrap();

    for _ in 0..2 {
        first.release_name(WATCHER).unwrap();
        let (bar, names) = bus.bar();
        assert_eq!(names.recv_timeout(PATIENCE).as_ref(), Ok(&name));
        bar.release_name(WATCHER).unwrap();
    }

    drop(tray);
    let owners = DBusProxy::new(&first).unwrap();
    let name = zbus::names::BusName::try_from(name.as_str()).unwrap();
    let start = Instant::now();
    while owners.name_has_owner(name.clone()).unwrap() {
        assert!(start.elapsed() < PATIENCE, "the tray stayed on the bus");
        std::thread::yield_now();
    }
}
