use super::*;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Shell::{
    NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW, NOTIFYICONIDENTIFIER, Shell_NotifyIconGetRect,
    Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetParent, IsWindow, IsWindowVisible, RegisterWindowMessageW, SendMessageW,
    WM_CLOSE,
};

const ID: u32 = 2;

struct Taskbar {
    tray: Option<TrayHandle>,
    reports: Receiver<TrayReport>,
    window: HWND,
}

impl Taskbar {
    fn new(app_id: &str) -> Self {
        let (sent, reports) = mpsc::channel();
        let config = TrayConfig {
            app_id: app_id.into(),
            title: "Harbour".into(),
            tooltip: "Harbour".into(),
            windows_icon: Some(1),
            windows_id: ID,
            ..TrayConfig::default()
        };
        let tray = create_tray(config, move |report| sent.send(report).unwrap()).unwrap();
        let class = super::super::windows::class_name(app_id);
        let window = unsafe { FindWindowW(class.as_ptr(), std::ptr::null()) };
        assert!(!window.is_null());
        Self {
            tray: Some(tray),
            reports,
            window,
        }
    }

    fn report(&self) -> TrayReport {
        self.reports.recv_timeout(Duration::from_secs(5)).unwrap()
    }

    fn icon(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.window,
            uID: ID,
            ..Default::default()
        }
    }

    fn holds_the_icon(&self) -> bool {
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &self.icon()) != 0 }
    }
}

#[test]
fn the_icon_comes_back_when_the_taskbar_is_made_again() {
    let bar = Taskbar::new("dev.lattice.taskbar");
    assert_eq!(bar.report(), TrayReport::Shown(true));
    assert!(bar.holds_the_icon());
    let place = NOTIFYICONIDENTIFIER {
        cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
        hWnd: bar.window,
        uID: ID,
        ..Default::default()
    };
    let mut area = Default::default();
    assert_eq!(unsafe { Shell_NotifyIconGetRect(&place, &mut area) }, 0);
    assert!(unsafe { Shell_NotifyIconW(NIM_DELETE, &bar.icon()) } != 0);
    assert!(!bar.holds_the_icon());

    let name: Vec<u16> = "TaskbarCreated".encode_utf16().chain([0]).collect();
    unsafe { SendMessageW(bar.window, RegisterWindowMessageW(name.as_ptr()), 0, 0) };
    assert_eq!(bar.report(), TrayReport::Shown(true));
    assert!(bar.holds_the_icon());
}

#[test]
fn only_its_handle_takes_the_icon_away() {
    let mut bar = Taskbar::new("dev.lattice.close");
    assert_eq!(bar.report(), TrayReport::Shown(true));
    unsafe {
        assert!(GetParent(bar.window).is_null());
        assert_eq!(IsWindowVisible(bar.window), 0);
        SendMessageW(bar.window, WM_CLOSE, 0, 0);
        assert_ne!(IsWindow(bar.window), 0);
    }
    assert!(bar.holds_the_icon());
    drop(bar.tray.take());
    assert_eq!(unsafe { IsWindow(bar.window) }, 0);
    assert!(!bar.holds_the_icon());
}
