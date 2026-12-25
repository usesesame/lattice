use super::{PlatformError, Window, error, handle};
use crate::platform::{TitleBar, TitleBarState, WindowCommand};
use std::cell::Cell;
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::Gdi::{
        GetMonitorInfoW, InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
        ScreenToClient,
    },
    UI::{
        HiDpi::GetDpiForWindow,
        Input::KeyboardAndMouse::{TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent},
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

fn id(bar: TitleBar) -> usize {
    (usize::from(bar.height) << 16) | usize::from(bar.button_width)
}

pub(super) fn install(window: &Window, bar: TitleBar) -> Result<(), PlatformError> {
    let hwnd = handle(window)?;
    attach(hwnd, bar)?;
    fit_initial_window(hwnd);
    Ok(())
}

fn fit_axis(start: i32, end: i32, min: i32, max: i32) -> Option<(i32, i32)> {
    let available = max.checked_sub(min)?;
    let size = end.checked_sub(start)?.min(available);
    (size > 0).then(|| (start.clamp(min, max - size), size))
}

fn fit_initial_window(hwnd: HWND) {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let mut frame = RECT::default();
    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    if monitor.is_null()
        || unsafe {
            GetMonitorInfoW(monitor, &mut info) == 0 || GetWindowRect(hwnd, &mut frame) == 0
        }
    {
        return;
    }
    let area = info.rcWork;
    if frame.left >= area.left
        && frame.top >= area.top
        && frame.right <= area.right
        && frame.bottom <= area.bottom
    {
        return;
    }
    let Some((x, width)) = fit_axis(frame.left, frame.right, area.left, area.right) else {
        return;
    };
    let Some((y, height)) = fit_axis(frame.top, frame.bottom, area.top, area.bottom) else {
        return;
    };
    unsafe {
        SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            x,
            y,
            width,
            height,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

fn attach(hwnd: HWND, bar: TitleBar) -> Result<(), PlatformError> {
    if bar.height == 0 || bar.button_width == 0 {
        return Err(error("empty title bar"));
    }
    if unsafe { SetWindowSubclass(hwnd, Some(frame), id(bar), 0) } == 0 {
        return Err(error("could not attach the Windows title bar"));
    }
    Ok(())
}

pub(super) fn command(window: &Window, command: WindowCommand) {
    match command {
        WindowCommand::Minimize => window.set_minimized(true),
        WindowCommand::ToggleMaximize => window.set_maximized(!window.is_maximized()),
        WindowCommand::Hide => window.set_visible(false),
        WindowCommand::ShowAndFocus => {
            window.set_minimized(false);
            window.set_visible(true);
            window.focus_window();
        }
        WindowCommand::Close => {
            if let Ok(hwnd) = handle(window) {
                unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) };
            }
        }
    }
}

thread_local! {
    static HOVER: Cell<Option<(HWND, WPARAM)>> = const { Cell::new(None) };
}

fn hovered(hwnd: HWND) -> WPARAM {
    HOVER
        .get()
        .filter(|(owner, _)| *owner == hwnd)
        .map_or(0, |(_, button)| button)
}

pub(super) fn state(window: &Window) -> TitleBarState {
    let hot = handle(window).map_or(0, hovered);
    TitleBarState {
        maximized: window.is_maximized(),
        hovered: match hot as u32 {
            HTMINBUTTON => Some(WindowCommand::Minimize),
            HTMAXBUTTON => Some(WindowCommand::ToggleMaximize),
            HTCLOSE => Some(WindowCommand::Close),
            _ => None,
        },
        ..TitleBarState::default()
    }
}

fn hit(bar: TitleBar, size: (i32, i32), point: POINT, dpi: u32, maximized: bool) -> u32 {
    let (width, height) = size;
    let POINT { x, y } = point;
    if !(0..width).contains(&x) || !(0..height).contains(&y) {
        return HTNOWHERE;
    }
    let pixels = |logical: i32| (logical as f64 * dpi as f64 / 96.).round() as i32;
    if !maximized {
        let edge = pixels(5).max(1);
        let horizontal = (x < edge, x >= width - edge);
        let vertical = (y < edge, y >= height - edge);
        match (horizontal, vertical) {
            ((true, _), (true, _)) => return HTTOPLEFT,
            ((_, true), (true, _)) => return HTTOPRIGHT,
            ((true, _), (_, true)) => return HTBOTTOMLEFT,
            ((_, true), (_, true)) => return HTBOTTOMRIGHT,
            ((true, _), _) => return HTLEFT,
            ((_, true), _) => return HTRIGHT,
            (_, (true, _)) => return HTTOP,
            (_, (_, true)) => return HTBOTTOM,
            _ => {}
        }
    }
    if y >= pixels(i32::from(bar.height)) {
        return HTCLIENT;
    }
    let w = i32::from(bar.button_width);
    let distance = width - x;
    if distance <= pixels(w) {
        HTCLOSE
    } else if distance <= pixels(2 * w) {
        HTMAXBUTTON
    } else if distance <= pixels(3 * w) {
        HTMINBUTTON
    } else {
        HTCAPTION
    }
}

fn screen_point(l: LPARAM) -> POINT {
    POINT {
        x: l as i16 as i32,
        y: (l >> 16) as i16 as i32,
    }
}

fn system_menu(hwnd: HWND, position: LPARAM) {
    let menu = unsafe { GetSystemMenu(hwnd, 0) };
    if menu.is_null() {
        return;
    }
    let zoomed = unsafe { IsZoomed(hwnd) != 0 };
    for command in [SC_RESTORE, SC_MOVE, SC_SIZE, SC_MAXIMIZE] {
        let enabled = (command == SC_RESTORE) == zoomed;
        let flags = if enabled { MF_ENABLED } else { MF_GRAYED };
        unsafe { EnableMenuItem(menu, command, MF_BYCOMMAND | flags) };
    }
    let point = screen_point(position);
    let command = unsafe {
        TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            point.x,
            point.y,
            0,
            hwnd,
            std::ptr::null(),
        )
    };
    if command > 0 {
        unsafe { PostMessageW(hwnd, WM_SYSCOMMAND, command as WPARAM, position) };
    }
}

unsafe extern "system" fn frame(
    hwnd: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    match message {
        WM_NCHITTEST => {
            let bar = TitleBar {
                height: (id >> 16) as u16,
                button_width: id as u16,
            };
            let mut point = screen_point(l);
            let mut rect = RECT::default();
            let dpi = unsafe { GetDpiForWindow(hwnd) };
            if dpi != 0
                && unsafe {
                    ScreenToClient(hwnd, &mut point) != 0 && GetClientRect(hwnd, &mut rect) != 0
                }
            {
                let maximized = unsafe { IsZoomed(hwnd) != 0 };
                return hit(bar, (rect.right, rect.bottom), point, dpi, maximized) as LRESULT;
            }
        }
        WM_NCRBUTTONDOWN if w == HTCAPTION as WPARAM => return 0,
        WM_NCRBUTTONUP if w == HTCAPTION as WPARAM => {
            system_menu(hwnd, l);
            return 0;
        }
        WM_NCMOUSEMOVE | WM_NCMOUSELEAVE => {
            let next = if message == WM_NCMOUSEMOVE
                && matches!(w as u32, HTMINBUTTON | HTMAXBUTTON | HTCLOSE)
            {
                w
            } else {
                0
            };
            if next != hovered(hwnd) {
                if next != 0 {
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_NONCLIENT | TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    if unsafe { TrackMouseEvent(&mut track) } != 0 {
                        HOVER.set(Some((hwnd, next)));
                    }
                } else {
                    HOVER.set(None);
                }
                unsafe {
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                }
            }
        }
        WM_NCDESTROY => {
            if hovered(hwnd) != 0 {
                HOVER.set(None);
            }
            unsafe { RemoveWindowSubclass(hwnd, Some(frame), id) };
        }
        _ => {}
    }
    unsafe { DefSubclassProc(hwnd, message, w, l) }
}

#[cfg(test)]
mod tests {
    use super::*;
    const BAR: TitleBar = TitleBar {
        height: 36,
        button_width: 46,
    };

    #[test]
    fn opening_bounds_keep_the_caption_and_bottom_above_the_taskbar() {
        assert_eq!(fit_axis(80, 840, 0, 728), Some((0, 728)));
        assert_eq!(fit_axis(50, 1050, 0, 1280), Some((50, 1000)));
        assert_eq!(fit_axis(420, 1420, 0, 1280), Some((280, 1000)));
        assert_eq!(fit_axis(-1450, -450, -1360, -40), Some((-1360, 1000)));
        assert_eq!(fit_axis(-200, 940, 48, 768), Some((48, 720)));
        assert_eq!(fit_axis(42, 42, 0, 768), None);
        assert_eq!(fit_axis(50, 350, 0, 0), None);
        assert_eq!(fit_axis(i32::MIN, 5, 0, 960), None);
    }

    #[test]
    fn native_hit_testing_is_opt_in_and_destroying_the_window_clears_hover() {
        use std::ptr::{null, null_mut};
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                windows_sys::core::w!("STATIC"),
                null(),
                WS_POPUP,
                -1100,
                -400,
                1000,
                760,
                null_mut(),
                null_mut(),
                null_mut(),
                null(),
            )
        };
        assert!(!hwnd.is_null());
        let dpi = unsafe { GetDpiForWindow(hwnd) } as i32;
        let x = -1100 + 1000 - 69 * dpi / 96;
        let y = -400 + 18 * dpi / 96;
        let position = ((y as u16 as isize) << 16) | (x as u16 as isize);
        let target = || unsafe { SendMessageW(hwnd, WM_NCHITTEST, 0, position) as u32 };
        assert!(
            attach(
                hwnd,
                TitleBar {
                    button_width: 0,
                    ..BAR
                }
            )
            .is_err()
        );
        assert_ne!(target(), HTMAXBUTTON);
        attach(hwnd, BAR).unwrap();
        assert_eq!(target(), HTMAXBUTTON);
        HOVER.set(Some((hwnd, HTMAXBUTTON as WPARAM)));
        unsafe { SendMessageW(hwnd, WM_NCMOUSELEAVE, 0, 0) };
        assert_eq!(hovered(hwnd), 0);
        HOVER.set(Some((hwnd, HTCLOSE as WPARAM)));
        assert_ne!(unsafe { DestroyWindow(hwnd) }, 0);
        assert_eq!(hovered(hwnd), 0);
    }

    #[test]
    fn scale_preserves_the_caption_buttons_and_client_boundary() {
        for dpi in [96, 120, 144, 192] {
            let at = |x, y| hit(BAR, (1000, 760), POINT { x, y }, dpi, false);
            let unit = dpi as i32;
            assert_eq!(at(300, 20), HTCAPTION);
            assert_eq!(at(1000 - 115 * unit / 96, 20), HTMINBUTTON);
            assert_eq!(at(1000 - 69 * unit / 96, 20), HTMAXBUTTON);
            assert_eq!(at(1000 - 23 * unit / 96, 20), HTCLOSE);
            assert_eq!(at(980, 36 * unit / 96), HTCLIENT);
        }
    }

    #[test]
    fn restored_edges_resize_and_maximized_corners_remain_usable() {
        let at = |x, y, zoom| hit(BAR, (390, 800), POINT { x, y }, 96, zoom);
        for (x, y, part) in [
            (0, 0, HTTOPLEFT),
            (200, 0, HTTOP),
            (389, 0, HTTOPRIGHT),
            (0, 200, HTLEFT),
            (389, 200, HTRIGHT),
            (0, 799, HTBOTTOMLEFT),
            (200, 799, HTBOTTOM),
            (389, 799, HTBOTTOMRIGHT),
        ] {
            assert_eq!(at(x, y, false), part);
        }
        assert_eq!(at(0, 0, true), HTCAPTION);
        assert_eq!(at(389, 0, true), HTCLOSE);
        assert_eq!(at(389, 799, true), HTCLIENT);
        assert_eq!(at(-1, 20, false), HTNOWHERE);
        assert_eq!(at(390, 20, false), HTNOWHERE);
    }

    #[test]
    fn monitors_above_and_left_have_signed_coordinates() {
        let p = screen_point(((-300i32 as u16 as isize) << 16) | (-1024i32 as u16 as isize));
        assert_eq!((p.x, p.y), (-1024, -300));
    }
}
