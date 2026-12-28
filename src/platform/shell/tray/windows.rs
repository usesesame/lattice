use super::{TrayConfig, TrayMenuAction, TrayReport};
use crate::platform::shell::ShellError;
use std::cell::Cell;
use std::sync::mpsc;
use std::thread::JoinHandle;
use windows_sys::Win32::Foundation::{HMODULE, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
    Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, GWLP_USERDATA, GetCursorPos, GetMessageW, GetSystemMetrics,
    GetWindowLongPtrW, HICON, IDI_APPLICATION, IMAGE_ICON, KillTimer, LR_DEFAULTCOLOR, LoadIconW,
    LoadImageW, MF_STRING, MSG, PostMessageW, PostQuitMessage, RegisterClassExW,
    RegisterWindowMessageW, SM_CXSMICON, SM_CYSMICON, SetForegroundWindow, SetTimer,
    SetWindowLongPtrW, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu,
    TranslateMessage, UnregisterClassW, WM_APP, WM_CLOSE, WM_DESTROY, WM_LBUTTONDBLCLK,
    WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WM_TIMER, WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_POPUP,
};

const CLICKED: u32 = WM_APP + 1;
const END: u32 = WM_APP + 2;
const RETRY: usize = 1;
const RETRIES: u32 = 7;
const FIRST_RETRY_MS: u32 = 500;

pub struct TrayHandle {
    window: isize,
    thread: Option<JoinHandle<()>>,
}

impl Drop for TrayHandle {
    fn drop(&mut self) {
        unsafe { PostMessageW(self.window as HWND, END, 0, 0) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

type Add = Box<dyn Fn(&NOTIFYICONDATAW) -> bool + Send>;

pub(super) struct Taskbar {
    pub add: Add,
    pub pictures: fn() -> HMODULE,
}

impl Default for Taskbar {
    fn default() -> Self {
        Self {
            add: Box::new(|icon| unsafe {
                Shell_NotifyIconW(NIM_ADD, icon) != 0 || Shell_NotifyIconW(NIM_MODIFY, icon) != 0
            }),
            pictures: || unsafe { GetModuleHandleW(std::ptr::null()) },
        }
    }
}

struct Tray {
    icon: NOTIFYICONDATAW,
    add: Add,
    taskbar_created: u32,
    retries: Cell<u32>,
    report: Box<dyn Fn(TrayReport) + Send + Sync>,
}

impl Tray {
    fn place(&self) {
        let placed = (self.add)(&self.icon);
        if placed {
            self.retries.set(0);
        } else if self.retries.get() < RETRIES {
            let wait = FIRST_RETRY_MS << self.retries.get();
            unsafe { SetTimer(self.icon.hWnd, RETRY, wait, None) };
            self.retries.set(self.retries.get() + 1);
        }
        (self.report)(TrayReport::Shown(placed));
    }

    fn open_menu(&self) {
        let window = self.icon.hWnd;
        let menu = unsafe { CreatePopupMenu() };
        if menu.is_null() {
            return;
        }
        for action in TrayMenuAction::ALL {
            let label = wide(action.label());
            unsafe { AppendMenuW(menu, MF_STRING, action.menu_id() as usize, label.as_ptr()) };
        }
        let mut at = POINT::default();
        let chosen = unsafe {
            GetCursorPos(&mut at);
            SetForegroundWindow(window);
            let chosen = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
                at.x,
                at.y,
                0,
                window,
                std::ptr::null(),
            );
            PostMessageW(window, WM_NULL, 0, 0);
            DestroyMenu(menu);
            chosen
        };
        if let Some(action) = TrayMenuAction::from_menu_id(chosen) {
            (self.report)(TrayReport::Chosen(action));
        }
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

pub(super) fn picture(module: HMODULE, resource: Option<u16>) -> HICON {
    let own = resource.map(|id| unsafe {
        LoadImageW(
            module,
            usize::from(id) as *const u16,
            IMAGE_ICON,
            GetSystemMetrics(SM_CXSMICON),
            GetSystemMetrics(SM_CYSMICON),
            LR_DEFAULTCOLOR,
        )
    });
    own.filter(|icon| !icon.is_null())
        .unwrap_or_else(|| unsafe { LoadIconW(std::ptr::null_mut(), IDI_APPLICATION) })
}

unsafe extern "system" fn answer(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let tray = unsafe { GetWindowLongPtrW(window, GWLP_USERDATA) } as *const Tray;
    let Some(tray) = (unsafe { tray.as_ref() }) else {
        return unsafe { DefWindowProcW(window, message, wparam, lparam) };
    };
    match message {
        WM_CLOSE => {}
        END => unsafe {
            Shell_NotifyIconW(NIM_DELETE, &tray.icon);
            DestroyWindow(window);
        },
        WM_DESTROY => unsafe {
            SetWindowLongPtrW(window, GWLP_USERDATA, 0);
            PostQuitMessage(0);
        },
        WM_TIMER if wparam == RETRY => {
            unsafe { KillTimer(window, RETRY) };
            tray.place();
        }
        CLICKED => match (lparam & 0xffff) as u32 {
            WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
                (tray.report)(TrayReport::Chosen(TrayMenuAction::Open));
            }
            WM_RBUTTONUP => tray.open_menu(),
            _ => {}
        },
        _ if message == tray.taskbar_created => {
            tray.retries.set(0);
            tray.place();
        }
        _ => return unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
    0
}

pub(super) fn class_name(app_id: &str) -> Vec<u16> {
    wide(&format!("LatticeTrayClass_{app_id}"))
}

fn serve(
    config: &TrayConfig,
    taskbar: Taskbar,
    report: Box<dyn Fn(TrayReport) + Send + Sync>,
    opened: &mpsc::Sender<Option<isize>>,
) {
    let class = class_name(&config.app_id);
    let description = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(answer),
        lpszClassName: class.as_ptr(),
        ..Default::default()
    };
    let window = unsafe {
        RegisterClassExW(&description);
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class.as_ptr(),
            std::ptr::null(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null(),
        )
    };
    if window.is_null() {
        let _ = opened.send(None);
        return;
    }
    let mut icon = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: window,
        uID: config.windows_id,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        hIcon: picture((taskbar.pictures)(), config.windows_icon),
        uCallbackMessage: CLICKED,
        ..Default::default()
    };
    let tip = wide(&config.tooltip);
    icon.szTip[..tip.len()].copy_from_slice(&tip);
    let tray = Box::new(Tray {
        icon,
        add: taskbar.add,
        taskbar_created: unsafe { RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()) },
        retries: Cell::new(0),
        report,
    });
    unsafe { SetWindowLongPtrW(window, GWLP_USERDATA, &raw const *tray as isize) };
    tray.place();
    let _ = opened.send(Some(window as isize));
    let mut message = MSG::default();
    while unsafe { GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) } > 0 {
        unsafe {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    drop(tray);
    unsafe { UnregisterClassW(class.as_ptr(), std::ptr::null_mut()) };
}

pub(super) fn create(
    config: TrayConfig,
    taskbar: Taskbar,
    report: impl Fn(TrayReport) + Send + Sync + 'static,
) -> Result<TrayHandle, ShellError> {
    let (opened, window) = mpsc::channel();
    let thread = std::thread::Builder::new()
        .name("lattice-tray".into())
        .spawn(move || serve(&config, taskbar, Box::new(report), &opened))
        .map_err(|e| ShellError::Io(format!("could not start the tray thread: {e}")))?;
    match window.recv() {
        Ok(Some(window)) => Ok(TrayHandle {
            window,
            thread: Some(thread),
        }),
        _ => {
            let _ = thread.join();
            Err(ShellError::Io(
                "could not create the Windows tray window".into(),
            ))
        }
    }
}
