use super::Settings;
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

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Desktop {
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
            (APPEARANCE, "reduced-motion") => self.reduced_motion = as_u32(value),
            (INTERFACE_SETTINGS, "enable-animations") => self.enable_animations = as_bool(value),
            (INTERFACE_SETTINGS, "cursor-blink") => self.cursor_blink = as_bool(value),
            (INTERFACE_SETTINGS, "cursor-blink-time") => self.cursor_blink_time = as_int(value),
            (INTERFACE_SETTINGS, "cursor-blink-timeout") => {
                self.cursor_blink_timeout = as_int(value)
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

const KEYS: [(&str, &str); 5] = [
    (APPEARANCE, "reduced-motion"),
    (INTERFACE_SETTINGS, "enable-animations"),
    (INTERFACE_SETTINGS, "cursor-blink"),
    (INTERFACE_SETTINGS, "cursor-blink-time"),
    (INTERFACE_SETTINGS, "cursor-blink-timeout"),
];

struct Shared {
    latest: Mutex<Option<Settings>>,
    wake: OwnedFd,
}

impl Shared {
    fn publish(&self, settings: Settings) -> bool {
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
}

impl Watcher {
    pub(crate) fn start() -> Option<Watcher> {
        let (read, write) = pipe_with(PipeFlags::CLOEXEC | PipeFlags::NONBLOCK).ok()?;
        let shared = Arc::new(Shared {
            latest: Mutex::new(None),
            wake: write,
        });
        let worker = shared.clone();
        std::thread::Builder::new()
            .name("lattice-settings".into())
            .spawn(move || watch(&worker))
            .ok()?;
        Some(Watcher { shared, read })
    }

    pub(crate) fn fd(&self) -> BorrowedFd<'_> {
        self.read.as_fd()
    }

    pub(crate) fn take(&mut self) -> Option<Settings> {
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

fn watch(shared: &Shared) {
    let Ok(conn) = zbus::blocking::Connection::session() else {
        return;
    };
    let Ok(proxy) = proxy(&conn) else {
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
    if desktop != Desktop::default() && !shared.publish(desktop.settings()) {
        return;
    }
    for message in changes {
        let Ok((namespace, key, value)) =
            message.body().deserialize::<(String, String, OwnedValue)>()
        else {
            continue;
        };
        if desktop.set(&namespace, &key, &value) && !shared.publish(desktop.settings()) {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
