use super::{ShellError, ShellEvent, validate_app_id};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayMenuAction {
    Open,
    QuickAccess,
    Lock,
    Quit,
}

impl TrayMenuAction {
    const ALL: [TrayMenuAction; 4] = [
        TrayMenuAction::Open,
        TrayMenuAction::QuickAccess,
        TrayMenuAction::Lock,
        TrayMenuAction::Quit,
    ];

    pub fn id(self) -> &'static str {
        match self {
            TrayMenuAction::Open => "sesame.open",
            TrayMenuAction::QuickAccess => "sesame.quick-access",
            TrayMenuAction::Lock => "sesame.lock",
            TrayMenuAction::Quit => "sesame.quit",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            TrayMenuAction::Open => "Open Sesame",
            TrayMenuAction::QuickAccess => "Quick access",
            TrayMenuAction::Lock => "Lock vault",
            TrayMenuAction::Quit => "Quit Sesame",
        }
    }

    pub fn menu_id(self) -> i32 {
        match self {
            TrayMenuAction::Open => 1,
            TrayMenuAction::QuickAccess => 2,
            TrayMenuAction::Lock => 3,
            TrayMenuAction::Quit => 4,
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "sesame.open" => Some(TrayMenuAction::Open),
            "sesame.quick-access" => Some(TrayMenuAction::QuickAccess),
            "sesame.lock" => Some(TrayMenuAction::Lock),
            "sesame.quit" => Some(TrayMenuAction::Quit),
            _ => None,
        }
    }

    pub fn from_menu_id(id: i32) -> Option<Self> {
        match id {
            1 => Some(TrayMenuAction::Open),
            2 => Some(TrayMenuAction::QuickAccess),
            3 => Some(TrayMenuAction::Lock),
            4 => Some(TrayMenuAction::Quit),
            _ => None,
        }
    }

    pub fn into_shell_event(self) -> ShellEvent {
        match self {
            TrayMenuAction::Open => ShellEvent::Activate,
            TrayMenuAction::QuickAccess => ShellEvent::QuickAccess,
            TrayMenuAction::Lock => ShellEvent::TrayLock,
            TrayMenuAction::Quit => ShellEvent::TrayQuit,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayConfig {
    pub app_id: String,
    pub title: String,
    pub tooltip: String,
}

impl TrayConfig {
    pub fn validate(&self) -> Result<(), ShellError> {
        validate_app_id(&self.app_id)?;
        if self.title.len() > 120
            || self.title.trim().is_empty()
            || self.title.chars().any(|c| c.is_control())
        {
            return Err(ShellError::InvalidInput(
                "tray title must be 1 to 120 printable characters",
            ));
        }
        if self.tooltip.len() > 120
            || self.tooltip.trim().is_empty()
            || self.tooltip.chars().any(|c| c.is_control())
        {
            return Err(ShellError::InvalidInput(
                "tray tooltip must be 1 to 120 printable characters",
            ));
        }
        Ok(())
    }
}

pub fn create_tray<F>(config: TrayConfig, on_action: F) -> Result<TrayHandle, ShellError>
where
    F: Fn(TrayMenuAction) + Send + Sync + 'static,
{
    config.validate()?;
    create_tray_platform(config, on_action)
}

#[cfg(target_os = "linux")]
pub(crate) fn linux_watcher_available() -> bool {
    let Ok(conn) = zbus::blocking::Connection::session() else {
        return false;
    };
    conn.call_method(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        Some("org.freedesktop.DBus"),
        "NameHasOwner",
        &("org.kde.StatusNotifierWatcher",),
    )
    .ok()
    .and_then(|reply| reply.body().deserialize::<bool>().ok())
    .unwrap_or(false)
}

#[cfg(target_os = "linux")]
pub struct TrayHandle {
    conn: Option<zbus::blocking::Connection>,
}

#[cfg(target_os = "linux")]
impl Drop for TrayHandle {
    fn drop(&mut self) {
        if let Some(conn) = self.conn.take() {
            let _ = conn.close();
        }
    }
}

#[cfg(target_os = "linux")]
type SniToolTip<'a> = (&'a str, Vec<(i32, i32, Vec<u8>)>, &'a str, &'a str);

#[cfg(target_os = "linux")]
type DbusMenuProperties = std::collections::HashMap<String, zbus::zvariant::OwnedValue>;

#[cfg(target_os = "linux")]
type DbusMenuNode = (i32, DbusMenuProperties, Vec<zbus::zvariant::OwnedValue>);

#[cfg(target_os = "linux")]
type DbusMenuLayout = (u32, DbusMenuNode);

#[cfg(target_os = "linux")]
struct LinuxSniItem {
    id: String,
    title: String,
    tooltip: String,
    on_action: std::sync::Arc<dyn Fn(TrayMenuAction) + Send + Sync>,
}

#[cfg(target_os = "linux")]
#[zbus::interface(name = "org.kde.StatusNotifierItem")]
impl LinuxSniItem {
    #[zbus(property)]
    fn category(&self) -> &str {
        "ApplicationStatus"
    }

    #[zbus(property)]
    fn id(&self) -> &str {
        &self.id
    }

    #[zbus(property)]
    fn title(&self) -> &str {
        &self.title
    }

    #[zbus(property)]
    fn status(&self) -> &str {
        "Active"
    }

    #[zbus(property)]
    fn icon_name(&self) -> &str {
        "dialog-password"
    }

    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn menu(&self) -> zbus::zvariant::OwnedObjectPath {
        zbus::zvariant::OwnedObjectPath::try_from("/MenuBar").expect("valid static path")
    }

    #[zbus(property)]
    fn tool_tip(&self) -> SniToolTip<'_> {
        ("", Vec::new(), &self.title, &self.tooltip)
    }

    fn activate(&self, _x: i32, _y: i32) {
        (self.on_action)(TrayMenuAction::Open);
    }

    fn secondary_activate(&self, _x: i32, _y: i32) {
        (self.on_action)(TrayMenuAction::QuickAccess);
    }

    fn context_menu(&self, _x: i32, _y: i32) {
        (self.on_action)(TrayMenuAction::Open);
    }
}

#[cfg(target_os = "linux")]
const MENU_ROOT: i32 = 0;

#[cfg(target_os = "linux")]
fn menu_properties(id: i32, names: &[String]) -> Option<DbusMenuProperties> {
    use zbus::zvariant::{OwnedValue, Str};

    let properties: Vec<(&str, OwnedValue)> = if id == MENU_ROOT {
        vec![("children-display", Str::from("submenu").into())]
    } else {
        let action = TrayMenuAction::from_menu_id(id)?;
        vec![
            ("label", Str::from(action.label()).into()),
            ("enabled", true.into()),
            ("visible", true.into()),
        ]
    };
    Some(
        properties
            .into_iter()
            .filter(|(name, _)| names.is_empty() || names.iter().any(|wanted| wanted == name))
            .map(|(name, value)| (name.to_owned(), value))
            .collect(),
    )
}

#[cfg(target_os = "linux")]
fn unknown_menu_item(id: i32) -> zbus::fdo::Error {
    zbus::fdo::Error::InvalidArgs(format!("the menu has no item {id}"))
}

#[cfg(target_os = "linux")]
struct LinuxDbusMenu {
    on_action: std::sync::Arc<dyn Fn(TrayMenuAction) + Send + Sync>,
}

#[cfg(target_os = "linux")]
#[zbus::interface(name = "com.canonical.dbusmenu")]
impl LinuxDbusMenu {
    #[zbus(property)]
    fn version(&self) -> u32 {
        3
    }

    #[zbus(property)]
    fn status(&self) -> &str {
        "normal"
    }

    #[zbus(property)]
    fn text_direction(&self) -> &str {
        "ltr"
    }

    #[zbus(property)]
    fn icon_theme_path(&self) -> Vec<String> {
        Vec::new()
    }

    fn get_layout(
        &self,
        parent_id: i32,
        recursion_depth: i32,
        property_names: Vec<String>,
    ) -> zbus::fdo::Result<DbusMenuLayout> {
        use zbus::zvariant::{OwnedValue, Value};

        let properties = menu_properties(parent_id, &property_names)
            .ok_or_else(|| unknown_menu_item(parent_id))?;
        let mut children = Vec::new();
        if parent_id == MENU_ROOT && recursion_depth != 0 {
            for action in TrayMenuAction::ALL {
                let id = action.menu_id();
                let item = menu_properties(id, &property_names).unwrap_or_default();
                let node = Value::from((id, item, Vec::<OwnedValue>::new()));
                children.push(OwnedValue::try_from(node).map_err(zbus::Error::from)?);
            }
        }
        Ok((1, (parent_id, properties, children)))
    }

    fn get_group_properties(
        &self,
        ids: Vec<i32>,
        property_names: Vec<String>,
    ) -> Vec<(i32, DbusMenuProperties)> {
        let ids = if ids.is_empty() {
            std::iter::once(MENU_ROOT)
                .chain(TrayMenuAction::ALL.map(TrayMenuAction::menu_id))
                .collect()
        } else {
            ids
        };
        ids.into_iter()
            .filter_map(|id| Some((id, menu_properties(id, &property_names)?)))
            .collect()
    }

    fn get_property(&self, id: i32, name: &str) -> zbus::fdo::Result<zbus::zvariant::OwnedValue> {
        menu_properties(id, &[])
            .ok_or_else(|| unknown_menu_item(id))?
            .remove(name)
            .ok_or_else(|| {
                zbus::fdo::Error::InvalidArgs(format!("menu item {id} has no property {name}"))
            })
    }

    fn event(&self, id: i32, event_id: &str, _data: zbus::zvariant::Value<'_>, _timestamp: u32) {
        self.act(id, event_id);
    }

    fn event_group(&self, events: Vec<(i32, String, zbus::zvariant::OwnedValue, u32)>) -> Vec<i32> {
        events
            .into_iter()
            .filter_map(|(id, event_id, _, _)| (!self.act(id, &event_id)).then_some(id))
            .collect()
    }

    fn about_to_show(&self, _id: i32) -> bool {
        false
    }

    fn about_to_show_group(&self, ids: Vec<i32>) -> (Vec<i32>, Vec<i32>) {
        let unknown = ids
            .into_iter()
            .filter(|&id| menu_properties(id, &[]).is_none())
            .collect();
        (Vec::new(), unknown)
    }
}

#[cfg(target_os = "linux")]
impl LinuxDbusMenu {
    fn act(&self, id: i32, event_id: &str) -> bool {
        let action = TrayMenuAction::from_menu_id(id);
        if event_id == "clicked"
            && let Some(action) = action
        {
            (self.on_action)(action);
        }
        action.is_some() || id == MENU_ROOT
    }
}

#[cfg(target_os = "linux")]
const TRAY_WATCHER: &str = "org.kde.StatusNotifierWatcher";

#[cfg(target_os = "linux")]
fn register_item(conn: &zbus::blocking::Connection, bus_name: &str) -> zbus::Result<()> {
    conn.call_method(
        Some(TRAY_WATCHER),
        "/StatusNotifierWatcher",
        Some(TRAY_WATCHER),
        "RegisterStatusNotifierItem",
        &(bus_name,),
    )
    .map(drop)
}

#[cfg(target_os = "linux")]
fn watch_for_bars(
    conn: &zbus::blocking::Connection,
) -> zbus::Result<zbus::blocking::MessageIterator> {
    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .sender("org.freedesktop.DBus")?
        .interface("org.freedesktop.DBus")?
        .member("NameOwnerChanged")?
        .arg(0, TRAY_WATCHER)?
        .build();
    zbus::blocking::MessageIterator::for_match_rule(rule, conn, None)
}

#[cfg(target_os = "linux")]
fn create_tray_platform<F>(config: TrayConfig, on_action: F) -> Result<TrayHandle, ShellError>
where
    F: Fn(TrayMenuAction) + Send + Sync + 'static,
{
    use std::sync::Arc;
    use zbus::blocking::connection::Builder;

    if !linux_watcher_available() {
        return Err(ShellError::Unavailable(
            "StatusNotifierWatcher is unavailable in this desktop session".into(),
        ));
    }
    let callback: Arc<dyn Fn(TrayMenuAction) + Send + Sync> = Arc::new(on_action);
    let item = LinuxSniItem {
        id: config.app_id,
        title: config.title,
        tooltip: config.tooltip,
        on_action: Arc::clone(&callback),
    };
    let menu = LinuxDbusMenu {
        on_action: callback,
    };
    let conn = Builder::session()
        .map_err(|e| ShellError::Unavailable(format!("session D-Bus unavailable: {e}")))?
        .serve_at("/StatusNotifierItem", item)
        .map_err(|e| ShellError::Io(format!("could not export StatusNotifierItem: {e}")))?
        .serve_at("/MenuBar", menu)
        .map_err(|e| ShellError::Io(format!("could not export tray menu: {e}")))?
        .build()
        .map_err(|e| ShellError::Io(format!("could not connect tray D-Bus session: {e}")))?;

    let bus_name = conn
        .unique_name()
        .ok_or_else(|| ShellError::Unavailable("missing D-Bus unique name".into()))?
        .as_str()
        .to_owned();
    let bars = watch_for_bars(&conn)
        .map_err(|e| ShellError::Io(format!("could not watch for tray hosts: {e}")))?;
    register_item(&conn, &bus_name)
        .map_err(|e| ShellError::Unavailable(format!("RegisterStatusNotifierItem failed: {e}")))?;
    let announced = conn.clone();
    std::thread::Builder::new()
        .name("lattice-tray".into())
        .spawn(move || {
            for change in bars.flatten() {
                let owner = change.body().deserialize::<(String, String, String)>();
                if owner.is_ok_and(|(_, _, new)| !new.is_empty()) {
                    let _ = register_item(&announced, &bus_name);
                }
            }
        })
        .map_err(|e| ShellError::Io(format!("could not start the tray thread: {e}")))?;

    Ok(TrayHandle { conn: Some(conn) })
}

#[cfg(target_os = "windows")]
pub struct TrayHandle {
    hwnd: std::sync::Arc<std::sync::atomic::AtomicIsize>,
    thread: Option<std::thread::JoinHandle<()>>,
}

#[cfg(target_os = "windows")]
impl Drop for TrayHandle {
    fn drop(&mut self) {
        use windows_sys::Win32::{
            Foundation::HWND,
            UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE},
        };
        let raw = self.hwnd.load(std::sync::atomic::Ordering::Acquire);
        if raw != 0 {
            unsafe {
                PostMessageW(raw as HWND, WM_CLOSE, 0, 0);
            }
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(target_os = "windows")]
const TRAY_CALLBACK_MSG: u32 = windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 1;

#[cfg(target_os = "windows")]
struct WinTrayState {
    on_action: Box<dyn Fn(TrayMenuAction) + Send + Sync>,
}

#[cfg(target_os = "windows")]
fn wide_null(s: &str) -> Vec<u16> {
    let mut out: Vec<u16> = s.encode_utf16().collect();
    out.push(0);
    out
}

#[cfg(target_os = "windows")]
unsafe extern "system" fn win_tray_proc(
    hwnd: windows_sys::Win32::Foundation::HWND,
    msg: u32,
    wparam: windows_sys::Win32::Foundation::WPARAM,
    lparam: windows_sys::Win32::Foundation::LPARAM,
) -> windows_sys::Win32::Foundation::LRESULT {
    use windows_sys::Win32::{
        Foundation::POINT,
        UI::WindowsAndMessaging::{
            AppendMenuW, CreatePopupMenu, DefWindowProcW, DestroyMenu, DestroyWindow,
            GWLP_USERDATA, GetCursorPos, GetWindowLongPtrW, MF_STRING, PostQuitMessage,
            SetForegroundWindow, SetWindowLongPtrW, TPM_NONOTIFY, TPM_RETURNCMD, TrackPopupMenu,
            WM_CLOSE, WM_DESTROY, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_RBUTTONUP,
        },
    };

    if msg == WM_CLOSE {
        let mut nid: windows_sys::Win32::UI::Shell::NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        nid.cbSize = size_of::<windows_sys::Win32::UI::Shell::NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = 1;
        unsafe {
            windows_sys::Win32::UI::Shell::Shell_NotifyIconW(
                windows_sys::Win32::UI::Shell::NIM_DELETE,
                &nid,
            );
            DestroyWindow(hwnd);
        }
        return 0;
    }
    if msg == WM_DESTROY {
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            PostQuitMessage(0);
        }
        return 0;
    }
    if msg == TRAY_CALLBACK_MSG {
        let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const WinTrayState;
        if !ptr.is_null() {
            let state = unsafe { &*ptr };
            let event = (lparam & 0xFFFF) as u32;
            if event == WM_LBUTTONUP || event == WM_LBUTTONDBLCLK {
                (state.on_action)(TrayMenuAction::Open);
                return 0;
            }
            if event == WM_RBUTTONUP {
                let menu = unsafe { CreatePopupMenu() };
                if !menu.is_null() {
                    for action in TrayMenuAction::ALL {
                        let label = wide_null(action.label());
                        unsafe {
                            AppendMenuW(menu, MF_STRING, action.menu_id() as usize, label.as_ptr());
                        }
                    }
                    let mut pt = POINT::default();
                    unsafe {
                        GetCursorPos(&mut pt);
                        SetForegroundWindow(hwnd);
                    }
                    let selected = unsafe {
                        TrackPopupMenu(
                            menu,
                            TPM_RETURNCMD | TPM_NONOTIFY,
                            pt.x,
                            pt.y,
                            0,
                            hwnd,
                            std::ptr::null(),
                        )
                    };
                    unsafe { DestroyMenu(menu) };
                    if let Some(action) = TrayMenuAction::from_menu_id(selected) {
                        (state.on_action)(action);
                    }
                }
                return 0;
            }
        }
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

#[cfg(target_os = "windows")]
fn create_tray_platform<F>(config: TrayConfig, on_action: F) -> Result<TrayHandle, ShellError>
where
    F: Fn(TrayMenuAction) + Send + Sync + 'static,
{
    use std::sync::Arc;
    use std::sync::atomic::{AtomicIsize, Ordering};
    use windows_sys::Win32::UI::{
        Shell::{NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NOTIFYICONDATAW, Shell_NotifyIconW},
        WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, DispatchMessageW, GWLP_USERDATA, GetMessageW,
            HWND_MESSAGE, IDI_APPLICATION, LoadIconW, MSG, RegisterClassExW, SetWindowLongPtrW,
            TranslateMessage, UnregisterClassW, WNDCLASSEXW,
        },
    };

    let class_name = wide_null(&format!("LatticeTrayClass_{}", config.app_id));
    let tooltip_wide: Vec<u16> = config.tooltip.encode_utf16().collect();
    let hwnd_slot = Arc::new(AtomicIsize::new(0));
    let thread_hwnd = Arc::clone(&hwnd_slot);
    let (tx, rx) = std::sync::mpsc::channel();
    let thread = std::thread::Builder::new()
        .name("lattice-tray".into())
        .spawn(move || {
            let wc = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(win_tray_proc),
                lpszClassName: class_name.as_ptr(),
                ..Default::default()
            };
            unsafe { RegisterClassExW(&wc) };
            let hwnd = unsafe {
                CreateWindowExW(
                    0,
                    class_name.as_ptr(),
                    std::ptr::null(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    HWND_MESSAGE,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null(),
                )
            };
            if hwnd.is_null() {
                let _ = tx.send(Err(ShellError::Io(
                    "could not create Windows tray window".into(),
                )));
                unsafe { UnregisterClassW(class_name.as_ptr(), std::ptr::null_mut()) };
                return;
            }
            let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
            nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
            nid.hWnd = hwnd;
            nid.uID = 1;
            nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
            nid.hIcon = unsafe { LoadIconW(std::ptr::null_mut(), IDI_APPLICATION) };
            nid.uCallbackMessage = TRAY_CALLBACK_MSG;
            let copy_len = tooltip_wide.len().min(nid.szTip.len().saturating_sub(1));
            nid.szTip[..copy_len].copy_from_slice(&tooltip_wide[..copy_len]);
            if unsafe { Shell_NotifyIconW(NIM_ADD, &nid) } == 0 {
                let _ = tx.send(Err(ShellError::Unavailable(
                    "Windows could not install tray icon".into(),
                )));
                unsafe {
                    DestroyWindow(hwnd);
                    UnregisterClassW(class_name.as_ptr(), std::ptr::null_mut());
                }
                return;
            }
            let state_ptr = Box::into_raw(Box::new(WinTrayState {
                on_action: Box::new(on_action),
            }));
            unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize) };
            thread_hwnd.store(hwnd as isize, Ordering::Release);
            let _ = tx.send(Ok(()));
            let mut msg = MSG::default();
            while unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } > 0 {
                unsafe {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            unsafe {
                drop(Box::from_raw(state_ptr));
                UnregisterClassW(class_name.as_ptr(), std::ptr::null_mut());
            }
        })
        .map_err(|e| ShellError::Io(format!("could not spawn tray thread: {e}")))?;

    match rx.recv() {
        Ok(Ok(())) => Ok(TrayHandle {
            hwnd: hwnd_slot,
            thread: Some(thread),
        }),
        Ok(Err(e)) => {
            let _ = thread.join();
            Err(e)
        }
        Err(_) => {
            let _ = thread.join();
            Err(ShellError::Io("tray thread exited unexpectedly".into()))
        }
    }
}

#[cfg(target_os = "macos")]
mod macos_tray {
    use super::{ShellError, TrayConfig, TrayMenuAction};
    use objc2::exception::catch;
    use objc2::rc::{Retained, autoreleasepool};
    use objc2::runtime::{NSObject, NSObjectProtocol};
    use objc2::{ClassType, DeclaredClass, declare_class, msg_send_id, mutability, sel};
    use objc2_app_kit::{
        NSMenu, NSMenuItem, NSStatusBar, NSStatusItem, NSVariableStatusItemLength,
    };
    use objc2_foundation::{MainThreadMarker, NSString, ns_string};
    use std::panic::AssertUnwindSafe;
    use std::sync::Arc;

    struct MacTrayTargetIvars {
        on_action: Arc<dyn Fn(TrayMenuAction) + Send + Sync>,
    }

    declare_class!(
        struct MacTrayTarget;

        unsafe impl ClassType for MacTrayTarget {
            type Super = NSObject;
            type Mutability = mutability::InteriorMutable;
            const NAME: &'static str = "LatticeMacTrayTarget";
        }

        impl DeclaredClass for MacTrayTarget {
            type Ivars = MacTrayTargetIvars;
        }

        unsafe impl MacTrayTarget {
            #[method(handleTrayMenuItem:)]
            fn handle_tray_menu_item(&self, sender: Option<&NSMenuItem>) {
                let Some(sender) = sender else {
                    return;
                };
                autoreleasepool(|_| {
                    let tag = unsafe { catch(AssertUnwindSafe(|| sender.tag())) };
                    if let Ok(raw_tag) = tag
                        && let Ok(id) = i32::try_from(raw_tag)
                        && let Some(action) = TrayMenuAction::from_menu_id(id)
                    {
                        let _ = std::panic::catch_unwind(AssertUnwindSafe(|| {
                            (self.ivars().on_action)(action);
                        }));
                    }
                });
            }
        }

        unsafe impl NSObjectProtocol for MacTrayTarget {}
    );

    impl MacTrayTarget {
        fn new(on_action: Arc<dyn Fn(TrayMenuAction) + Send + Sync>) -> Retained<Self> {
            let this = Self::alloc().set_ivars(MacTrayTargetIvars { on_action });
            unsafe { msg_send_id![super(this), init] }
        }
    }

    pub struct MacTrayHandle {
        item: Retained<NSStatusItem>,
        _menu: Retained<NSMenu>,
        _target: Retained<MacTrayTarget>,
    }

    impl Drop for MacTrayHandle {
        fn drop(&mut self) {
            if MainThreadMarker::new().is_none() {
                return;
            }
            autoreleasepool(|_| {
                let _ = unsafe {
                    catch(AssertUnwindSafe(|| {
                        self.item.setMenu(None);
                        self._menu.removeAllItems();
                        NSStatusBar::systemStatusBar().removeStatusItem(&self.item);
                    }))
                };
            });
        }
    }

    pub fn create<F>(config: TrayConfig, on_action: F) -> Result<MacTrayHandle, ShellError>
    where
        F: Fn(TrayMenuAction) + Send + Sync + 'static,
    {
        let Some(mtm) = MainThreadMarker::new() else {
            return Err(ShellError::Unavailable(
                "macOS system tray must be created on the main thread".into(),
            ));
        };
        let on_action: Arc<dyn Fn(TrayMenuAction) + Send + Sync> = Arc::new(on_action);
        autoreleasepool(|_| {
            unsafe {
                catch(AssertUnwindSafe(|| {
                    let title = NSString::from_str(&config.title);
                    let tooltip = NSString::from_str(&config.tooltip);
                    let target = MacTrayTarget::new(on_action);
                    let menu = NSMenu::initWithTitle(mtm.alloc(), &title);
                    for action in TrayMenuAction::ALL {
                        let label = NSString::from_str(action.label());
                        let menu_item = NSMenuItem::initWithTitle_action_keyEquivalent(
                            mtm.alloc(),
                            &label,
                            Some(sel!(handleTrayMenuItem:)),
                            ns_string!(""),
                        );
                        menu_item.setTarget(Some(&target));
                        menu_item.setTag(action.menu_id() as isize);
                        menu.addItem(&menu_item);
                    }
                    let status_bar = NSStatusBar::systemStatusBar();
                    let item = status_bar.statusItemWithLength(NSVariableStatusItemLength);
                    if let Some(button) = item.button(mtm) {
                        button.setTitle(&title);
                        button.setToolTip(Some(&tooltip));
                    }
                    item.setMenu(Some(&menu));
                    MacTrayHandle {
                        item,
                        _menu: menu,
                        _target: target,
                    }
                }))
            }
            .map_err(|_| ShellError::Io("macOS system tray threw an Objective-C exception".into()))
        })
    }
}

#[cfg(target_os = "macos")]
pub type TrayHandle = macos_tray::MacTrayHandle;

#[cfg(target_os = "macos")]
fn create_tray_platform<F>(config: TrayConfig, on_action: F) -> Result<TrayHandle, ShellError>
where
    F: Fn(TrayMenuAction) + Send + Sync + 'static,
{
    macos_tray::create(config, on_action)
}

#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
pub struct TrayHandle;

#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
fn create_tray_platform<F>(_config: TrayConfig, _on_action: F) -> Result<TrayHandle, ShellError>
where
    F: Fn(TrayMenuAction) + Send + Sync + 'static,
{
    Err(ShellError::Unavailable(
        "system tray is unsupported on this platform".into(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_config_validation_and_action_mapping_reject_invalid_values() {
        let good = TrayConfig {
            app_id: "dev.sesame.desktop".into(),
            title: "Sesame".into(),
            tooltip: "Sesame local vault".into(),
        };
        assert!(good.validate().is_ok());

        for bad in [
            TrayConfig {
                app_id: "../bad".into(),
                ..good.clone()
            },
            TrayConfig {
                title: "   ".into(),
                ..good.clone()
            },
            TrayConfig {
                title: "\nSesame\n".into(),
                ..good.clone()
            },
            TrayConfig {
                tooltip: "Line1\nLine2".into(),
                ..good.clone()
            },
            TrayConfig {
                tooltip: "\r\nSesame\t".into(),
                ..good.clone()
            },
        ] {
            assert!(bad.validate().is_err());
        }

        for action in [
            TrayMenuAction::Open,
            TrayMenuAction::QuickAccess,
            TrayMenuAction::Lock,
            TrayMenuAction::Quit,
        ] {
            assert_eq!(TrayMenuAction::from_id(action.id()), Some(action));
            assert_eq!(TrayMenuAction::from_menu_id(action.menu_id()), Some(action));
        }
        assert_eq!(TrayMenuAction::from_id("unknown"), None);
        assert_eq!(TrayMenuAction::from_menu_id(99), None);
        assert_eq!(
            TrayMenuAction::Lock.into_shell_event(),
            ShellEvent::TrayLock
        );
        assert_eq!(
            TrayMenuAction::Quit.into_shell_event(),
            ShellEvent::TrayQuit
        );
    }

    #[cfg(target_os = "linux")]
    mod linux;

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_tray_fails_closed_off_main_thread() {
        let err = std::thread::spawn(|| {
            create_tray(
                TrayConfig {
                    app_id: "dev.sesame.test".into(),
                    title: "Sesame".into(),
                    tooltip: "Sesame local vault".into(),
                },
                |_| {},
            )
            .err()
        })
        .join()
        .unwrap();
        assert!(matches!(err, Some(ShellError::Unavailable(_))));
    }
}
