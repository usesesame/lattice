pub mod autostart;
pub mod file_dialog;
#[cfg(target_os = "linux")]
mod hyprland;
pub mod quick_access;
pub mod single_instance;
pub mod tray;
pub mod url;

pub use autostart::{
    Autostart, AutostartSpec, MINIMIZED_LAUNCH_ARG, launched_minimized, render_macos_launch_agent,
    render_windows_run_value, render_xdg_desktop_entry,
};
pub use file_dialog::{
    FileFilter, OpenFileRequest, SaveFileRequest, build_win32_filter_utf16,
    collect_allowed_extensions, decode_file_uri, decode_win32_dialog_path, open_file, save_file,
    validate_filter, validate_open_request, validate_posix_dialog_path, validate_save_request,
    validate_suggested_name,
};
pub use quick_access::{
    BLUR_GRACE, BLUR_POINTER_LINGER, BlurStep, DEFAULT_QUICK_ACCESS_SHORTCUT, GlobalShortcut,
    GlobalShortcutHandle, QuickAccessShortcut, ShortcutKey, ShortcutModifiers, blur_step,
    parse_shortcut, register_global_shortcut,
};
pub use single_instance::{
    ActivationKind, SingleInstance, SingleInstanceGuard, SingleInstanceRole,
};
pub use tray::{TrayConfig, TrayHandle, TrayMenuAction, TrayPicture, TrayReport, create_tray};
pub use url::{UrlPolicy, open_external_url, strip_query_and_fragment, validate_external_url};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShellError {
    InvalidInput(&'static str),
    Rejected(&'static str),
    Unavailable(String),
    Io(String),
}

impl std::fmt::Display for ShellError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ShellError::InvalidInput(msg) => f.write_str(msg),
            ShellError::Rejected(msg) => f.write_str(msg),
            ShellError::Unavailable(msg) => f.write_str(msg),
            ShellError::Io(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for ShellError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellEvent {
    Activate,
    QuickAccess,
    TrayLock,
    TrayQuit,
}

impl ShellEvent {
    pub fn is_session_input(self) -> bool {
        matches!(self, ShellEvent::QuickAccess)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShellCapabilities {
    pub external_url: bool,
    pub file_dialogs: bool,
    pub single_instance: bool,
    pub autostart: bool,
    pub system_tray: bool,
    pub global_shortcuts: bool,
    pub minimized_startup: bool,
}

pub fn validate_app_id(app_id: &str) -> Result<&str, ShellError> {
    if app_id.is_empty() || app_id.len() > 64 {
        return Err(ShellError::InvalidInput(
            "app_id must be 1 to 64 ASCII characters",
        ));
    }
    if app_id.starts_with('.') || app_id.ends_with('.') || app_id.contains("..") {
        return Err(ShellError::InvalidInput(
            "app_id cannot start or end with a dot or contain '..'",
        ));
    }
    if !app_id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
    {
        return Err(ShellError::InvalidInput(
            "app_id may contain only ASCII letters, digits, '.', '-', and '_'",
        ));
    }
    Ok(app_id)
}

pub fn capabilities() -> ShellCapabilities {
    #[cfg(target_os = "linux")]
    {
        let portal = linux_portal_available();
        ShellCapabilities {
            external_url: portal || std::path::Path::new("/usr/bin/xdg-open").is_file(),
            file_dialogs: portal,
            single_instance: true,
            autostart: true,
            system_tray: tray::linux_bus_available(),
            global_shortcuts: hyprland::Hyprland::running().is_some()
                || quick_access::linux_portal_available(),
            minimized_startup: true,
        }
    }
    #[cfg(target_os = "windows")]
    {
        ShellCapabilities {
            external_url: true,
            file_dialogs: true,
            single_instance: true,
            autostart: true,
            system_tray: true,
            global_shortcuts: true,
            minimized_startup: true,
        }
    }
    #[cfg(target_os = "macos")]
    {
        ShellCapabilities {
            external_url: std::path::Path::new("/usr/bin/open").is_file(),
            file_dialogs: true,
            single_instance: true,
            autostart: true,
            system_tray: true,
            global_shortcuts: true,
            minimized_startup: true,
        }
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    {
        ShellCapabilities {
            external_url: false,
            file_dialogs: false,
            single_instance: false,
            autostart: false,
            system_tray: false,
            global_shortcuts: false,
            minimized_startup: false,
        }
    }
}

#[cfg(target_os = "linux")]
fn linux_portal_available() -> bool {
    let Ok(conn) = zbus::blocking::Connection::session() else {
        return false;
    };
    let owned = conn
        .call_method(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus"),
            "NameHasOwner",
            &("org.freedesktop.portal.Desktop",),
        )
        .ok()
        .and_then(|reply| reply.body().deserialize::<bool>().ok())
        .unwrap_or(false);
    if owned {
        return true;
    }
    conn.call_method(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        Some("org.freedesktop.DBus"),
        "ListActivatableNames",
        &(),
    )
    .ok()
    .and_then(|reply| reply.body().deserialize::<Vec<String>>().ok())
    .is_some_and(|names| names.iter().any(|n| n == "org.freedesktop.portal.Desktop"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_id_validation_rejects_traversal_and_special_chars() {
        assert_eq!(
            validate_app_id("dev.sesame.desktop").unwrap(),
            "dev.sesame.desktop"
        );
        assert_eq!(validate_app_id("sesame_app-1").unwrap(), "sesame_app-1");
        for bad in [
            "",
            ".hidden",
            "trailing.",
            "a..b",
            "../escape",
            "a/b",
            "a\\b",
            "has space",
            "has\0nul",
            "has\nnewline",
            &"a".repeat(65),
        ] {
            assert!(validate_app_id(bad).is_err(), "expected error for {bad:?}");
        }
    }
}
