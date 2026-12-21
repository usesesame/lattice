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
            ShortcutKey::Function(n) => 0x70 + u32::from(n - 1),
        };
        (mods, vk)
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

pub fn register_global_shortcut<F>(
    app_id: &str,
    shortcut: QuickAccessShortcut,
    on_trigger: F,
) -> Result<GlobalShortcutHandle, ShellError>
where
    F: Fn() + Send + Sync + 'static,
{
    let id = validate_app_id(app_id)?;
    register_platform(id, shortcut, on_trigger)
}

#[cfg(target_os = "linux")]
pub struct GlobalShortcutHandle {
    conn: Option<zbus::blocking::Connection>,
    thread: Option<std::thread::JoinHandle<()>>,
}

#[cfg(target_os = "linux")]
impl Drop for GlobalShortcutHandle {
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
fn register_platform<F>(
    app_id: &str,
    shortcut: QuickAccessShortcut,
    on_trigger: F,
) -> Result<GlobalShortcutHandle, ShellError>
where
    F: Fn() + Send + Sync + 'static,
{
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicU64, Ordering};
    use zbus::blocking::{Connection, MessageIterator};
    use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

    static SEQ: AtomicU64 = AtomicU64::new(1);

    if !linux_portal_available() {
        return Err(ShellError::Unavailable(
            "XDG GlobalShortcuts portal is unavailable in this session".into(),
        ));
    }
    let conn = Connection::session()
        .map_err(|e| ShellError::Unavailable(format!("session D-Bus unavailable: {e}")))?;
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

    let shortcut_id = format!("{app_id}.quick-access");
    let mut shortcut_opts: HashMap<String, OwnedValue> = HashMap::new();
    shortcut_opts.insert(
        "description".into(),
        OwnedValue::try_from(Value::from("Quick access"))
            .map_err(|e| ShellError::Io(e.to_string()))?,
    );
    let trigger = shortcut.to_xdg_trigger();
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

    let mut bound = false;
    for msg in &mut messages {
        let Ok(msg) = msg else { break };
        let hdr = msg.header();
        if hdr.message_type() != zbus::message::Type::Signal
            || hdr.path().map(|p| p.as_str()) != Some(bind_handle.as_str())
            || hdr.interface().map(|i| i.as_str()) != Some("org.freedesktop.portal.Request")
            || hdr.member().map(|m| m.as_str()) != Some("Response")
        {
            continue;
        }
        let Ok((code, _results)) = msg
            .body()
            .deserialize::<(u32, HashMap<String, OwnedValue>)>()
        else {
            break;
        };
        if code != 0 {
            return Err(ShellError::Unavailable(
                "GlobalShortcuts binding was declined".into(),
            ));
        }
        bound = true;
        break;
    }
    if !bound {
        return Err(ShellError::Unavailable(
            "GlobalShortcuts portal closed before confirming binding".into(),
        ));
    }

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

    Ok(GlobalShortcutHandle {
        conn: Some(conn),
        thread: Some(thread),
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
                let _ = tx.send(Err(ShellError::Unavailable(
                    "Windows could not register the requested global shortcut".into(),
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

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub struct GlobalShortcutHandle;

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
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

    #[test]
    fn shortcut_parser_normalizes_valid_inputs_and_rejects_unsafe_bare_keys() {
        let parsed = parse_shortcut(DEFAULT_QUICK_ACCESS_SHORTCUT).unwrap();
        assert_eq!(parsed.to_xdg_trigger(), "CTRL+ALT+s");
        assert_eq!(
            parsed.to_win32_parts(),
            (0x4000 | 0x0002 | 0x0001, b'S' as u32)
        );

        let fn_key = parse_shortcut("Super+Shift+F9").unwrap();
        assert_eq!(fn_key.to_xdg_trigger(), "SHIFT+LOGO+F9");
        assert_eq!(fn_key.to_win32_parts(), (0x4000 | 0x0008 | 0x0004, 0x78));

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
}
