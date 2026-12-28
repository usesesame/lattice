#![cfg(target_os = "linux")]

use latticeui::platform::shell::{TrayConfig, TrayPicture, TrayReport, create_tray};
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};
use zbus::blocking::{Connection, Proxy, connection::Builder, fdo::DBusProxy};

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
fn the_icon_follows_the_bar_and_leaves_with_its_handle() {
    let bus = Bus::start();
    unsafe { std::env::set_var("DBUS_SESSION_BUS_ADDRESS", &bus.address) };
    let config = TrayConfig {
        app_id: "dev.lattice.harbour".into(),
        title: "Harbour".into(),
        tooltip: "Harbour".into(),
        pictures: vec![TrayPicture::from_rgba(1, &[10, 20, 30, 40])],
        ..TrayConfig::default()
    };
    let (sent, reports) = mpsc::channel();
    let tray = create_tray(config, move |report| sent.send(report).unwrap()).unwrap();
    let shown = || reports.recv_timeout(PATIENCE);
    assert_eq!(shown(), Ok(TrayReport::Shown(false)));

    let mut name = None;
    for _ in 0..3 {
        let (bar, names) = bus.bar();
        let icon = names.recv_timeout(PATIENCE).unwrap();
        assert_eq!(name.get_or_insert(icon.clone()), &icon);
        assert_eq!(shown(), Ok(TrayReport::Shown(true)));
        bar.release_name(WATCHER).unwrap();
        assert_eq!(shown(), Ok(TrayReport::Shown(false)));
    }

    let name = name.unwrap();
    let visitor = Builder::address(bus.address.as_str())
        .unwrap()
        .build()
        .unwrap();
    let item = Proxy::new(
        &visitor,
        name.as_str(),
        "/StatusNotifierItem",
        "org.kde.StatusNotifierItem",
    )
    .unwrap();
    let pictures: Vec<(i32, i32, Vec<u8>)> = item.get_property("IconPixmap").unwrap();
    assert_eq!(pictures, [(1, 1, vec![40, 10, 20, 30])]);
    assert_eq!(item.get_property::<String>("IconName").unwrap(), "");
    type Tip = (String, Vec<(i32, i32, Vec<u8>)>, String, String);
    let (_, _, title, more) = item.get_property::<Tip>("ToolTip").unwrap();
    assert_eq!((title.as_str(), more.as_str()), ("Harbour", ""));

    drop(tray);
    let owners = DBusProxy::new(&visitor).unwrap();
    let name = zbus::names::BusName::try_from(name.as_str()).unwrap();
    let start = Instant::now();
    while owners.name_has_owner(name.clone()).unwrap() {
        assert!(start.elapsed() < PATIENCE, "the tray stayed on the bus");
        std::thread::yield_now();
    }
}
