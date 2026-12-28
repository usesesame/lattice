#[cfg(target_os = "linux")]
use super::hyprland::{self, Hyprland};
use super::{ShellError, validate_app_id};
use std::time::Duration;

pub const DEFAULT_QUICK_ACCESS_SHORTCUT: &str = "Ctrl+Alt+S";
pub const BLUR_GRACE: Duration = Duration::from_millis(1200);
pub const BLUR_POINTER_LINGER: Duration = Duration::from_secs(8);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlurStep {
    Wait,
    Hide,
    Stop,
}

pub fn blur_step(
    lost_for: Duration,
    focused: bool,
    visible: bool,
    pointer_inside: bool,
) -> BlurStep {
    if focused || !visible {
        return BlurStep::Stop;
    }
    let allowed = if pointer_inside {
        BLUR_POINTER_LINGER
    } else {
        BLUR_GRACE
    };
    if lost_for >= allowed {
        BlurStep::Hide
    } else {
        BlurStep::Wait
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ShortcutModifiers {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub super_key: bool,
}

impl ShortcutModifiers {
    pub fn has_primary(self) -> bool {
        self.ctrl || self.alt || self.super_key
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShortcutKey {
    Letter(char),
    Digit(char),
    Function(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QuickAccessShortcut {
    pub modifiers: ShortcutModifiers,
    pub key: ShortcutKey,
}

impl QuickAccessShortcut {
    pub fn to_xdg_trigger(self) -> String {
        let mut out = String::new();
        if self.modifiers.ctrl {
            out.push_str("CTRL+");
        }
        if self.modifiers.alt {
            out.push_str("ALT+");
        }
        if self.modifiers.shift {
            out.push_str("SHIFT+");
        }
        if self.modifiers.super_key {
            out.push_str("LOGO+");
        }
        match self.key {
            ShortcutKey::Letter(c) => out.push(c.to_ascii_lowercase()),
            ShortcutKey::Digit(d) => out.push(d),
            ShortcutKey::Function(n) => out.push_str(&format!("F{n}")),
        }
        out
    }

    #[cfg(target_os = "linux")]
    pub(super) fn to_hyprland_parts(self) -> (u32, String) {
        let held = self.modifiers;
        let mask = [
            (held.shift, 1),
            (held.ctrl, 4),
            (held.alt, 8),
            (held.super_key, 64),
        ];
        let key = match self.key {
            ShortcutKey::Letter(c) => c.to_ascii_uppercase().to_string(),
            ShortcutKey::Digit(d) => d.to_string(),
            ShortcutKey::Function(n) => format!("F{n}"),
        };
        (
            mask.into_iter()
                .filter_map(|(on, bit)| on.then_some(bit))
                .sum(),
            key,
        )
    }

    #[cfg(target_os = "linux")]
    pub(super) fn to_hyprland(self) -> String {
        let held = self.modifiers;
        let mut names: Vec<_> = [
            (held.super_key, "SUPER"),
            (held.ctrl, "CTRL"),
            (held.alt, "ALT"),
            (held.shift, "SHIFT"),
        ]
        .into_iter()
        .filter_map(|(on, name)| on.then_some(name))
        .collect();
        let key = self.to_hyprland_parts().1;
        names.push(&key);
        names.join(" + ")
    }

    pub fn to_win32_parts(self) -> (u32, u32) {
        let mut mods = 0x4000u32;
        if self.modifiers.alt {
            mods |= 0x0001;
        }
        if self.modifiers.ctrl {
            mods |= 0x0002;
        }
        if self.modifiers.shift {
            mods |= 0x0004;
        }
        if self.modifiers.super_key {
            mods |= 0x0008;
        }
        let vk = match self.key {
            ShortcutKey::Letter(c) => u32::from(c.to_ascii_uppercase() as u8),
            ShortcutKey::Digit(d) => u32::from(d as u8),
            ShortcutKey::Function(n) => 0x70 + u32::from(n.clamp(1, 12) - 1),
        };
        (mods, vk)
    }

    pub fn to_macos_carbon_parts(self) -> Option<(u32, u32)> {
        let mut mods = 0u32;
        if self.modifiers.super_key {
            mods |= 1 << 8;
        }
        if self.modifiers.shift {
            mods |= 1 << 9;
        }
        if self.modifiers.alt {
            mods |= 1 << 11;
        }
        if self.modifiers.ctrl {
            mods |= 1 << 12;
        }
        let key_code = match self.key {
            ShortcutKey::Letter(c) => match c.to_ascii_uppercase() {
                'A' => 0x00,
                'S' => 0x01,
                'D' => 0x02,
                'F' => 0x03,
                'H' => 0x04,
                'G' => 0x05,
                'Z' => 0x06,
                'X' => 0x07,
                'C' => 0x08,
                'V' => 0x09,
                'B' => 0x0B,
                'Q' => 0x0C,
                'W' => 0x0D,
                'E' => 0x0E,
                'R' => 0x0F,
                'Y' => 0x10,
                'T' => 0x11,
                'O' => 0x1F,
                'U' => 0x20,
                'I' => 0x22,
                'P' => 0x23,
                'L' => 0x25,
                'J' => 0x26,
                'K' => 0x28,
                'N' => 0x2D,
                'M' => 0x2E,
                _ => return None,
            },
            ShortcutKey::Digit(d) => match d {
                '1' => 0x12,
                '2' => 0x13,
                '3' => 0x14,
                '4' => 0x15,
                '6' => 0x16,
                '5' => 0x17,
                '9' => 0x19,
                '7' => 0x1A,
                '8' => 0x1C,
                '0' => 0x1D,
                _ => return None,
            },
            ShortcutKey::Function(n) => match n {
                1 => 0x7A,
                2 => 0x78,
                3 => 0x63,
                4 => 0x76,
                5 => 0x60,
                6 => 0x61,
                7 => 0x62,
                8 => 0x64,
                9 => 0x65,
                10 => 0x6D,
                11 => 0x67,
                12 => 0x6F,
                _ => return None,
            },
        };
        Some((mods, key_code))
    }
}

pub fn parse_shortcut(raw: &str) -> Result<QuickAccessShortcut, ShellError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 64 {
        return Err(ShellError::InvalidInput(
            "shortcut must be 1 to 64 characters",
        ));
    }
    let mut modifiers = ShortcutModifiers::default();
    let mut key: Option<ShortcutKey> = None;
    for part in trimmed.split('+') {
        let token = part.trim();
        if token.is_empty() {
            return Err(ShellError::InvalidInput("empty token in shortcut"));
        }
        match token.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => {
                if modifiers.ctrl {
                    return Err(ShellError::InvalidInput("duplicate Ctrl modifier"));
                }
                modifiers.ctrl = true;
            }
            "alt" | "option" => {
                if modifiers.alt {
                    return Err(ShellError::InvalidInput("duplicate Alt modifier"));
                }
                modifiers.alt = true;
            }
            "shift" => {
                if modifiers.shift {
                    return Err(ShellError::InvalidInput("duplicate Shift modifier"));
                }
                modifiers.shift = true;
            }
            "super" | "meta" | "cmd" | "command" | "win" => {
                if modifiers.super_key {
                    return Err(ShellError::InvalidInput("duplicate Super modifier"));
                }
                modifiers.super_key = true;
            }
            _ => {
                if key.is_some() {
                    return Err(ShellError::InvalidInput(
                        "shortcut may specify only one key",
                    ));
                }
                key = Some(parse_key_token(token)?);
            }
        }
    }
    if !modifiers.has_primary() {
        return Err(ShellError::Rejected(
            "global shortcut requires Ctrl, Alt, or Super modifier",
        ));
    }
    let Some(key) = key else {
        return Err(ShellError::InvalidInput("shortcut is missing a key"));
    };
    Ok(QuickAccessShortcut { modifiers, key })
}

fn parse_key_token(token: &str) -> Result<ShortcutKey, ShellError> {
    let bytes = token.as_bytes();
    if bytes.len() == 1 {
        let ch = bytes[0] as char;
        if ch.is_ascii_alphabetic() {
            return Ok(ShortcutKey::Letter(ch.to_ascii_uppercase()));
        }
        if ch.is_ascii_digit() {
            return Ok(ShortcutKey::Digit(ch));
        }
    }
    if let Some(num) = token.strip_prefix('F').or_else(|| token.strip_prefix('f'))
        && let Ok(n) = num.parse::<u8>()
        && (1..=12).contains(&n)
    {
        return Ok(ShortcutKey::Function(n));
    }
    Err(ShellError::InvalidInput(
        "unsupported key in global shortcut",
    ))
}

#[cfg(target_os = "linux")]
pub(crate) fn linux_portal_available() -> bool {
    let Ok(conn) = zbus::blocking::Connection::session() else {
        return false;
    };
    let Ok(reply) = conn.call_method(
        Some("org.freedesktop.portal.Desktop"),
        "/org/freedesktop/portal/desktop",
        Some("org.freedesktop.DBus.Properties"),
        "Get",
        &("org.freedesktop.portal.GlobalShortcuts", "version"),
    ) else {
        return false;
    };
    reply
        .body()
        .deserialize::<zbus::zvariant::OwnedValue>()
        .is_ok()
}

pub struct GlobalShortcut<'a> {
    pub app_id: &'a str,
    pub desktop_entry: &'a str,
    pub keys: QuickAccessShortcut,
}

pub fn register_global_shortcut<F>(
    shortcut: GlobalShortcut<'_>,
    on_trigger: F,
) -> Result<GlobalShortcutHandle, ShellError>
where
    F: Fn() + Send + Sync + 'static,
{
    validate_app_id(shortcut.app_id)?;
    validate_app_id(shortcut.desktop_entry)?;
    #[cfg(target_os = "linux")]
    {
        let desktop = Hyprland::running();
        hold(desktop, &shortcut, on_trigger, |on_trigger| {
            if !linux_portal_available() {
                return Err(ShellError::Unavailable(
                    "XDG GlobalShortcuts portal is unavailable in this session".into(),
                ));
            }
            let conn = zbus::blocking::Connection::session()
                .map_err(|e| ShellError::Unavailable(format!("session D-Bus unavailable: {e}")))?;
            register_with_portal(conn, &shortcut, move || on_trigger())
        })
    }
    #[cfg(not(target_os = "linux"))]
    register_platform(shortcut.app_id, shortcut.keys, on_trigger)
}

#[cfg(target_os = "linux")]
pub(super) fn hold<F>(
    desktop: Option<Hyprland>,
    shortcut: &GlobalShortcut<'_>,
    on_trigger: F,
    portal: impl FnOnce(std::sync::Arc<F>) -> Result<PortalKey, ShellError>,
) -> Result<GlobalShortcutHandle, ShellError>
where
    F: Fn() + Send + Sync + 'static,
{
    let on_trigger = std::sync::Arc::new(on_trigger);
    if let Some(desktop) = desktop {
        let pressed = on_trigger.clone();
        match hyprland::Key::register(desktop, shortcut.app_id, shortcut.keys, move || pressed()) {
            Ok(key) => return Ok(GlobalShortcutHandle(Held::Hyprland(key))),
            Err(taken @ ShellError::Rejected(_)) => return Err(taken),
            Err(_) => {}
        }
    }
    portal(on_trigger).map(|key| GlobalShortcutHandle(Held::Portal(key)))
}

#[cfg(target_os = "linux")]
pub struct GlobalShortcutHandle(Held);

#[cfg(target_os = "linux")]
enum Held {
    Hyprland(#[expect(dead_code)] hyprland::Key),
    Portal(PortalKey),
}

#[cfg(target_os = "linux")]
pub(super) struct PortalKey {
    conn: Option<zbus::blocking::Connection>,
    thread: Option<std::thread::JoinHandle<()>>,
    has_keys: bool,
}

impl GlobalShortcutHandle {
    pub fn has_keys(&self) -> bool {
        #[cfg(target_os = "linux")]
        return match &self.0 {
            Held::Hyprland(_) => true,
            Held::Portal(key) => key.has_keys,
        };
        #[cfg(not(target_os = "linux"))]
        true
    }
}

#[cfg(target_os = "linux")]
fn binding(
    mut messages: impl Iterator<Item = zbus::Message>,
    request: &str,
    id: &str,
) -> Result<bool, ShellError> {
    use std::collections::HashMap;
    let answer = messages.find(|message| {
        let header = message.header();
        header.message_type() == zbus::message::Type::Signal
            && header.path().is_some_and(|path| path == request)
            && header
                .interface()
                .is_some_and(|name| name == "org.freedesktop.portal.Request")
            && header.member().is_some_and(|name| name == "Response")
    });
    let answer = answer.and_then(|message| {
        let body = message.body();
        body.deserialize::<(u32, HashMap<String, zbus::zvariant::OwnedValue>)>()
            .ok()
    });
    match answer {
        Some((0, results)) => Ok(desktop_gave_keys(&results, id)),
        Some(_) => Err(ShellError::Unavailable(
            "GlobalShortcuts binding was declined".into(),
        )),
        None => Err(ShellError::Unavailable(
            "GlobalShortcuts portal closed before confirming binding".into(),
        )),
    }
}

#[cfg(target_os = "linux")]
fn desktop_gave_keys(
    results: &std::collections::HashMap<String, zbus::zvariant::OwnedValue>,
    id: &str,
) -> bool {
    use std::collections::HashMap;
    use zbus::zvariant::{OwnedValue, Value};
    type Bound = Vec<(String, HashMap<String, OwnedValue>)>;
    let bound = results
        .get("shortcuts")
        .and_then(|value| value.try_clone().ok())
        .and_then(|value| Bound::try_from(value).ok());
    let Some(bound) = bound else {
        return true;
    };
    bound
        .iter()
        .find(|(bound, _)| bound == id)
        .is_some_and(|(_, about)| {
            !matches!(
                about.get("trigger_description").map(|keys| &**keys),
                Some(Value::Str(keys)) if keys.trim().is_empty()
            )
        })
}

#[cfg(target_os = "linux")]
impl Drop for PortalKey {
    fn drop(&mut self) {
        if let Some(conn) = self.conn.take() {
            let _ = conn.close();
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(target_os = "linux")]
fn register_with_portal<F>(
    conn: zbus::blocking::Connection,
    shortcut: &GlobalShortcut<'_>,
    on_trigger: F,
) -> Result<PortalKey, ShellError>
where
    F: Fn() + Send + Sync + 'static,
{
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicU64, Ordering};
    use zbus::blocking::MessageIterator;
    use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

    static SEQ: AtomicU64 = AtomicU64::new(1);

    let _ = conn.call_method(
        Some("org.freedesktop.portal.Desktop"),
        "/org/freedesktop/portal/desktop",
        Some("org.freedesktop.host.portal.Registry"),
        "Register",
        &(shortcut.desktop_entry, HashMap::<&str, Value>::new()),
    );
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let session_token = format!("lattice_gs_{}_{}", std::process::id(), seq);
    let req_token = format!("lattice_gs_req_{}_{}", std::process::id(), seq);
    let sender = conn
        .unique_name()
        .ok_or_else(|| ShellError::Unavailable("missing D-Bus unique name".into()))?
        .as_str()
        .trim_start_matches(':')
        .replace('.', "_");
    let req_path = format!("/org/freedesktop/portal/desktop/request/{sender}/{req_token}");

    let mut messages = MessageIterator::from(&conn);
    conn.call_method(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        Some("org.freedesktop.DBus"),
        "AddMatch",
        &(format!(
            "type='signal',interface='org.freedesktop.portal.Request',member='Response',path='{req_path}'"
        ),),
    )
    .map_err(|e| ShellError::Unavailable(format!("could not watch GlobalShortcuts response: {e}")))?;

    let mut create_opts: HashMap<String, OwnedValue> = HashMap::new();
    create_opts.insert(
        "handle_token".into(),
        OwnedValue::try_from(Value::from(req_token.as_str()))
            .map_err(|e| ShellError::Io(e.to_string()))?,
    );
    create_opts.insert(
        "session_handle_token".into(),
        OwnedValue::try_from(Value::from(session_token.as_str()))
            .map_err(|e| ShellError::Io(e.to_string()))?,
    );
    let handle: OwnedObjectPath = conn
        .call_method(
            Some("org.freedesktop.portal.Desktop"),
            "/org/freedesktop/portal/desktop",
            Some("org.freedesktop.portal.GlobalShortcuts"),
            "CreateSession",
            &(create_opts,),
        )
        .map_err(|e| ShellError::Unavailable(format!("CreateSession failed: {e}")))?
        .body()
        .deserialize()
        .map_err(|e| ShellError::Io(format!("invalid CreateSession handle: {e}")))?;

    let mut session_path: Option<OwnedObjectPath> = None;
    for msg in &mut messages {
        let Ok(msg) = msg else { break };
        let hdr = msg.header();
        if hdr.message_type() != zbus::message::Type::Signal
            || hdr.path().map(|p| p.as_str()) != Some(handle.as_str())
            || hdr.interface().map(|i| i.as_str()) != Some("org.freedesktop.portal.Request")
            || hdr.member().map(|m| m.as_str()) != Some("Response")
        {
            continue;
        }
        let Ok((code, results)) = msg
            .body()
            .deserialize::<(u32, HashMap<String, OwnedValue>)>()
        else {
            break;
        };
        if code != 0 {
            return Err(ShellError::Unavailable(
                "GlobalShortcuts session was declined".into(),
            ));
        }
        if let Some(val) = results.get("session_handle")
            && let Ok(cloned) = val.try_clone()
            && let Ok(s) = String::try_from(cloned)
            && let Ok(op) = OwnedObjectPath::try_from(s)
        {
            session_path = Some(op);
        }
        break;
    }
    let session_path = session_path.ok_or_else(|| {
        ShellError::Unavailable("GlobalShortcuts portal did not return a session handle".into())
    })?;

    let bind_token = format!("lattice_gs_bind_{}_{}", std::process::id(), seq);
    let bind_req_path = format!("/org/freedesktop/portal/desktop/request/{sender}/{bind_token}");
    conn.call_method(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        Some("org.freedesktop.DBus"),
        "AddMatch",
        &(format!(
            "type='signal',interface='org.freedesktop.portal.Request',member='Response',path='{bind_req_path}'"
        ),),
    )
    .map_err(|e| ShellError::Unavailable(format!("could not watch BindShortcuts response: {e}")))?;

    let shortcut_id = format!("{}.quick-access", shortcut.app_id);
    let mut shortcut_opts: HashMap<String, OwnedValue> = HashMap::new();
    shortcut_opts.insert(
        "description".into(),
        OwnedValue::try_from(Value::from("Quick access"))
            .map_err(|e| ShellError::Io(e.to_string()))?,
    );
    let trigger = shortcut.keys.to_xdg_trigger();
    shortcut_opts.insert(
        "preferred_trigger".into(),
        OwnedValue::try_from(Value::from(trigger.as_str()))
            .map_err(|e| ShellError::Io(e.to_string()))?,
    );
    let shortcuts = vec![(shortcut_id.clone(), shortcut_opts)];
    let mut bind_opts: HashMap<String, OwnedValue> = HashMap::new();
    bind_opts.insert(
        "handle_token".into(),
        OwnedValue::try_from(Value::from(bind_token.as_str()))
            .map_err(|e| ShellError::Io(e.to_string()))?,
    );
    let bind_handle: OwnedObjectPath = conn
        .call_method(
            Some("org.freedesktop.portal.Desktop"),
            "/org/freedesktop/portal/desktop",
            Some("org.freedesktop.portal.GlobalShortcuts"),
            "BindShortcuts",
            &(session_path.clone(), shortcuts, "", bind_opts),
        )
        .map_err(|e| ShellError::Unavailable(format!("BindShortcuts failed: {e}")))?
        .body()
        .deserialize()
        .map_err(|e| ShellError::Io(format!("invalid BindShortcuts handle: {e}")))?;

    let has_keys = binding(
        messages.by_ref().map_while(Result::ok),
        bind_handle.as_str(),
        &shortcut_id,
    )?;

    conn.call_method(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        Some("org.freedesktop.DBus"),
        "AddMatch",
        &("type='signal',interface='org.freedesktop.portal.GlobalShortcuts',member='Activated'",),
    )
    .map_err(|e| {
        ShellError::Unavailable(format!("could not subscribe to Activated signal: {e}"))
    })?;

    let thread = std::thread::Builder::new()
        .name("lattice-global-shortcut".into())
        .spawn(move || {
            for msg in messages {
                let Ok(msg) = msg else { break };
                let hdr = msg.header();
                if hdr.interface().map(|i| i.as_str())
                    != Some("org.freedesktop.portal.GlobalShortcuts")
                    || hdr.member().map(|m| m.as_str()) != Some("Activated")
                {
                    continue;
                }
                if let Ok((sig_session, sig_id, _timestamp, _opts)) =
                    msg.body()
                        .deserialize::<(OwnedObjectPath, String, u64, HashMap<String, OwnedValue>)>(
                        )
                    && sig_session == session_path
                    && sig_id == shortcut_id
                {
                    on_trigger();
                }
            }
        })
        .map_err(|e| ShellError::Io(format!("could not spawn shortcut thread: {e}")))?;

    Ok(PortalKey {
        conn: Some(conn),
        thread: Some(thread),
        has_keys,
    })
}

#[cfg(target_os = "windows")]
pub struct GlobalShortcutHandle {
    thread_id: u32,
    thread: Option<std::thread::JoinHandle<()>>,
}

#[cfg(target_os = "windows")]
impl Drop for GlobalShortcutHandle {
    fn drop(&mut self) {
        use windows_sys::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_QUIT};
        if self.thread_id != 0 {
            unsafe {
                PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0);
            }
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(target_os = "windows")]
fn register_platform<F>(
    _app_id: &str,
    shortcut: QuickAccessShortcut,
    on_trigger: F,
) -> Result<GlobalShortcutHandle, ShellError>
where
    F: Fn() + Send + Sync + 'static,
{
    use windows_sys::Win32::{
        System::Threading::GetCurrentThreadId,
        UI::{
            Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey},
            WindowsAndMessaging::{GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, WM_HOTKEY},
        },
    };

    const HOTKEY_ID: i32 = 1;
    let (mods, vk) = shortcut.to_win32_parts();
    let (tx, rx) = std::sync::mpsc::channel();
    let thread = std::thread::Builder::new()
        .name("lattice-global-shortcut".into())
        .spawn(move || {
            let mut msg = MSG::default();
            unsafe {
                PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_NOREMOVE);
            }
            let tid = unsafe { GetCurrentThreadId() };
            let ok = unsafe { RegisterHotKey(std::ptr::null_mut(), HOTKEY_ID, mods, vk) } != 0;
            if !ok {
                let _ = tx.send(Err(ShellError::Rejected(
                    "another shortcut already uses these keys",
                )));
                return;
            }
            let _ = tx.send(Ok(tid));
            while unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } > 0 {
                if msg.message == WM_HOTKEY && msg.wParam as i32 == HOTKEY_ID {
                    on_trigger();
                }
            }
            unsafe {
                UnregisterHotKey(std::ptr::null_mut(), HOTKEY_ID);
            }
        })
        .map_err(|e| ShellError::Io(format!("could not spawn hotkey thread: {e}")))?;

    match rx.recv() {
        Ok(Ok(thread_id)) => Ok(GlobalShortcutHandle {
            thread_id,
            thread: Some(thread),
        }),
        Ok(Err(e)) => {
            let _ = thread.join();
            Err(e)
        }
        Err(_) => {
            let _ = thread.join();
            Err(ShellError::Io("hotkey thread exited unexpectedly".into()))
        }
    }
}

#[cfg(target_os = "macos")]
mod macos_carbon {
    use super::{QuickAccessShortcut, ShellError};
    use std::ffi::c_void;
    use std::panic::AssertUnwindSafe;
    use std::ptr::null_mut;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};

    type OSStatus = i32;
    type EventTargetRef = *mut c_void;
    type EventHandlerCallRef = *mut c_void;
    type EventRef = *mut c_void;
    type EventHandlerRef = *mut c_void;
    type EventHotKeyRef = *mut c_void;
    type EventHandlerProcPtr = unsafe extern "C" fn(
        next_handler: EventHandlerCallRef,
        event: EventRef,
        user_data: *mut c_void,
    ) -> OSStatus;

    const NO_ERR: OSStatus = 0;
    const EVENT_NOT_HANDLED_ERR: OSStatus = -9874;
    const K_EVENT_CLASS_KEYBOARD: u32 = u32::from_be_bytes(*b"keyb");
    const K_EVENT_HOT_KEY_PRESSED: u32 = 5;
    const K_EVENT_PARAM_DIRECT_OBJECT: u32 = u32::from_be_bytes(*b"----");
    const TYPE_EVENT_HOT_KEY_ID: u32 = u32::from_be_bytes(*b"hkid");
    const HOTKEY_SIGNATURE: u32 = u32::from_be_bytes(*b"LATS");

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct EventTypeSpec {
        event_class: u32,
        event_kind: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct EventHotKeyID {
        signature: u32,
        id: u32,
    }

    #[link(name = "Carbon", kind = "framework")]
    unsafe extern "C" {
        fn GetApplicationEventTarget() -> EventTargetRef;
        fn InstallEventHandler(
            in_target: EventTargetRef,
            in_handler: EventHandlerProcPtr,
            in_num_types: usize,
            in_list: *const EventTypeSpec,
            in_user_data: *mut c_void,
            out_ref: *mut EventHandlerRef,
        ) -> OSStatus;
        fn RemoveEventHandler(in_handler_ref: EventHandlerRef) -> OSStatus;
        fn RegisterEventHotKey(
            in_hot_key_code: u32,
            in_hot_key_modifiers: u32,
            in_hot_key_id: EventHotKeyID,
            in_target: EventTargetRef,
            in_options: u32,
            out_ref: *mut EventHotKeyRef,
        ) -> OSStatus;
        fn UnregisterEventHotKey(in_hot_key: EventHotKeyRef) -> OSStatus;
        fn GetEventParameter(
            in_event: EventRef,
            in_name: u32,
            in_desired_type: u32,
            out_actual_type: *mut u32,
            in_buffer_size: usize,
            out_actual_size: *mut usize,
            out_data: *mut c_void,
        ) -> OSStatus;
    }

    struct HotKeyContext {
        id: u32,
        on_trigger: Box<dyn Fn() + Send + Sync>,
    }

    unsafe extern "C" fn hotkey_handler(
        _next_handler: EventHandlerCallRef,
        event: EventRef,
        user_data: *mut c_void,
    ) -> OSStatus {
        if user_data.is_null() || event.is_null() {
            return EVENT_NOT_HANDLED_ERR;
        }
        let mut hk_id = EventHotKeyID::default();
        let mut actual_size: usize = 0;
        let status = unsafe {
            GetEventParameter(
                event,
                K_EVENT_PARAM_DIRECT_OBJECT,
                TYPE_EVENT_HOT_KEY_ID,
                null_mut(),
                size_of::<EventHotKeyID>(),
                &mut actual_size,
                (&mut hk_id as *mut EventHotKeyID).cast(),
            )
        };
        if status != NO_ERR || actual_size != size_of::<EventHotKeyID>() {
            return EVENT_NOT_HANDLED_ERR;
        }
        let ptr = user_data as *const HotKeyContext;
        let ctx = unsafe {
            Arc::increment_strong_count(ptr);
            Arc::from_raw(ptr)
        };
        if hk_id.signature == HOTKEY_SIGNATURE && hk_id.id == ctx.id {
            let _ = std::panic::catch_unwind(AssertUnwindSafe(|| {
                (ctx.on_trigger)();
            }));
            return NO_ERR;
        }
        EVENT_NOT_HANDLED_ERR
    }

    pub struct MacGlobalShortcutHandle {
        hot_key: EventHotKeyRef,
        handler: EventHandlerRef,
        context: *const HotKeyContext,
    }

    impl Drop for MacGlobalShortcutHandle {
        fn drop(&mut self) {
            if objc2_foundation::MainThreadMarker::new().is_none() {
                return;
            }
            unsafe {
                if !self.hot_key.is_null() {
                    UnregisterEventHotKey(self.hot_key);
                }
                if !self.handler.is_null() {
                    RemoveEventHandler(self.handler);
                }
                if !self.context.is_null() {
                    drop(Arc::from_raw(self.context));
                }
            }
        }
    }

    pub fn register<F>(
        shortcut: QuickAccessShortcut,
        on_trigger: F,
    ) -> Result<MacGlobalShortcutHandle, ShellError>
    where
        F: Fn() + Send + Sync + 'static,
    {
        static NEXT_ID: AtomicU32 = AtomicU32::new(1);

        if objc2_foundation::MainThreadMarker::new().is_none() {
            return Err(ShellError::Unavailable(
                "macOS global shortcuts must be registered on the main thread".into(),
            ));
        }
        let Some((mods, key_code)) = shortcut.to_macos_carbon_parts() else {
            return Err(ShellError::InvalidInput(
                "unsupported key in macOS global shortcut",
            ));
        };
        let target = unsafe { GetApplicationEventTarget() };
        if target.is_null() {
            return Err(ShellError::Unavailable(
                "macOS Carbon application event target is unavailable".into(),
            ));
        }

        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let context = Arc::into_raw(Arc::new(HotKeyContext {
            id,
            on_trigger: Box::new(on_trigger),
        }));
        let spec = EventTypeSpec {
            event_class: K_EVENT_CLASS_KEYBOARD,
            event_kind: K_EVENT_HOT_KEY_PRESSED,
        };
        let mut handler: EventHandlerRef = null_mut();
        let install_status = unsafe {
            InstallEventHandler(
                target,
                hotkey_handler,
                1,
                &spec,
                context.cast_mut().cast(),
                &mut handler,
            )
        };
        if install_status != NO_ERR || handler.is_null() {
            unsafe {
                drop(Arc::from_raw(context));
            }
            return Err(ShellError::Unavailable(format!(
                "macOS InstallEventHandler failed with status {install_status}"
            )));
        }

        let hk_id = EventHotKeyID {
            signature: HOTKEY_SIGNATURE,
            id,
        };
        let mut hot_key: EventHotKeyRef = null_mut();
        let reg_status =
            unsafe { RegisterEventHotKey(key_code, mods, hk_id, target, 0, &mut hot_key) };
        if reg_status != NO_ERR || hot_key.is_null() {
            unsafe {
                RemoveEventHandler(handler);
                drop(Arc::from_raw(context));
            }
            return Err(ShellError::Unavailable(format!(
                "macOS RegisterEventHotKey failed with status {reg_status}"
            )));
        }
        Ok(MacGlobalShortcutHandle {
            hot_key,
            handler,
            context,
        })
    }
}

#[cfg(target_os = "macos")]
pub type GlobalShortcutHandle = macos_carbon::MacGlobalShortcutHandle;

#[cfg(target_os = "macos")]
fn register_platform<F>(
    _app_id: &str,
    shortcut: QuickAccessShortcut,
    on_trigger: F,
) -> Result<GlobalShortcutHandle, ShellError>
where
    F: Fn() + Send + Sync + 'static,
{
    macos_carbon::register(shortcut, on_trigger)
}

#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
pub struct GlobalShortcutHandle;

#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
fn register_platform<F>(
    _app_id: &str,
    _shortcut: QuickAccessShortcut,
    _on_trigger: F,
) -> Result<GlobalShortcutHandle, ShellError>
where
    F: Fn() + Send + Sync + 'static,
{
    Err(ShellError::Unavailable(
        "global shortcuts are unsupported on this platform".into(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "windows")]
    #[test]
    fn keys_that_are_held_are_refused_until_they_are_let_go() {
        let hold = || {
            let shortcut = GlobalShortcut {
                app_id: "dev.harbour",
                desktop_entry: "Harbour",
                keys: parse_shortcut("Ctrl+Alt+Shift+F11").unwrap(),
            };
            register_global_shortcut(shortcut, || {})
        };
        let held = hold().unwrap();
        assert!(matches!(hold(), Err(ShellError::Rejected(_))));
        drop(held);
        assert!(hold().unwrap().has_keys());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_desktop_that_gives_the_shortcut_no_keys_is_noticed() {
        use std::collections::HashMap;
        use zbus::zvariant::Value;
        const REQUEST: &str = "org.freedesktop.portal.Request";
        let ours = "dev.harbour.quick-access";
        let said = |path: &str, code: u32, results: HashMap<&str, Value>| {
            zbus::Message::signal(path.to_owned(), REQUEST, "Response")
                .unwrap()
                .build(&(code, results))
                .unwrap()
        };
        let read = |messages: Vec<zbus::Message>| binding(messages.into_iter(), "/ours", ours).ok();
        let answer = |bound: &[(&str, Option<&str>)]| {
            let bound: Vec<(String, HashMap<String, Value>)> = bound
                .iter()
                .map(|(id, keys)| {
                    let mut about =
                        HashMap::from([("description".to_owned(), Value::from("Quick access"))]);
                    if let Some(keys) = keys {
                        about.insert("trigger_description".to_owned(), Value::from(*keys));
                    }
                    ((*id).to_owned(), about)
                })
                .collect();
            let results = HashMap::from([("shortcuts", Value::from(bound))]);
            let stranger = said("/other", 1, HashMap::new());
            read(vec![stranger, said("/ours", 0, results)]).unwrap()
        };
        assert!(answer(&[(ours, Some("Ctrl+Alt+S"))]));
        assert!(answer(&[("other", Some("")), (ours, Some("Meta+S"))]));
        assert!(!answer(&[(ours, Some(""))]));
        assert!(!answer(&[(ours, Some(" "))]));
        assert!(!answer(&[("other", Some("Ctrl+Alt+S"))]));
        assert!(!answer(&[]));
        assert!(answer(&[(ours, None)]));
        assert_eq!(read(vec![said("/ours", 0, HashMap::new())]), Some(true));
        assert_eq!(read(vec![said("/ours", 1, HashMap::new())]), None);
        assert_eq!(read(vec![said("/other", 0, HashMap::new())]), None);
    }

    #[cfg(target_os = "linux")]
    mod portal {
        use super::super::{GlobalShortcut, parse_shortcut, register_with_portal};
        use crate::platform::settings::tests::{connect, private_bus};
        use std::collections::HashMap;
        use std::sync::{Arc, Mutex, mpsc::channel};
        use std::time::Duration;
        use zbus::fdo;
        use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};

        const REQUESTS: &str = "/org/freedesktop/portal/desktop/request";
        const SESSION: &str = "/org/freedesktop/portal/desktop/session/harbour";
        const SHORTCUTS: &str = "org.freedesktop.portal.GlobalShortcuts";

        #[derive(Clone, Default)]
        struct Named(Arc<Mutex<Vec<String>>>);

        #[zbus::interface(name = "org.freedesktop.host.portal.Registry")]
        impl Named {
            fn register(&self, app_id: String, _options: HashMap<String, OwnedValue>) {
                self.0.lock().unwrap().push(app_id);
            }
        }

        struct Keys(Named);

        impl Keys {
            async fn answer(
                conn: &zbus::Connection,
                asked: &zbus::message::Header<'_>,
                options: &HashMap<String, OwnedValue>,
                results: HashMap<&str, Value<'_>>,
            ) -> OwnedObjectPath {
                let sender = asked.sender().unwrap().trim_start_matches(':');
                let sender = sender.replace('.', "_");
                let token = <&str>::try_from(&options["handle_token"]).unwrap();
                let request = format!("{REQUESTS}/{sender}/{token}");
                let request = OwnedObjectPath::try_from(request).unwrap();
                conn.emit_signal(
                    None::<&str>,
                    &request,
                    "org.freedesktop.portal.Request",
                    "Response",
                    &(0u32, results),
                )
                .await
                .unwrap();
                request
            }
        }

        #[zbus::interface(name = "org.freedesktop.portal.GlobalShortcuts")]
        impl Keys {
            async fn create_session(
                &self,
                options: HashMap<String, OwnedValue>,
                #[zbus(connection)] conn: &zbus::Connection,
                #[zbus(header)] asked: zbus::message::Header<'_>,
            ) -> fdo::Result<OwnedObjectPath> {
                if self.0.0.lock().unwrap().is_empty() {
                    return Err(fdo::Error::AccessDenied("An app id is required".into()));
                }
                let results = HashMap::from([("session_handle", SESSION.into())]);
                Ok(Self::answer(conn, &asked, &options, results).await)
            }

            async fn bind_shortcuts(
                &self,
                _session: OwnedObjectPath,
                shortcuts: Vec<(String, HashMap<String, OwnedValue>)>,
                _parent: String,
                options: HashMap<String, OwnedValue>,
                #[zbus(connection)] conn: &zbus::Connection,
                #[zbus(header)] asked: zbus::message::Header<'_>,
            ) -> OwnedObjectPath {
                let bound: Vec<(String, HashMap<String, Value>)> = shortcuts
                    .into_iter()
                    .map(|(id, _)| {
                        let keys = ("trigger_description".into(), "Ctrl+Alt+S".into());
                        (id, HashMap::from([keys]))
                    })
                    .collect();
                let results = HashMap::from([("shortcuts", bound.into())]);
                Self::answer(conn, &asked, &options, results).await
            }
        }

        fn shortcut(desktop_entry: &str) -> GlobalShortcut<'_> {
            GlobalShortcut {
                app_id: "org.example.vault",
                desktop_entry,
                keys: parse_shortcut("Ctrl+Alt+S").unwrap(),
            }
        }

        #[test]
        fn an_app_says_who_it_is_before_it_asks_for_keys() {
            let (_bus, address) = private_bus();
            let named = Named::default();
            let portal = connect(&address);
            let server = portal.object_server();
            let path = "/org/freedesktop/portal/desktop";
            server.at(path, named.clone()).unwrap();
            server.at(path, Keys(named.clone())).unwrap();
            portal
                .request_name("org.freedesktop.portal.Desktop")
                .unwrap();
            let (pressed, presses) = channel();
            let key = register_with_portal(connect(&address), &shortcut("Vault"), move || {
                let _ = pressed.send(());
            })
            .unwrap();
            assert!(key.has_keys);
            assert_eq!(*named.0.lock().unwrap(), ["Vault"]);
            let session = ObjectPath::try_from(SESSION).unwrap();
            for id in ["org.example.other", "org.example.vault.quick-access"] {
                let press = (&session, id, 7u64, HashMap::<&str, Value>::new());
                portal
                    .emit_signal(None::<&str>, path, SHORTCUTS, "Activated", &press)
                    .unwrap();
            }
            presses.recv_timeout(Duration::from_secs(5)).unwrap();
            assert!(presses.try_recv().is_err());
        }
    }

    #[test]
    fn shortcut_parser_normalizes_valid_inputs_and_rejects_unsafe_bare_keys() {
        let parsed = parse_shortcut(DEFAULT_QUICK_ACCESS_SHORTCUT).unwrap();
        assert_eq!(parsed.to_xdg_trigger(), "CTRL+ALT+s");
        assert_eq!(
            parsed.to_win32_parts(),
            (0x4000 | 0x0002 | 0x0001, b'S' as u32)
        );
        assert_eq!(
            parsed.to_macos_carbon_parts(),
            Some(((1 << 12) | (1 << 11), 0x01))
        );

        let fn_key = parse_shortcut("Super+Shift+F9").unwrap();
        assert_eq!(fn_key.to_xdg_trigger(), "SHIFT+LOGO+F9");
        assert_eq!(fn_key.to_win32_parts(), (0x4000 | 0x0008 | 0x0004, 0x78));
        assert_eq!(
            fn_key.to_macos_carbon_parts(),
            Some(((1 << 8) | (1 << 9), 0x65))
        );

        let mut seen_letters = std::collections::HashSet::new();
        for ch in 'A'..='Z' {
            let sc = parse_shortcut(&format!("Ctrl+{ch}")).unwrap();
            let (mods, code) = sc.to_macos_carbon_parts().unwrap();
            assert_eq!(mods, 1 << 12);
            assert!(
                seen_letters.insert(code),
                "duplicate macOS keycode for {ch}"
            );
        }
        let mut seen_digits = std::collections::HashSet::new();
        for ch in '0'..='9' {
            let sc = parse_shortcut(&format!("Alt+{ch}")).unwrap();
            let (mods, code) = sc.to_macos_carbon_parts().unwrap();
            assert_eq!(mods, 1 << 11);
            assert!(seen_digits.insert(code), "duplicate macOS keycode for {ch}");
        }
        let mut seen_fn = std::collections::HashSet::new();
        for n in 1..=12 {
            let sc = parse_shortcut(&format!("Super+F{n}")).unwrap();
            let (mods, code) = sc.to_macos_carbon_parts().unwrap();
            assert_eq!(mods, 1 << 8);
            assert!(seen_fn.insert(code), "duplicate macOS keycode for F{n}");
        }
        assert_eq!(
            QuickAccessShortcut {
                modifiers: ShortcutModifiers {
                    ctrl: true,
                    ..Default::default()
                },
                key: ShortcutKey::Function(0),
            }
            .to_macos_carbon_parts(),
            None
        );

        for bad in [
            "",
            "S",
            "Shift+S",
            "Ctrl+Ctrl+S",
            "Ctrl+Alt+",
            "Ctrl+Alt+S+K",
            "Ctrl+Alt+F13",
            "Ctrl+Alt+Space",
            "Ctrl+Alt",
        ] {
            assert!(
                parse_shortcut(bad).is_err(),
                "expected rejection for shortcut {bad:?}"
            );
        }
    }

    #[test]
    fn quick_access_blur_policy_stops_when_focused_and_hides_after_grace_thresholds() {
        assert_eq!(
            blur_step(Duration::from_secs(10), true, true, false),
            BlurStep::Stop
        );
        assert_eq!(
            blur_step(Duration::from_secs(10), false, false, false),
            BlurStep::Stop
        );
        assert_eq!(
            blur_step(Duration::from_millis(1199), false, true, false),
            BlurStep::Wait
        );
        assert_eq!(blur_step(BLUR_GRACE, false, true, false), BlurStep::Hide);
        assert_eq!(
            blur_step(Duration::from_secs(7), false, true, true),
            BlurStep::Wait
        );
        assert_eq!(
            blur_step(BLUR_POINTER_LINGER, false, true, true),
            BlurStep::Hide
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_global_shortcut_fails_closed_off_main_thread() {
        let shortcut = parse_shortcut(DEFAULT_QUICK_ACCESS_SHORTCUT).unwrap();
        let err = std::thread::spawn(move || {
            let shortcut = GlobalShortcut {
                app_id: "dev.sesame.test",
                desktop_entry: "Sesame",
                keys: shortcut,
            };
            register_global_shortcut(shortcut, || {}).err()
        })
        .join()
        .unwrap();
        assert!(matches!(err, Some(ShellError::Unavailable(_))));
    }
}
