use super::title_bar::parse_layout;
use super::{App, Event, Reply, Settings, WindowButtons};
use crate::motion::blink::BlinkSettings;
use rustix::fd::{AsFd, BorrowedFd, OwnedFd};
use rustix::pipe::{PipeFlags, pipe_with};
use std::sync::{Arc, Mutex};
use zbus::zvariant::{OwnedValue, Value};

const DESTINATION: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const INTERFACE: &str = "org.freedesktop.portal.Settings";
pub(crate) const APPEARANCE: &str = "org.freedesktop.appearance";
pub(crate) const INTERFACE_SETTINGS: &str = "org.gnome.desktop.interface";
const WINDOW_MANAGER: &str = "org.gnome.desktop.wm.preferences";

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Desktop {
    dark: Option<bool>,
    buttons: Option<WindowButtons>,
    pub reduced_motion: Option<u32>,
    pub enable_animations: Option<bool>,
    pub cursor_blink: Option<bool>,
    pub cursor_blink_time: Option<i64>,
    pub cursor_blink_timeout: Option<i64>,
}

impl Desktop {
    pub(crate) fn settings(&self) -> Settings {
        let reduced_motion = match self.reduced_motion {
            Some(v) => v == 1,
            None => self.enable_animations == Some(false),
        };
        Settings {
            reduced_motion,
            blink: BlinkSettings::from_desktop(
                self.cursor_blink,
                self.cursor_blink_time,
                self.cursor_blink_timeout,
            ),
        }
    }

    pub(crate) fn set(&mut self, namespace: &str, key: &str, value: &Value<'_>) -> bool {
        let value = unwrap(value);
        let before = *self;
        match (namespace, key) {
            (APPEARANCE, "color-scheme") => self.dark = Some(matches!(value, Value::U32(1))),
            (APPEARANCE, "reduced-motion") => self.reduced_motion = as_u32(value),
            (INTERFACE_SETTINGS, "enable-animations") => self.enable_animations = as_bool(value),
            (INTERFACE_SETTINGS, "cursor-blink") => self.cursor_blink = as_bool(value),
            (INTERFACE_SETTINGS, "cursor-blink-time") => self.cursor_blink_time = as_int(value),
            (INTERFACE_SETTINGS, "cursor-blink-timeout") => {
                self.cursor_blink_timeout = as_int(value)
            }
            (WINDOW_MANAGER, "button-layout") => {
                self.buttons = as_str(value).and_then(parse_layout)
            }
            _ => return false,
        }
        *self != before
    }
}

fn unwrap<'a>(value: &'a Value<'a>) -> &'a Value<'a> {
    let mut v = value;
    for _ in 0..4 {
        match v {
            Value::Value(inner) => v = inner,
            _ => break,
        }
    }
    v
}

fn as_u32(value: &Value<'_>) -> Option<u32> {
    match value {
        Value::U32(v) => Some(*v),
        Value::U8(v) => Some(u32::from(*v)),
        Value::U16(v) => Some(u32::from(*v)),
        Value::I32(v) => u32::try_from(*v).ok(),
        _ => None,
    }
}

fn as_bool(value: &Value<'_>) -> Option<bool> {
    match value {
        Value::Bool(v) => Some(*v),
        _ => None,
    }
}

fn as_int(value: &Value<'_>) -> Option<i64> {
    match value {
        Value::I32(v) => Some(i64::from(*v)),
        Value::U32(v) => Some(i64::from(*v)),
        Value::I64(v) => Some(*v),
        Value::U16(v) => Some(i64::from(*v)),
        Value::I16(v) => Some(i64::from(*v)),
        _ => None,
    }
}

fn as_str<'a>(value: &'a Value<'_>) -> Option<&'a str> {
    match value {
        Value::Str(v) => Some(v.as_str()),
        _ => None,
    }
}

const KEYS: [(&str, &str); 7] = [
    (APPEARANCE, "color-scheme"),
    (APPEARANCE, "reduced-motion"),
    (INTERFACE_SETTINGS, "enable-animations"),
    (INTERFACE_SETTINGS, "cursor-blink"),
    (INTERFACE_SETTINGS, "cursor-blink-time"),
    (INTERFACE_SETTINGS, "cursor-blink-timeout"),
    (WINDOW_MANAGER, "button-layout"),
];

struct Shared {
    latest: Mutex<Option<Desktop>>,
    wake: OwnedFd,
}

impl Shared {
    fn publish(&self, settings: Desktop) -> bool {
        *self.latest.lock().unwrap_or_else(|e| e.into_inner()) = Some(settings);
        !matches!(
            rustix::io::write(&self.wake, &[1]),
            Err(e) if e != rustix::io::Errno::AGAIN
        )
    }
}

pub(crate) struct Watcher {
    shared: Arc<Shared>,
    read: OwnedFd,
    last_dark: Option<bool>,
    buttons: Option<WindowButtons>,
}

impl Watcher {
    pub(crate) fn start() -> Option<Watcher> {
        Watcher::start_with(zbus::blocking::Connection::session)
    }

    fn start_with(
        connect: impl FnOnce() -> zbus::Result<zbus::blocking::Connection> + Send + 'static,
    ) -> Option<Watcher> {
        let (read, write) = pipe_with(PipeFlags::CLOEXEC | PipeFlags::NONBLOCK).ok()?;
        let shared = Arc::new(Shared {
            latest: Mutex::new(None),
            wake: write,
        });
        let worker = shared.clone();
        std::thread::Builder::new()
            .name("lattice-settings".into())
            .spawn(move || {
                if let Ok(conn) = connect() {
                    watch(&conn, &worker);
                }
            })
            .ok()?;
        Some(Watcher {
            shared,
            read,
            last_dark: None,
            buttons: None,
        })
    }

    pub(crate) fn fd(&self) -> BorrowedFd<'_> {
        self.read.as_fd()
    }

    pub(crate) fn buttons(&self) -> Option<WindowButtons> {
        self.buttons
    }

    pub(crate) fn dispatch(&mut self, app: &mut dyn App, reply: &mut Reply) {
        if reply.close {
            return;
        }
        let Some(desktop) = self.take() else {
            return;
        };
        self.buttons = desktop.buttons;
        let mut merge = |next: Reply| {
            reply.session_reset |= next.session_reset;
            reply.redraw |= next.redraw;
            reply.close |= next.close;
            reply.cursor = next.cursor.or(reply.cursor);
        };
        if let Some(dark) = desktop.dark
            && self.last_dark != Some(dark)
        {
            self.last_dark = Some(dark);
            let theme = app.system_theme_changed(dark);
            merge(theme);
            if theme.close {
                return;
            }
        }
        merge(app.event(&Event::Settings(desktop.settings())));
    }

    fn take(&mut self) -> Option<Desktop> {
        let mut buf = [0u8; 64];
        while matches!(rustix::io::read(&self.read, &mut buf), Ok(n) if n > 0) {}
        self.shared
            .latest
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
    }
}

fn read_one(proxy: &zbus::blocking::Proxy<'_>, namespace: &str, key: &str) -> Option<OwnedValue> {
    proxy
        .call::<_, _, OwnedValue>("ReadOne", &(namespace, key))
        .or_else(|_| proxy.call::<_, _, OwnedValue>("Read", &(namespace, key)))
        .ok()
}

fn proxy(conn: &zbus::blocking::Connection) -> zbus::Result<zbus::blocking::Proxy<'static>> {
    zbus::blocking::proxy::Builder::<zbus::blocking::Proxy<'static>>::new(conn)
        .destination(DESTINATION)?
        .path(PATH)?
        .interface(INTERFACE)?
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
}

fn watch(conn: &zbus::blocking::Connection, shared: &Shared) {
    let Ok(proxy) = proxy(conn) else {
        return;
    };
    let Ok(changes) = proxy.receive_signal("SettingChanged") else {
        return;
    };
    let mut desktop = Desktop::default();
    for (namespace, key) in KEYS {
        if let Some(v) = read_one(&proxy, namespace, key) {
            desktop.set(namespace, key, &v);
        }
    }
    if desktop != Desktop::default() && !shared.publish(desktop) {
        return;
    }
    for message in changes {
        let Ok((namespace, key, value)) =
            message.body().deserialize::<(String, String, OwnedValue)>()
        else {
            continue;
        };
        if desktop.set(&namespace, &key, &value) && !shared.publish(desktop) {
            return;
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::platform::title_bar::{Notice, Support, window_buttons};
    use crate::platform::{TitleBarState, WindowCommand};

    #[test]
    fn reduced_motion_key_wins_over_enable_animations() {
        let mut d = Desktop::default();
        assert!(!d.settings().reduced_motion);
        d.set(INTERFACE_SETTINGS, "enable-animations", &Value::Bool(false));
        assert!(d.settings().reduced_motion);
        d.set(APPEARANCE, "reduced-motion", &Value::U32(0));
        assert!(!d.settings().reduced_motion);
        d.set(APPEARANCE, "reduced-motion", &Value::U32(1));
        assert!(d.settings().reduced_motion);
    }

    #[test]
    fn unknown_values_count_as_no_preference() {
        let mut d = Desktop::default();
        d.set(APPEARANCE, "reduced-motion", &Value::U32(7));
        assert!(!d.settings().reduced_motion);
        d.set(APPEARANCE, "reduced-motion", &Value::from("reduce"));
        assert_eq!(d.reduced_motion, None);
        assert!(!d.settings().reduced_motion);
        assert!(!d.set("org.example", "reduced-motion", &Value::U32(1)));
    }

    #[test]
    fn nested_variants_from_the_old_read_method_unwrap() {
        let mut d = Desktop::default();
        let inner = Value::Value(Box::new(Value::Value(Box::new(Value::U32(1)))));
        d.set(APPEARANCE, "reduced-motion", &inner);
        assert!(d.settings().reduced_motion);
    }

    pub(in crate::platform) struct Bus {
        daemon: std::process::Child,
        dir: std::path::PathBuf,
    }

    impl Bus {
        pub(in crate::platform) fn signal(&self, name: &str) {
            let command = format!("kill -{name} {}", self.daemon.id());
            let sent = std::process::Command::new("sh")
                .args(["-c", &command])
                .status();
            assert!(sent.unwrap().success());
        }
    }

    impl Drop for Bus {
        fn drop(&mut self) {
            let _ = self.daemon.kill();
            let _ = self.daemon.wait();
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    pub(in crate::platform) fn private_bus() -> (Bus, String) {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let index = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("lattice-settings-{}-{index}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("bus folder");
        let socket = dir.join("bus");
        let address = format!("unix:path={}", socket.display());
        let config = dir.join("bus.conf");
        let rules = format!(
            r#"<busconfig><type>session</type><listen>{address}</listen>
            <policy context="default">
            <allow send_destination="*" eavesdrop="true"/>
            <allow eavesdrop="true"/>
            <allow own="*"/>
            </policy></busconfig>"#
        );
        std::fs::write(&config, rules).expect("bus rules without installed services");
        let daemon = std::process::Command::new("dbus-daemon")
            .args(["--nofork", &format!("--config-file={}", config.display())])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("dbus-daemon must be installed to run this test");
        let bus = Bus { daemon, dir };
        let start = std::time::Instant::now();
        while std::os::unix::net::UnixStream::connect(&socket).is_err() {
            assert!(start.elapsed().as_secs() < 10, "dbus-daemon did not start");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        (bus, address)
    }

    pub(in crate::platform) fn connect(address: &str) -> zbus::blocking::Connection {
        zbus::blocking::connection::Builder::address(address)
            .and_then(|b| b.build())
            .expect("connect to the private bus")
    }

    #[test]
    fn the_private_bus_starts_no_installed_service() {
        let (_bus, address) = private_bus();
        let reply = connect(&address)
            .call_method(
                Some("org.freedesktop.DBus"),
                "/org/freedesktop/DBus",
                Some("org.freedesktop.DBus"),
                "ListActivatableNames",
                &(),
            )
            .unwrap();
        let names: Vec<String> = reply.body().deserialize().unwrap();
        assert_eq!(names, ["org.freedesktop.DBus"]);
    }

    fn emit(conn: &zbus::blocking::Connection, namespace: &str, key: &str, value: Value<'_>) {
        conn.emit_signal(
            None::<&str>,
            PATH,
            INTERFACE,
            "SettingChanged",
            &(namespace, key, value),
        )
        .expect("emit");
    }

    fn wait_for(watcher: &mut Watcher, mut done: impl FnMut(&Settings) -> bool) -> Settings {
        let start = std::time::Instant::now();
        loop {
            if let Some(s) = watcher.take().map(|d| d.settings())
                && done(&s)
            {
                return s;
            }
            assert!(start.elapsed().as_secs() < 10, "no settings arrived");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    struct AppearancePortal;

    #[zbus::interface(name = "org.freedesktop.portal.Settings")]
    impl AppearancePortal {
        fn read_one(&self, namespace: &str, key: &str) -> OwnedValue {
            OwnedValue::from(u32::from((namespace, key) == (APPEARANCE, "color-scheme")))
        }
    }

    #[derive(Default)]
    struct ThemeProbe {
        themes: Vec<bool>,
        settings: Vec<Settings>,
        title_bars: Vec<TitleBarState>,
    }

    impl App for ThemeProbe {
        fn title_bar_changed(&mut self, state: TitleBarState) {
            self.title_bars.push(state);
        }

        fn system_theme_changed(&mut self, dark: bool) -> Reply {
            self.themes.push(dark);
            Reply {
                redraw: true,
                ..Default::default()
            }
        }

        fn event(&mut self, event: &Event) -> Reply {
            let Event::Settings(s) = event else {
                panic!("expected desktop settings")
            };
            self.settings.push(*s);
            Reply {
                session_reset: true,
                ..Default::default()
            }
        }

        fn draw(&mut self, _: &mut crate::raster::Canvas) -> Vec<crate::raster::PixelRect> {
            unreachable!()
        }

        fn clipboard(&mut self) -> Vec<crate::platform::ClipboardRequest> {
            unreachable!()
        }

        fn accessibility(&mut self, _: &str, _: bool) -> accesskit::TreeUpdate {
            unreachable!()
        }

        fn text_input(&mut self) -> Option<crate::platform::ime::TextInput> {
            unreachable!()
        }

        fn tick(&mut self, _: std::time::Instant) -> Reply {
            unreachable!()
        }

        fn wake(&mut self) -> Option<std::time::Instant> {
            unreachable!()
        }
    }

    #[test]
    fn only_a_dark_portal_preference_selects_dark() {
        let mut desktop = Desktop::default();
        for fallback in [
            Value::U32(0),
            Value::U32(2),
            Value::U32(42),
            Value::I32(1),
            Value::Bool(true),
        ] {
            desktop.set(
                APPEARANCE,
                "color-scheme",
                &Value::Value(Box::new(Value::U32(1))),
            );
            assert_eq!(desktop.dark, Some(true));
            desktop.set(APPEARANCE, "color-scheme", &fallback);
            assert_eq!(desktop.dark, Some(false));
        }
    }

    #[test]
    fn portal_theme_reaches_the_app_at_startup_and_on_change() {
        let (_bus, address) = private_bus();
        let portal = zbus::blocking::connection::Builder::address(address.as_str())
            .unwrap()
            .name(DESTINATION)
            .unwrap()
            .serve_at(PATH, AppearancePortal)
            .unwrap()
            .build()
            .unwrap();
        let impostor = connect(&address);
        let mut watcher = Watcher::start_with(move || Ok(connect(&address))).unwrap();
        let mut app = ThemeProbe::default();
        let mut receive = |done: &dyn Fn(&ThemeProbe) -> bool, expected: &[bool]| {
            let start = std::time::Instant::now();
            let mut reply = Reply {
                cursor: Some(crate::platform::Cursor::Text),
                ..Default::default()
            };
            while !done(&app) {
                watcher.dispatch(&mut app, &mut reply);
                assert!(start.elapsed().as_secs() < 5, "no portal update");
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            assert_eq!(app.themes, expected);
            assert!(reply.session_reset);
            assert_eq!(reply.cursor, Some(crate::platform::Cursor::Text));
            reply
        };
        assert!(receive(&|a| !a.settings.is_empty(), &[true]).redraw);
        emit(&impostor, APPEARANCE, "color-scheme", Value::U32(2));
        emit(&portal, APPEARANCE, "reduced-motion", Value::U32(1));
        assert!(!receive(&|a| a.settings.last().unwrap().reduced_motion, &[true]).redraw);
        emit(&portal, APPEARANCE, "color-scheme", Value::U32(2));
        assert!(receive(&|a| a.themes.len() == 2, &[true, false]).redraw);
        emit(&portal, APPEARANCE, "color-scheme", Value::U32(1));
        receive(&|a| a.themes.len() == 3, &[true, false, true]);
        emit(&portal, APPEARANCE, "color-scheme", Value::from("dark"));
        receive(&|a| a.themes.len() == 4, &[true, false, true, false]);
    }

    #[test]
    fn only_the_portal_can_change_a_setting() {
        let (_bus, address) = private_bus();
        let portal = connect(&address);
        portal.object_server();
        portal
            .request_name(DESTINATION)
            .expect("own the portal name");
        let impostor = connect(&address);
        let for_watcher = address.clone();
        let mut watcher = Watcher::start_with(move || {
            zbus::blocking::connection::Builder::address(for_watcher.as_str())?.build()
        })
        .expect("watcher");
        let start = std::time::Instant::now();
        loop {
            emit(
                &portal,
                INTERFACE_SETTINGS,
                "cursor-blink-time",
                Value::I32(900),
            );
            std::thread::sleep(std::time::Duration::from_millis(50));
            if watcher
                .take()
                .is_some_and(|s| (s.settings().blink.period - 0.9).abs() < 1e-9)
            {
                break;
            }
            assert!(
                start.elapsed().as_secs() < 10,
                "the watcher never subscribed"
            );
        }
        emit(&impostor, APPEARANCE, "reduced-motion", Value::U32(1));
        emit(
            &impostor,
            INTERFACE_SETTINGS,
            "cursor-blink",
            Value::Bool(false),
        );
        emit(
            &portal,
            INTERFACE_SETTINGS,
            "cursor-blink-time",
            Value::I32(1000),
        );
        let s = wait_for(&mut watcher, |s| (s.blink.period - 1.0).abs() < 1e-9);
        assert!(!s.reduced_motion);
        assert!(s.blink.enabled);
        emit(&portal, APPEARANCE, "reduced-motion", Value::U32(1));
        let s = wait_for(&mut watcher, |s| s.reduced_motion);
        assert!(s.blink.enabled);

        portal
            .release_name(DESTINATION)
            .expect("give up the portal name");
        let next = connect(&address);
        next.object_server();
        next.request_name(DESTINATION).expect("own the portal name");
        emit(
            &portal,
            INTERFACE_SETTINGS,
            "cursor-blink",
            Value::Bool(false),
        );
        emit(
            &next,
            INTERFACE_SETTINGS,
            "cursor-blink-time",
            Value::I32(1100),
        );
        let s = wait_for(&mut watcher, |s| (s.blink.period - 1.1).abs() < 1e-9);
        assert!(s.blink.enabled, "the old owner no longer counts");
    }

    #[test]
    fn only_a_text_layout_moves_the_window_buttons() {
        let mut d = Desktop::default();
        let close = Some(WindowButtons::new([], [WindowCommand::Close]));
        for (value, expected) in [
            (Value::from("appmenu:close"), close),
            (Value::U32(3), None),
            (Value::Value(Box::new(Value::from(":close"))), close),
            (Value::from("close"), None),
            (Value::from(":"), Some(WindowButtons::new([], []))),
            (Value::from(vec!["close"]), None),
        ] {
            d.set(WINDOW_MANAGER, "button-layout", &value);
            assert_eq!(d.buttons, expected, "{value:?}");
        }
        assert!(!d.set(INTERFACE_SETTINGS, "button-layout", &Value::from(":close")));
        assert!(!d.set(WINDOW_MANAGER, "button-layout", &Value::from(false)));
    }

    #[test]
    fn a_late_button_layout_reaches_the_app_once() {
        let (_bus, address) = private_bus();
        let portal = zbus::blocking::connection::Builder::address(address.as_str())
            .unwrap()
            .name(DESTINATION)
            .unwrap()
            .serve_at(PATH, AppearancePortal)
            .unwrap()
            .build()
            .unwrap();
        let mut watcher = Watcher::start_with(move || Ok(connect(&address))).unwrap();
        let mut app = ThemeProbe::default();
        let mut notice = Notice::default();
        let support = Support {
            minimize: false,
            maximize: true,
            title_bar: false,
        };
        let mut settle = |marker: Option<i32>, expected: &[WindowButtons]| {
            if let Some(ms) = marker {
                emit(
                    &portal,
                    INTERFACE_SETTINGS,
                    "cursor-blink-time",
                    Value::I32(ms),
                );
            }
            let start = std::time::Instant::now();
            let arrived = |app: &ThemeProbe| {
                app.settings.last().is_some_and(|s| {
                    marker.is_none_or(|ms| (s.blink.period - f64::from(ms) / 1000.0).abs() < 1e-9)
                })
            };
            while !arrived(&app) {
                watcher.dispatch(&mut app, &mut Reply::default());
                for _ in 0..2 {
                    let state = TitleBarState {
                        buttons: window_buttons(watcher.buttons(), support),
                        ..Default::default()
                    };
                    notice.tell(&mut app, state);
                }
                assert!(start.elapsed().as_secs() < 5, "no portal update");
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            let told: Vec<_> = app.title_bars.iter().map(|state| state.buttons).collect();
            assert_eq!(told, expected);
        };
        let layout = |text: &'static str| {
            emit(&portal, WINDOW_MANAGER, "button-layout", Value::from(text));
        };
        let (maximize, close) = (WindowCommand::ToggleMaximize, WindowCommand::Close);
        let usual = WindowButtons::new([], [maximize, close]);
        let left = WindowButtons::new([close], [maximize]);
        settle(None, &[usual]);
        layout("close:minimize,maximize");
        settle(Some(700), &[usual, left]);
        layout("close:maximize,minimize");
        layout("close:maximize");
        settle(Some(800), &[usual, left]);
        layout("close:minimize:maximize");
        settle(Some(900), &[usual, left, usual]);
    }

    #[test]
    fn hostile_blink_values_are_clamped() {
        let mut d = Desktop::default();
        d.set(INTERFACE_SETTINGS, "cursor-blink-time", &Value::I32(1));
        d.set(
            INTERFACE_SETTINGS,
            "cursor-blink-timeout",
            &Value::I32(i32::MAX),
        );
        let b = d.settings().blink;
        assert!(b.period >= 0.1);
        assert!(b.timeout.is_finite());
        d.set(INTERFACE_SETTINGS, "cursor-blink", &Value::Bool(false));
        assert!(!d.settings().blink.enabled);
    }
}
