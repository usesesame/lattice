use super::title_bar::{Bar, Delivery, Grab, Support, window_buttons};
use super::{
    App, Button, ClipboardRequest, Cursor, Event, FrameBackend, KeyEvent, Modifiers, PlatformError,
    RendererChoice, TitleBarState, Waker, WindowButtons, WindowCommand, WindowOptions, access,
    requires_presented_target, settings, xkb,
};
use crate::raster::{Canvas, PixelRect};
use crate::secret::Secret;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::fd::{AsFd, BorrowedFd, OwnedFd};
use rustix::pipe::{PipeFlags, pipe_with};
use std::ffi::{CStr, CString, c_char, c_int, c_long, c_uint, c_ulong, c_void};
use std::ptr::{null, null_mut};
use std::sync::Arc;
use std::time::{Duration, Instant};
use zeroize::Zeroize;

type Display = c_void;
type Visual = c_void;
type GC = *mut c_void;
type Window = c_ulong;
type Atom = c_ulong;
type Time = c_ulong;
type KeySym = c_ulong;
type CursorId = c_ulong;
type Bool = c_int;
type XErrorHandler = Option<unsafe extern "C" fn(*mut Display, *mut c_void) -> c_int>;

const RTLD_LAZY: c_int = 1;
const RTLD_LOCAL: c_int = 0;

const KEY_PRESS: c_int = 2;
const KEY_RELEASE: c_int = 3;
const BUTTON_PRESS: c_int = 4;
const BUTTON_RELEASE: c_int = 5;
const MOTION_NOTIFY: c_int = 6;
const LEAVE_NOTIFY: c_int = 8;
const FOCUS_IN: c_int = 9;
const FOCUS_OUT: c_int = 10;
const EXPOSE: c_int = 12;
const CONFIGURE_NOTIFY: c_int = 22;
const PROPERTY_NOTIFY: c_int = 28;
const SELECTION_CLEAR: c_int = 29;
const SELECTION_REQUEST: c_int = 30;
const SELECTION_NOTIFY: c_int = 31;
const CLIENT_MESSAGE: c_int = 33;

const KEY_PRESS_MASK: c_long = 1 << 0;
const KEY_RELEASE_MASK: c_long = 1 << 1;
const BUTTON_PRESS_MASK: c_long = 1 << 2;
const BUTTON_RELEASE_MASK: c_long = 1 << 3;
const LEAVE_WINDOW_MASK: c_long = 1 << 5;
const POINTER_MOTION_MASK: c_long = 1 << 6;
const EXPOSURE_MASK: c_long = 1 << 15;
const STRUCTURE_NOTIFY_MASK: c_long = 1 << 17;
const SUBSTRUCTURE_NOTIFY_MASK: c_long = 1 << 19;
const SUBSTRUCTURE_REDIRECT_MASK: c_long = 1 << 20;
const FOCUS_CHANGE_MASK: c_long = 1 << 21;
const PROPERTY_CHANGE_MASK: c_long = 1 << 22;

const SHIFT_MASK: c_uint = 1 << 0;
const LOCK_MASK: c_uint = 1 << 1;
const CONTROL_MASK: c_uint = 1 << 2;
const MOD1_MASK: c_uint = 1 << 3;
const MOD4_MASK: c_uint = 1 << 6;

const PROP_MODE_REPLACE: c_int = 0;
const Z_PIXMAP: c_int = 2;
const XC_X_CURSOR: c_uint = 0;
const XC_BOTTOM_LEFT_CORNER: c_uint = 12;
const XC_BOTTOM_RIGHT_CORNER: c_uint = 14;
const XC_FLEUR: c_uint = 52;
const XC_HAND2: c_uint = 60;
const XC_LEFT_PTR: c_uint = 68;
const XC_SB_H_DOUBLE_ARROW: c_uint = 108;
const XC_SB_V_DOUBLE_ARROW: c_uint = 116;
const XC_XTERM: c_uint = 152;
const CURRENT_TIME: Time = 0;
const ANY_PROPERTY_TYPE: Atom = 0;
const XA_ATOM: Atom = 4;
const XA_CARDINAL: Atom = 6;
const XA_STRING: Atom = 31;

const NET_WM_STATE_TOGGLE: c_long = 2;
const NET_WM_MOVERESIZE_MOVE: c_long = 8;
const NET_WM_MOVERESIZE_CANCEL: c_long = 11;
const FROM_APPLICATION: c_long = 1;
const CANCEL_MOVE: [c_long; 5] = [0, 0, NET_WM_MOVERESIZE_CANCEL, 0, FROM_APPLICATION];
const MAX_PROPERTY_VALUES: c_long = 1024;
const MAX_CLIPBOARD_BYTES: usize = 4 * 1024 * 1024;
const PASTE_TIMEOUT: Duration = Duration::from_secs(5);
const FRAME_PACE_INTERVAL: Duration = Duration::from_micros(16_667);
const MAX_DIM: u32 = 16_384;
const MAX_PIXELS: u64 = 8_192 * 4_096;
const SCROLL_STEP: f32 = 48.0;

unsafe extern "C" fn ignore_x11_error(_display: *mut Display, _error: *mut c_void) -> c_int {
    0
}

#[repr(C)]
#[derive(Clone, Copy)]
struct XKeyEvent {
    type_: c_int,
    serial: c_ulong,
    send_event: Bool,
    display: *mut Display,
    window: Window,
    root: Window,
    subwindow: Window,
    time: Time,
    x: c_int,
    y: c_int,
    x_root: c_int,
    y_root: c_int,
    state: c_uint,
    keycode: c_uint,
    same_screen: Bool,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct XButtonEvent {
    type_: c_int,
    serial: c_ulong,
    send_event: Bool,
    display: *mut Display,
    window: Window,
    root: Window,
    subwindow: Window,
    time: Time,
    x: c_int,
    y: c_int,
    x_root: c_int,
    y_root: c_int,
    state: c_uint,
    button: c_uint,
    same_screen: Bool,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct XMotionEvent {
    type_: c_int,
    serial: c_ulong,
    send_event: Bool,
    display: *mut Display,
    window: Window,
    root: Window,
    subwindow: Window,
    time: Time,
    x: c_int,
    y: c_int,
    x_root: c_int,
    y_root: c_int,
    state: c_uint,
    is_hint: c_char,
    same_screen: Bool,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct XConfigureEvent {
    type_: c_int,
    serial: c_ulong,
    send_event: Bool,
    display: *mut Display,
    event: Window,
    window: Window,
    x: c_int,
    y: c_int,
    width: c_int,
    height: c_int,
    border_width: c_int,
    above: Window,
    override_redirect: Bool,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct XPropertyEvent {
    type_: c_int,
    serial: c_ulong,
    send_event: Bool,
    display: *mut Display,
    window: Window,
    atom: Atom,
    time: Time,
    state: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct XClientMessageEvent {
    type_: c_int,
    serial: c_ulong,
    send_event: Bool,
    display: *mut Display,
    window: Window,
    message_type: Atom,
    format: c_int,
    data: [c_long; 5],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct XSelectionRequestEvent {
    type_: c_int,
    serial: c_ulong,
    send_event: Bool,
    display: *mut Display,
    owner: Window,
    requestor: Window,
    selection: Atom,
    target: Atom,
    property: Atom,
    time: Time,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct XSelectionEvent {
    type_: c_int,
    serial: c_ulong,
    send_event: Bool,
    display: *mut Display,
    requestor: Window,
    selection: Atom,
    target: Atom,
    property: Atom,
    time: Time,
}

#[repr(C)]
union XEvent {
    type_: c_int,
    key: XKeyEvent,
    button: XButtonEvent,
    motion: XMotionEvent,
    configure: XConfigureEvent,
    property: XPropertyEvent,
    client: XClientMessageEvent,
    selection_request: XSelectionRequestEvent,
    selection: XSelectionEvent,
    pad: [c_long; 24],
}

#[repr(C)]
struct XClassHint {
    res_name: *mut c_char,
    res_class: *mut c_char,
}

#[repr(C)]
struct XImage {
    width: c_int,
    height: c_int,
    xoffset: c_int,
    format: c_int,
    data: *mut c_char,
    byte_order: c_int,
    bitmap_unit: c_int,
    bitmap_bit_order: c_int,
    bitmap_pad: c_int,
    depth: c_int,
    bytes_per_line: c_int,
    bits_per_pixel: c_int,
    red_mask: c_ulong,
    green_mask: c_ulong,
    blue_mask: c_ulong,
}

unsafe extern "C" {
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dlclose(handle: *mut c_void) -> c_int;
}

struct X11Lib {
    handle: *mut c_void,
    init_threads: Option<unsafe extern "C" fn() -> c_int>,
    set_error_handler: unsafe extern "C" fn(XErrorHandler) -> XErrorHandler,
    open_display: unsafe extern "C" fn(*const c_char) -> *mut Display,
    close_display: unsafe extern "C" fn(*mut Display) -> c_int,
    connection_number: unsafe extern "C" fn(*mut Display) -> c_int,
    default_screen: unsafe extern "C" fn(*mut Display) -> c_int,
    root_window: unsafe extern "C" fn(*mut Display, c_int) -> Window,
    default_visual: unsafe extern "C" fn(*mut Display, c_int) -> *mut Visual,
    default_depth: unsafe extern "C" fn(*mut Display, c_int) -> c_int,
    default_gc: unsafe extern "C" fn(*mut Display, c_int) -> GC,
    create_simple_window: unsafe extern "C" fn(
        *mut Display,
        Window,
        c_int,
        c_int,
        c_uint,
        c_uint,
        c_uint,
        c_ulong,
        c_ulong,
    ) -> Window,
    destroy_window: unsafe extern "C" fn(*mut Display, Window) -> c_int,
    map_window: unsafe extern "C" fn(*mut Display, Window) -> c_int,
    unmap_window: unsafe extern "C" fn(*mut Display, Window) -> c_int,
    raise_window: unsafe extern "C" fn(*mut Display, Window) -> c_int,
    iconify_window: unsafe extern "C" fn(*mut Display, Window, c_int) -> c_int,
    store_name: unsafe extern "C" fn(*mut Display, Window, *const c_char) -> c_int,
    alloc_class_hint: unsafe extern "C" fn() -> *mut XClassHint,
    set_class_hint: unsafe extern "C" fn(*mut Display, Window, *mut XClassHint) -> c_int,
    free: unsafe extern "C" fn(*mut c_void) -> c_int,
    intern_atom: unsafe extern "C" fn(*mut Display, *const c_char, Bool) -> Atom,
    set_wm_protocols: unsafe extern "C" fn(*mut Display, Window, *mut Atom, c_int) -> c_int,
    select_input: unsafe extern "C" fn(*mut Display, Window, c_long) -> c_int,
    flush: unsafe extern "C" fn(*mut Display) -> c_int,
    pending: unsafe extern "C" fn(*mut Display) -> c_int,
    next_event: unsafe extern "C" fn(*mut Display, *mut XEvent) -> c_int,
    ungrab_pointer: unsafe extern "C" fn(*mut Display, Time) -> c_int,
    create_font_cursor: unsafe extern "C" fn(*mut Display, c_uint) -> CursorId,
    define_cursor: unsafe extern "C" fn(*mut Display, Window, CursorId) -> c_int,
    free_cursor: unsafe extern "C" fn(*mut Display, CursorId) -> c_int,
    send_event: unsafe extern "C" fn(*mut Display, Window, Bool, c_long, *mut XEvent) -> c_int,
    lookup_keysym: unsafe extern "C" fn(*mut XKeyEvent, c_int) -> KeySym,
    create_image: unsafe extern "C" fn(
        *mut Display,
        *mut Visual,
        c_uint,
        c_int,
        c_int,
        *mut c_char,
        c_uint,
        c_uint,
        c_int,
        c_int,
    ) -> *mut XImage,
    put_image: unsafe extern "C" fn(
        *mut Display,
        Window,
        GC,
        *mut XImage,
        c_int,
        c_int,
        c_int,
        c_int,
        c_uint,
        c_uint,
    ) -> c_int,
    destroy_image: unsafe extern "C" fn(*mut XImage) -> c_int,
    set_selection_owner: unsafe extern "C" fn(*mut Display, Atom, Window, Time) -> c_int,
    get_selection_owner: unsafe extern "C" fn(*mut Display, Atom) -> Window,
    convert_selection: unsafe extern "C" fn(*mut Display, Atom, Atom, Atom, Window, Time) -> c_int,
    change_property: unsafe extern "C" fn(
        *mut Display,
        Window,
        Atom,
        Atom,
        c_int,
        c_int,
        *const u8,
        c_int,
    ) -> c_int,
    get_window_property: unsafe extern "C" fn(
        *mut Display,
        Window,
        Atom,
        c_long,
        c_long,
        Bool,
        Atom,
        *mut Atom,
        *mut c_int,
        *mut c_ulong,
        *mut c_ulong,
        *mut *mut u8,
    ) -> c_int,
    delete_property: unsafe extern "C" fn(*mut Display, Window, Atom) -> c_int,
}

unsafe fn load_sym<T>(handle: *mut c_void, name: &CStr) -> Result<T, PlatformError> {
    let ptr = unsafe { dlsym(handle, name.as_ptr()) };
    if ptr.is_null() {
        return Err(PlatformError(format!(
            "X11: missing libX11 symbol {}",
            name.to_string_lossy()
        )));
    }
    Ok(unsafe { std::mem::transmute_copy(&ptr) })
}

unsafe fn load_opt_sym<T>(handle: *mut c_void, name: &CStr) -> Option<T> {
    let ptr = unsafe { dlsym(handle, name.as_ptr()) };
    if ptr.is_null() {
        None
    } else {
        Some(unsafe { std::mem::transmute_copy(&ptr) })
    }
}

impl X11Lib {
    fn load() -> Result<Self, PlatformError> {
        let handle = unsafe { dlopen(c"libX11.so.6".as_ptr(), RTLD_LAZY | RTLD_LOCAL) };
        if handle.is_null() {
            return Err(PlatformError(
                "X11 fallback unavailable: could not load libX11.so.6".into(),
            ));
        }
        let loaded = (|| unsafe {
            Ok(Self {
                handle,
                init_threads: load_opt_sym(handle, c"XInitThreads"),
                set_error_handler: load_sym(handle, c"XSetErrorHandler")?,
                open_display: load_sym(handle, c"XOpenDisplay")?,
                close_display: load_sym(handle, c"XCloseDisplay")?,
                connection_number: load_sym(handle, c"XConnectionNumber")?,
                default_screen: load_sym(handle, c"XDefaultScreen")?,
                root_window: load_sym(handle, c"XRootWindow")?,
                default_visual: load_sym(handle, c"XDefaultVisual")?,
                default_depth: load_sym(handle, c"XDefaultDepth")?,
                default_gc: load_sym(handle, c"XDefaultGC")?,
                create_simple_window: load_sym(handle, c"XCreateSimpleWindow")?,
                destroy_window: load_sym(handle, c"XDestroyWindow")?,
                map_window: load_sym(handle, c"XMapWindow")?,
                unmap_window: load_sym(handle, c"XUnmapWindow")?,
                raise_window: load_sym(handle, c"XRaiseWindow")?,
                iconify_window: load_sym(handle, c"XIconifyWindow")?,
                store_name: load_sym(handle, c"XStoreName")?,
                alloc_class_hint: load_sym(handle, c"XAllocClassHint")?,
                set_class_hint: load_sym(handle, c"XSetClassHint")?,
                free: load_sym(handle, c"XFree")?,
                intern_atom: load_sym(handle, c"XInternAtom")?,
                set_wm_protocols: load_sym(handle, c"XSetWMProtocols")?,
                select_input: load_sym(handle, c"XSelectInput")?,
                flush: load_sym(handle, c"XFlush")?,
                pending: load_sym(handle, c"XPending")?,
                next_event: load_sym(handle, c"XNextEvent")?,
                ungrab_pointer: load_sym(handle, c"XUngrabPointer")?,
                create_font_cursor: load_sym(handle, c"XCreateFontCursor")?,
                define_cursor: load_sym(handle, c"XDefineCursor")?,
                free_cursor: load_sym(handle, c"XFreeCursor")?,
                send_event: load_sym(handle, c"XSendEvent")?,
                lookup_keysym: load_sym(handle, c"XLookupKeysym")?,
                create_image: load_sym(handle, c"XCreateImage")?,
                put_image: load_sym(handle, c"XPutImage")?,
                destroy_image: load_sym(handle, c"XDestroyImage")?,
                set_selection_owner: load_sym(handle, c"XSetSelectionOwner")?,
                get_selection_owner: load_sym(handle, c"XGetSelectionOwner")?,
                convert_selection: load_sym(handle, c"XConvertSelection")?,
                change_property: load_sym(handle, c"XChangeProperty")?,
                get_window_property: load_sym(handle, c"XGetWindowProperty")?,
                delete_property: load_sym(handle, c"XDeleteProperty")?,
            })
        })();
        if loaded.is_err() {
            unsafe {
                dlclose(handle);
            }
        }
        loaded
    }
}

impl Drop for X11Lib {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe {
                dlclose(self.handle);
            }
        }
    }
}

struct X11Window {
    lib: X11Lib,
    prev_error_handler: XErrorHandler,
    display: *mut Display,
    conn_fd: c_int,
    screen: c_int,
    root: Window,
    window: Window,
    connection_lost: bool,
    wm_protocols: Atom,
    wm_delete_window: Atom,
    net_wm_state: Atom,
    net_wm_actions: FrameActions,
    net_supported: Atom,
    net_frame_extents: Atom,
    net_wm_moveresize: Atom,
    clipboard: Atom,
    targets: Atom,
    utf8_string: Atom,
    kde_password_hint: Atom,
    paste_prop: Atom,
}

impl X11Window {
    fn open(options: &WindowOptions) -> Result<(Self, u32, u32), PlatformError> {
        let lib = X11Lib::load()?;
        if let Some(init_threads) = lib.init_threads {
            unsafe {
                init_threads();
            }
        }
        let prev_error_handler = unsafe { (lib.set_error_handler)(Some(ignore_x11_error)) };
        let display = unsafe { (lib.open_display)(null()) };
        if display.is_null() {
            unsafe {
                (lib.set_error_handler)(prev_error_handler);
            }
            return Err(PlatformError("X11: XOpenDisplay failed".into()));
        }
        let conn_fd = unsafe { (lib.connection_number)(display) };
        if conn_fd < 0 {
            unsafe {
                (lib.close_display)(display);
                (lib.set_error_handler)(prev_error_handler);
            }
            return Err(PlatformError("X11: invalid display file descriptor".into()));
        }
        let screen = unsafe { (lib.default_screen)(display) };
        let root = unsafe { (lib.root_window)(display, screen) };
        let (width, height) = clamp_x11_size(options.width, options.height);
        let window =
            unsafe { (lib.create_simple_window)(display, root, 0, 0, width, height, 0, 0, 0) };
        if window == 0 {
            unsafe {
                (lib.close_display)(display);
                (lib.set_error_handler)(prev_error_handler);
            }
            return Err(PlatformError("X11: XCreateSimpleWindow failed".into()));
        }

        let intern = |name: &CStr| unsafe { (lib.intern_atom)(display, name.as_ptr(), 0) };
        let wm_protocols = intern(c"WM_PROTOCOLS");
        let wm_delete_window = intern(c"WM_DELETE_WINDOW");
        let net_wm_state = intern(c"_NET_WM_STATE");
        let net_wm_actions = FrameActions {
            allowed: intern(c"_NET_WM_ALLOWED_ACTIONS"),
            minimize: intern(c"_NET_WM_ACTION_MINIMIZE"),
            maximize: [
                intern(c"_NET_WM_ACTION_MAXIMIZE_HORZ"),
                intern(c"_NET_WM_ACTION_MAXIMIZE_VERT"),
            ],
            maximized: [
                intern(c"_NET_WM_STATE_MAXIMIZED_HORZ"),
                intern(c"_NET_WM_STATE_MAXIMIZED_VERT"),
            ],
        };
        let net_supported = intern(c"_NET_SUPPORTED");
        let net_frame_extents = intern(c"_NET_FRAME_EXTENTS");
        let net_wm_moveresize = intern(c"_NET_WM_MOVERESIZE");
        let clipboard = intern(c"CLIPBOARD");
        let targets = intern(c"TARGETS");
        let utf8_string = intern(c"UTF8_STRING");
        let kde_password_hint = intern(c"x-kde-passwordManagerHint");
        let paste_prop = intern(c"LATTICE_PASTE");

        let mut delete_atom = wm_delete_window;
        unsafe {
            (lib.set_wm_protocols)(display, window, &mut delete_atom, 1);
            if let Ok(title) = CString::new(options.title.as_str()) {
                (lib.store_name)(display, window, title.as_ptr());
            }
            if let Ok(class) = CString::new(options.app_id.as_str()) {
                let hint = (lib.alloc_class_hint)();
                if !hint.is_null() {
                    (*hint).res_name = class.as_ptr().cast_mut();
                    (*hint).res_class = class.as_ptr().cast_mut();
                    (lib.set_class_hint)(display, window, hint);
                    (lib.free)(hint.cast());
                }
            }
            (lib.select_input)(
                display,
                window,
                KEY_PRESS_MASK
                    | KEY_RELEASE_MASK
                    | BUTTON_PRESS_MASK
                    | BUTTON_RELEASE_MASK
                    | POINTER_MOTION_MASK
                    | LEAVE_WINDOW_MASK
                    | FOCUS_CHANGE_MASK
                    | EXPOSURE_MASK
                    | STRUCTURE_NOTIFY_MASK
                    | PROPERTY_CHANGE_MASK,
            );
            (lib.select_input)(display, root, PROPERTY_CHANGE_MASK);
            if options.panel {
                for property in panel_properties(width, height, &intern) {
                    (lib.change_property)(
                        display,
                        window,
                        property.name,
                        property.kind,
                        32,
                        PROP_MODE_REPLACE,
                        property.values.as_ptr().cast(),
                        property.values.len() as c_int,
                    );
                }
            }
            (lib.map_window)(display, window);
            if options.start_minimized {
                (lib.iconify_window)(display, window, screen);
            }
            (lib.flush)(display);
        }

        Ok((
            Self {
                lib,
                prev_error_handler,
                display,
                conn_fd,
                screen,
                root,
                window,
                connection_lost: false,
                wm_protocols,
                wm_delete_window,
                net_wm_state,
                net_wm_actions,
                net_supported,
                net_frame_extents,
                net_wm_moveresize,
                clipboard,
                targets,
                utf8_string,
                kde_password_hint,
                paste_prop,
            },
            width,
            height,
        ))
    }

    fn connection_fd(&self) -> BorrowedFd<'_> {
        unsafe { BorrowedFd::borrow_raw(self.conn_fd) }
    }

    fn present_cpu(
        &self,
        canvas: &Canvas,
        upload: Upload<'_>,
        scratch: &mut Vec<u8>,
    ) -> Result<(), PlatformError> {
        let full = [canvas.full()];
        let areas = match upload {
            Upload::Nothing => return Ok(()),
            Upload::Areas(areas) => areas,
            Upload::Everything => &full,
        };
        let depth = unsafe { (self.lib.default_depth)(self.display, self.screen) };
        if depth != 24 && depth != 32 {
            return Err(PlatformError(format!(
                "X11: unsupported visual depth {depth}"
            )));
        }
        for area in areas {
            self.put_area(canvas, *area, depth as c_uint, scratch)?;
        }
        unsafe {
            (self.lib.flush)(self.display);
        }
        Ok(())
    }

    fn put_area(
        &self,
        canvas: &Canvas,
        area: PixelRect,
        depth: c_uint,
        scratch: &mut Vec<u8>,
    ) -> Result<(), PlatformError> {
        let columns = area.width.min(canvas.width.saturating_sub(area.x));
        let rows = area.height.min(canvas.height.saturating_sub(area.y));
        if columns == 0 || rows == 0 {
            return Ok(());
        }
        let overflow = |_| PlatformError("X11: image size overflow".into());
        let (x, y) = (
            c_int::try_from(area.x).map_err(overflow)?,
            c_int::try_from(area.y).map_err(overflow)?,
        );
        let (width, height) = (
            c_uint::try_from(columns).map_err(overflow)?,
            c_uint::try_from(rows).map_err(overflow)?,
        );
        if area == canvas.full() {
            canvas.write_argb8888(scratch);
        } else {
            canvas.write_area_argb8888(area, scratch);
        }
        let expected_stride = columns
            .checked_mul(4)
            .ok_or_else(|| PlatformError("X11: stride overflow".into()))?;
        if expected_stride.checked_mul(rows) != Some(scratch.len()) {
            return Err(PlatformError("X11: canvas byte length mismatch".into()));
        }
        let visual = unsafe { (self.lib.default_visual)(self.display, self.screen) };
        let gc = unsafe { (self.lib.default_gc)(self.display, self.screen) };
        let img = unsafe {
            (self.lib.create_image)(
                self.display,
                visual,
                depth,
                Z_PIXMAP,
                0,
                scratch.as_mut_ptr().cast(),
                width,
                height,
                32,
                0,
            )
        };
        if img.is_null() {
            return Err(PlatformError("X11: XCreateImage failed".into()));
        }
        let layout_ok = unsafe {
            (*img).bits_per_pixel == 32
                && usize::try_from((*img).bytes_per_line) == Ok(expected_stride)
        };
        if layout_ok {
            unsafe {
                (self.lib.put_image)(
                    self.display,
                    self.window,
                    gc,
                    img,
                    0,
                    0,
                    x,
                    y,
                    width,
                    height,
                );
            }
        }
        unsafe {
            (*img).data = null_mut();
            (self.lib.destroy_image)(img);
        }
        if layout_ok {
            Ok(())
        } else {
            Err(PlatformError("X11: unsupported XImage pixel layout".into()))
        }
    }

    fn property(&self, window: Window, property: Atom, kind: Atom) -> Option<Vec<c_ulong>> {
        if self.connection_lost {
            return None;
        }
        let mut actual_type: Atom = 0;
        let mut actual_format: c_int = 0;
        let mut nitems: c_ulong = 0;
        let mut bytes_after: c_ulong = 0;
        let mut data: *mut u8 = null_mut();
        let status = unsafe {
            (self.lib.get_window_property)(
                self.display,
                window,
                property,
                0,
                MAX_PROPERTY_VALUES,
                0,
                kind,
                &mut actual_type,
                &mut actual_format,
                &mut nitems,
                &mut bytes_after,
                &mut data,
            )
        };
        if status != 0 || data.is_null() {
            return None;
        }
        let values = (actual_type == kind && actual_format == 32).then(|| {
            unsafe { std::slice::from_raw_parts(data.cast::<c_ulong>(), nitems as usize) }.to_vec()
        });
        unsafe {
            (self.lib.free)(data.cast());
        }
        values
    }

    fn describes_frame(&self, change: XPropertyEvent) -> bool {
        FrameHints {
            root: self.root,
            window: self.window,
            supported: self.net_supported,
            state: self.net_wm_state,
            allowed: self.net_wm_actions.allowed,
            extents: self.net_frame_extents,
        }
        .changed(change.window, change.atom)
    }

    fn frame(&self) -> Frame {
        let own = |property, kind| self.property(self.window, property, kind);
        let actions = &self.net_wm_actions;
        Frame {
            maximized: has_all(
                &own(self.net_wm_state, XA_ATOM).unwrap_or_default(),
                &actions.maximized,
            ),
            support: frame_support(
                actions,
                &self
                    .property(self.root, self.net_supported, XA_ATOM)
                    .unwrap_or_default(),
                own(actions.allowed, XA_ATOM).as_deref(),
                &own(self.net_frame_extents, XA_CARDINAL).unwrap_or_default(),
            ),
        }
    }

    fn ask_window_manager(&self, message: Atom, data: [c_long; 5]) {
        if self.connection_lost {
            return;
        }
        let mut ev = XEvent {
            client: XClientMessageEvent {
                type_: CLIENT_MESSAGE,
                serial: 0,
                send_event: 1,
                display: self.display,
                window: self.window,
                message_type: message,
                format: 32,
                data,
            },
        };
        unsafe {
            (self.lib.send_event)(
                self.display,
                self.root,
                0,
                SUBSTRUCTURE_REDIRECT_MASK | SUBSTRUCTURE_NOTIFY_MASK,
                &mut ev,
            );
            (self.lib.flush)(self.display);
        }
    }

    fn toggle_maximize(&self) {
        let [horizontal, vertical] = self.net_wm_actions.maximized;
        self.ask_window_manager(
            self.net_wm_state,
            [
                NET_WM_STATE_TOGGLE,
                horizontal as c_long,
                vertical as c_long,
                FROM_APPLICATION,
                0,
            ],
        );
    }

    fn start_move(&self, press: XButtonEvent) {
        if self.connection_lost {
            return;
        }
        unsafe {
            (self.lib.ungrab_pointer)(self.display, press.time);
        }
        self.ask_window_manager(self.net_wm_moveresize, move_request(press));
    }

    fn cancel_move(&self) {
        self.ask_window_manager(self.net_wm_moveresize, CANCEL_MOVE);
    }

    fn clear_clipboard_ownership(&self) {
        if self.connection_lost {
            return;
        }
        unsafe {
            if (self.lib.get_selection_owner)(self.display, self.clipboard) == self.window {
                (self.lib.set_selection_owner)(self.display, self.clipboard, 0, CURRENT_TIME);
                (self.lib.flush)(self.display);
            }
        }
    }

    fn delete_paste_property(&self) {
        if self.connection_lost {
            return;
        }
        unsafe {
            (self.lib.delete_property)(self.display, self.window, self.paste_prop);
            (self.lib.flush)(self.display);
        }
    }
}

impl X11Window {
    fn set_cursor(&self, cursor: Cursor) {
        unsafe {
            let shape = (self.lib.create_font_cursor)(self.display, font_cursor(cursor));
            if shape != 0 {
                (self.lib.define_cursor)(self.display, self.window, shape);
                (self.lib.free_cursor)(self.display, shape);
                (self.lib.flush)(self.display);
            }
        }
    }
}

impl Drop for X11Window {
    fn drop(&mut self) {
        if !self.connection_lost {
            self.delete_paste_property();
            unsafe {
                (self.lib.destroy_window)(self.display, self.window);
                (self.lib.close_display)(self.display);
            }
        }
        unsafe {
            (self.lib.set_error_handler)(self.prev_error_handler);
        }
    }
}

struct X11Clipboard {
    owned: Option<Secret>,
    sensitive: bool,
    expires_at: Option<Instant>,
    paste_deadline: Option<Instant>,
}

impl X11Clipboard {
    fn new() -> Self {
        Self {
            owned: None,
            sensitive: false,
            expires_at: None,
            paste_deadline: None,
        }
    }

    fn clear(&mut self, win: &X11Window) {
        let had_owned = self.owned.take().is_some();
        self.sensitive = false;
        self.expires_at = None;
        self.paste_deadline = None;
        if had_owned {
            win.clear_clipboard_ownership();
        }
        win.delete_paste_property();
    }

    fn cancel_paste(&mut self, win: &X11Window) {
        if self.paste_deadline.take().is_some() {
            win.delete_paste_property();
        }
    }

    fn expire(&mut self, now: Instant, win: &X11Window) {
        if self.expires_at.is_some_and(|deadline| now >= deadline) {
            let had_owned = self.owned.take().is_some();
            self.sensitive = false;
            self.expires_at = None;
            if had_owned {
                win.clear_clipboard_ownership();
            }
        }
        if self.paste_deadline.is_some_and(|deadline| now >= deadline) {
            self.paste_deadline = None;
            win.delete_paste_property();
        }
    }

    fn set(
        &mut self,
        win: &X11Window,
        text: Secret,
        sensitive: bool,
        clear_after: Option<Duration>,
    ) -> bool {
        if win.connection_lost
            || text.expose().len() > MAX_CLIPBOARD_BYTES
            || text.expose().contains('\0')
        {
            return false;
        }
        unsafe {
            (win.lib.set_selection_owner)(win.display, win.clipboard, win.window, CURRENT_TIME);
            (win.lib.flush)(win.display);
        }
        let owned =
            unsafe { (win.lib.get_selection_owner)(win.display, win.clipboard) == win.window };
        if !owned {
            return false;
        }
        self.owned = Some(text);
        self.sensitive = sensitive;
        self.expires_at = clear_after.and_then(|d| Instant::now().checked_add(d));
        true
    }

    fn request_paste(&mut self, win: &X11Window) -> Option<Secret> {
        if let Some(owned) = &self.owned {
            return Some(owned.clone());
        }
        if win.connection_lost {
            return None;
        }
        self.paste_deadline = Instant::now().checked_add(PASTE_TIMEOUT);
        unsafe {
            (win.lib.delete_property)(win.display, win.window, win.paste_prop);
            (win.lib.convert_selection)(
                win.display,
                win.clipboard,
                win.utf8_string,
                win.paste_prop,
                win.window,
                CURRENT_TIME,
            );
            (win.lib.flush)(win.display);
        }
        None
    }

    fn handle_selection_request(&self, win: &X11Window, req: XSelectionRequestEvent) {
        if win.connection_lost || req.requestor == 0 {
            return;
        }
        let property = if req.property != 0 {
            req.property
        } else {
            req.target
        };
        if property == 0 {
            return;
        }
        let mut reply_prop = 0;
        if req.selection == win.clipboard
            && let Some(secret) = &self.owned
        {
            if req.target == win.targets {
                let mut supported = vec![win.targets, win.utf8_string, XA_STRING];
                if self.sensitive && win.kde_password_hint != 0 {
                    supported.push(win.kde_password_hint);
                }
                unsafe {
                    (win.lib.change_property)(
                        win.display,
                        req.requestor,
                        property,
                        XA_ATOM,
                        32,
                        PROP_MODE_REPLACE,
                        supported.as_ptr().cast(),
                        supported.len() as c_int,
                    );
                }
                reply_prop = property;
            } else if self.sensitive
                && win.kde_password_hint != 0
                && req.target == win.kde_password_hint
            {
                let hint = b"secret";
                unsafe {
                    (win.lib.change_property)(
                        win.display,
                        req.requestor,
                        property,
                        win.utf8_string,
                        8,
                        PROP_MODE_REPLACE,
                        hint.as_ptr(),
                        hint.len() as c_int,
                    );
                }
                reply_prop = property;
            } else if req.target == win.utf8_string || req.target == XA_STRING {
                let bytes = secret.expose().as_bytes();
                if let Ok(len) = c_int::try_from(bytes.len()) {
                    unsafe {
                        (win.lib.change_property)(
                            win.display,
                            req.requestor,
                            property,
                            req.target,
                            8,
                            PROP_MODE_REPLACE,
                            bytes.as_ptr(),
                            len,
                        );
                    }
                    reply_prop = property;
                }
            }
        }
        let mut response = XEvent {
            selection: XSelectionEvent {
                type_: SELECTION_NOTIFY,
                serial: 0,
                send_event: 1,
                display: win.display,
                requestor: req.requestor,
                selection: req.selection,
                target: req.target,
                property: reply_prop,
                time: req.time,
            },
        };
        unsafe {
            (win.lib.send_event)(win.display, req.requestor, 0, 0, &mut response);
            (win.lib.flush)(win.display);
        }
    }

    fn handle_selection_notify(
        &mut self,
        win: &X11Window,
        notify: XSelectionEvent,
        focused: bool,
    ) -> Option<Secret> {
        if notify.requestor != win.window || notify.selection != win.clipboard {
            return None;
        }
        let pending = self.paste_deadline.take().is_some();
        if notify.property != win.paste_prop {
            return None;
        }
        if !pending || !focused || win.connection_lost {
            win.delete_paste_property();
            return None;
        }
        let mut actual_type: Atom = 0;
        let mut actual_format: c_int = 0;
        let mut nitems: c_ulong = 0;
        let mut bytes_after: c_ulong = 0;
        let mut data: *mut u8 = null_mut();
        let max_words = (MAX_CLIPBOARD_BYTES / 4) as c_long;
        let status = unsafe {
            (win.lib.get_window_property)(
                win.display,
                win.window,
                win.paste_prop,
                0,
                max_words,
                1,
                ANY_PROPERTY_TYPE,
                &mut actual_type,
                &mut actual_format,
                &mut nitems,
                &mut bytes_after,
                &mut data,
            )
        };
        if status != 0 || data.is_null() {
            return None;
        }
        let byte_len = if actual_format == 8 {
            (nitems as usize).min(MAX_CLIPBOARD_BYTES)
        } else {
            0
        };
        let result = if actual_format == 8
            && bytes_after == 0
            && (nitems as usize) <= MAX_CLIPBOARD_BYTES
            && (actual_type == win.utf8_string || actual_type == XA_STRING)
        {
            let slice = unsafe { std::slice::from_raw_parts(data, byte_len) };
            std::str::from_utf8(slice)
                .ok()
                .filter(|s| !s.is_empty() && !s.contains('\0'))
                .map(Secret::from)
        } else {
            None
        };
        if byte_len > 0 {
            let wipe_slice = unsafe { std::slice::from_raw_parts_mut(data, byte_len) };
            wipe_slice.zeroize();
        }
        unsafe {
            (win.lib.free)(data.cast());
        }
        result
    }
}

struct FrameHints {
    root: Window,
    window: Window,
    supported: Atom,
    state: Atom,
    allowed: Atom,
    extents: Atom,
}

impl FrameHints {
    fn changed(&self, window: Window, atom: Atom) -> bool {
        (window == self.root && atom == self.supported)
            || (window == self.window && [self.state, self.allowed, self.extents].contains(&atom))
    }
}

struct FrameActions {
    allowed: Atom,
    minimize: Atom,
    maximize: [Atom; 2],
    maximized: [Atom; 2],
}

#[derive(Clone, Copy, Debug)]
struct Frame {
    maximized: bool,
    support: Support,
}

impl Frame {
    fn title_bar(self, layout: Option<WindowButtons>) -> TitleBarState {
        TitleBarState {
            maximized: self.maximized,
            buttons: window_buttons(layout, self.support),
            ..TitleBarState::default()
        }
    }

    fn follow(&mut self, changed: bool, read: impl FnOnce() -> Frame) {
        if changed {
            *self = read();
        }
    }
}

fn push_button(events: &mut Vec<Event>, press: XButtonEvent, pressed: bool) {
    let button = match press.button {
        1 => Button::Left,
        2 => Button::Middle,
        3 => Button::Right,
        wheel @ 4..=7 => {
            let (dx, dy) = match wheel {
                4 => (0.0, -SCROLL_STEP),
                5 => (0.0, SCROLL_STEP),
                6 => (-SCROLL_STEP, 0.0),
                _ => (SCROLL_STEP, 0.0),
            };
            events.extend(pressed.then_some(Event::Wheel { dx, dy }));
            return;
        }
        other => Button::Other(other),
    };
    if pressed {
        events.push(Event::PointerMoved {
            x: press.x as f32,
            y: press.y as f32,
        });
    }
    events.push(Event::PointerButton { button, pressed });
}

fn move_request(press: XButtonEvent) -> [c_long; 5] {
    [
        c_long::from(press.x_root),
        c_long::from(press.y_root),
        NET_WM_MOVERESIZE_MOVE,
        c_long::from(press.button),
        FROM_APPLICATION,
    ]
}

fn has_all(values: &[Atom], wanted: &[Atom]) -> bool {
    wanted.iter().all(|atom| values.contains(atom))
}

fn frame_support(
    actions: &FrameActions,
    supported: &[Atom],
    allowed: Option<&[Atom]>,
    extents: &[c_ulong],
) -> Support {
    let allowed = allowed.filter(|_| supported.contains(&actions.allowed));
    let allows = |wanted: &[Atom]| allowed.is_none_or(|allowed| has_all(allowed, wanted));
    Support {
        minimize: supported.contains(&actions.minimize) && allows(&[actions.minimize]),
        maximize: has_all(supported, &actions.maximized) && allows(&actions.maximize),
        title_bar: matches!(extents, [_, _, top, bottom] if top > bottom),
    }
}

struct PanelProperty {
    name: Atom,
    kind: Atom,
    values: Vec<c_ulong>,
}

fn panel_properties(width: u32, height: u32, intern: &dyn Fn(&CStr) -> Atom) -> [PanelProperty; 4] {
    const DECORATIONS: c_ulong = 2;
    const FIXED_SIZE: c_ulong = 16 | 32;
    let (width, height) = (c_ulong::from(width), c_ulong::from(height));
    let mut size = vec![0; 18];
    size[0] = FIXED_SIZE;
    size[5..9].copy_from_slice(&[width, height, width, height]);
    let motif = intern(c"_MOTIF_WM_HINTS");
    [
        PanelProperty {
            name: motif,
            kind: motif,
            values: vec![DECORATIONS, 0, 0, 0, 0],
        },
        PanelProperty {
            name: intern(c"_NET_WM_WINDOW_TYPE"),
            kind: XA_ATOM,
            values: vec![intern(c"_NET_WM_WINDOW_TYPE_DIALOG")],
        },
        PanelProperty {
            name: intern(c"_NET_WM_STATE"),
            kind: XA_ATOM,
            values: vec![
                intern(c"_NET_WM_STATE_ABOVE"),
                intern(c"_NET_WM_STATE_SKIP_TASKBAR"),
                intern(c"_NET_WM_STATE_SKIP_PAGER"),
            ],
        },
        PanelProperty {
            name: intern(c"WM_NORMAL_HINTS"),
            kind: intern(c"WM_SIZE_HINTS"),
            values: size,
        },
    ]
}

pub(crate) fn clamp_x11_size(width: u32, height: u32) -> (u32, u32) {
    let mut w = u64::from(width.clamp(1, MAX_DIM));
    let mut h = u64::from(height.clamp(1, MAX_DIM));
    let pixels = w.saturating_mul(h);
    if pixels > MAX_PIXELS {
        let ratio = (MAX_PIXELS as f64 / pixels as f64).sqrt();
        w = ((w as f64 * ratio).floor() as u64).clamp(1, u64::from(MAX_DIM));
        h = ((h as f64 * ratio).floor() as u64).clamp(1, MAX_PIXELS / w);
    }
    (w as u32, h as u32)
}

pub(crate) fn decode_x11_modifiers(state: c_uint) -> Modifiers {
    Modifiers {
        shift: state & SHIFT_MASK != 0,
        ctrl: state & CONTROL_MASK != 0,
        alt: state & MOD1_MASK != 0,
        logo: state & MOD4_MASK != 0,
    }
}

pub(crate) fn keysym_to_utf32(sym: u32) -> u32 {
    if let Some(lib) = xkbcommon_dl::xkbcommon_option() {
        let u = unsafe { (lib.xkb_keysym_to_utf32)(sym) };
        if u != 0 {
            return u;
        }
    }
    if (0x0020..=0x007E).contains(&sym) || (0x00A0..=0x00FF).contains(&sym) {
        return sym;
    }
    if (0x0100_0100..=0x0110_FFFF).contains(&sym) {
        return sym - 0x0100_0000;
    }
    0
}

fn font_cursor(cursor: Cursor) -> c_uint {
    match cursor {
        Cursor::Default => XC_LEFT_PTR,
        Cursor::Pointer => XC_HAND2,
        Cursor::Text => XC_XTERM,
        Cursor::NotAllowed => XC_X_CURSOR,
        Cursor::Grab | Cursor::Move => XC_FLEUR,
        Cursor::ColResize => XC_SB_H_DOUBLE_ARROW,
        Cursor::RowResize => XC_SB_V_DOUBLE_ARROW,
        Cursor::NwseResize => XC_BOTTOM_RIGHT_CORNER,
        Cursor::NeswResize => XC_BOTTOM_LEFT_CORNER,
    }
}

pub(crate) fn decode_x11_key(sym: u32, modifiers: Modifiers, pressed: bool) -> KeyEvent {
    let utf32 = keysym_to_utf32(sym);
    let key = xkb::key_of(sym, utf32);
    let text = if pressed && !modifiers.ctrl && !modifiers.alt && !modifiers.logo {
        char::from_u32(utf32).filter(|c| !c.is_control()).map(|c| {
            let mut buf = [0u8; 4];
            let s: &str = c.encode_utf8(&mut buf);
            let secret = Secret::from(s);
            buf.zeroize();
            secret
        })
    } else {
        None
    };
    KeyEvent {
        key,
        pressed,
        repeat: false,
        text,
        modifiers,
    }
}

fn wake_pipe() -> Result<(OwnedFd, OwnedFd), PlatformError> {
    pipe_with(PipeFlags::CLOEXEC | PipeFlags::NONBLOCK)
        .map_err(|e| PlatformError(format!("X11: could not create wake pipe: {e}")))
}

fn drain_fd(fd: BorrowedFd<'_>) {
    let mut buf = [0u8; 64];
    while matches!(rustix::io::read(fd, &mut buf), Ok(n) if n > 0) {}
}

#[derive(Debug, PartialEq)]
enum Upload<'a> {
    Nothing,
    Areas(&'a [PixelRect]),
    Everything,
}

fn choose_upload(shown: Option<u64>, drawn_over: u64, areas: &[PixelRect]) -> Upload<'_> {
    if shown != Some(drawn_over) {
        Upload::Everything
    } else if areas.is_empty() {
        Upload::Nothing
    } else {
        Upload::Areas(areas)
    }
}

#[derive(Default)]
struct SessionState {
    shown: Option<u64>,
    bar: Bar,
    modifiers: Modifiers,
    presented_once: bool,
    awaiting_session: bool,
    needs_redraw: bool,
    redraw_retry: Option<Instant>,
    last_frame_start: Option<Instant>,
}

impl SessionState {
    fn expose(&mut self) {
        self.shown = None;
        self.needs_redraw = true;
    }

    fn reset(&mut self) {
        self.shown = None;
        self.bar.reset();
        self.modifiers = Modifiers::default();
        self.presented_once = false;
        self.awaiting_session = true;
        self.needs_redraw = true;
        self.redraw_retry = None;
        self.last_frame_start = None;
    }
}

fn reset_session_host(
    win: &X11Window,
    clipboard: &mut X11Clipboard,
    canvas: &mut Canvas,
    cpu_scratch: &mut Vec<u8>,
    #[cfg(feature = "gpu")] gpu_surface: &mut Option<crate::gpu::surface::GpuSurface>,
    state: &mut SessionState,
) {
    clipboard.clear(win);
    cpu_scratch.zeroize();
    cpu_scratch.clear();
    canvas.reset(1, 1, 1.0, crate::style::value::Rgba::WHITE);
    canvas.glyphs.clear();
    #[cfg(feature = "gpu")]
    if let Some(gpu) = gpu_surface.as_mut() {
        gpu.scrub_session();
    }
    state.reset();
}

pub(crate) fn run(options: WindowOptions, app: &mut dyn App) -> Result<(), PlatformError> {
    let (mut win, mut width, mut height) = X11Window::open(&options)?;
    let (wake_read, wake_write) = wake_pipe()?;
    let wake_write = Arc::new(wake_write);
    let waker = Waker(Arc::new(move || {
        let _ = rustix::io::write(&*wake_write, &[1]);
    }));

    app.connect(waker.clone());
    app.copies_in_background(true);
    if let Some(monitor) = app.session_monitor() {
        monitor.attach(waker);
    }

    let mut access = access::Access::new(&options.title);
    let mut desktop_settings = settings::Watcher::start();
    let mut clipboard = X11Clipboard::new();
    let mut canvas = Canvas::new(
        width as usize,
        height as usize,
        1.0,
        crate::style::value::Rgba::WHITE,
    );
    let mut cpu_scratch: Vec<u8> = Vec::new();

    #[cfg(feature = "gpu")]
    let mut gpu_surface = match RendererChoice::from_env() {
        RendererChoice::Cpu => None,
        RendererChoice::Auto | RendererChoice::Gpu => unsafe {
            crate::gpu::surface::GpuSurface::xlib(
                win.display,
                win.screen,
                win.window,
                width,
                height,
            )
            .ok()
        },
    };
    #[cfg(not(feature = "gpu"))]
    let _ = RendererChoice::from_env();

    let mut state = SessionState {
        needs_redraw: true,
        ..SessionState::default()
    };
    let mut frame = win.frame();
    let mut focused = false;
    let mut running = true;
    let mut pending_events = Vec::new();
    let mut cursor = Cursor::Default;
    win.set_cursor(cursor);

    let resize_reply = app.event(&Event::Resized {
        width: width as f32,
        height: height as f32,
        scale: 1.0,
    });
    if resize_reply.session_reset {
        reset_session_host(
            &win,
            &mut clipboard,
            &mut canvas,
            &mut cpu_scratch,
            #[cfg(feature = "gpu")]
            &mut gpu_surface,
            &mut state,
        );
    }
    if resize_reply.close {
        running = false;
    }

    while running {
        let now = Instant::now();
        clipboard.expire(now, &win);
        if state.redraw_retry.is_some_and(|deadline| now >= deadline) {
            state.redraw_retry = None;
            state.needs_redraw = true;
        }

        if app.session_monitor().is_some_and(|m| m.pending()) {
            let reply = app.tick(now);
            state.needs_redraw |= reply.redraw;
            if reply.session_reset {
                reset_session_host(
                    &win,
                    &mut clipboard,
                    &mut canvas,
                    &mut cpu_scratch,
                    #[cfg(feature = "gpu")]
                    &mut gpu_surface,
                    &mut state,
                );
            }
            if reply.close {
                break;
            }
        }

        if let Some(watcher) = desktop_settings.as_mut() {
            let mut reply = super::Reply::default();
            watcher.dispatch(app, &mut reply);
            state.needs_redraw |= reply.redraw;
            if reply.session_reset {
                reset_session_host(
                    &win,
                    &mut clipboard,
                    &mut canvas,
                    &mut cpu_scratch,
                    #[cfg(feature = "gpu")]
                    &mut gpu_surface,
                    &mut state,
                );
            }
            if reply.close {
                break;
            }
        }

        if let Some(acc) = access.as_mut() {
            acc.drain(&mut pending_events);
        }

        let mut frame_changed = false;
        let mut presses = Vec::new();
        while unsafe { (win.lib.pending)(win.display) } > 0 {
            let mut raw = XEvent { pad: [0; 24] };
            unsafe {
                (win.lib.next_event)(win.display, &mut raw);
            }
            let ev_type = unsafe { raw.type_ };
            match ev_type {
                CLIENT_MESSAGE => {
                    let cm = unsafe { raw.client };
                    if cm.format == 32
                        && cm.message_type == win.wm_protocols
                        && cm.data[0] as Atom == win.wm_delete_window
                    {
                        pending_events.push(Event::CloseRequested);
                    }
                }
                EXPOSE => state.expose(),
                PROPERTY_NOTIFY => {
                    frame_changed |= win.describes_frame(unsafe { raw.property });
                }
                CONFIGURE_NOTIFY => {
                    let cfg = unsafe { raw.configure };
                    let (nw, nh) =
                        clamp_x11_size(cfg.width.max(1) as u32, cfg.height.max(1) as u32);
                    if nw != width || nh != height {
                        width = nw;
                        height = nh;
                        canvas.ensure(
                            width as usize,
                            height as usize,
                            1.0,
                            crate::style::value::Rgba::WHITE,
                        );
                        pending_events.push(Event::Resized {
                            width: width as f32,
                            height: height as f32,
                            scale: 1.0,
                        });
                        state.needs_redraw = true;
                    }
                }
                FOCUS_IN => {
                    focused = true;
                    if let Some(acc) = access.as_mut() {
                        acc.window_focus(true);
                    }
                    pending_events.push(Event::Focus(true));
                }
                FOCUS_OUT => {
                    focused = false;
                    clipboard.cancel_paste(&win);
                    state.modifiers = Modifiers::default();
                    if let Some(acc) = access.as_mut() {
                        acc.window_focus(false);
                    }
                    pending_events.push(Event::Focus(false));
                }
                LEAVE_NOTIFY => {
                    pending_events.push(Event::PointerLeft);
                }
                MOTION_NOTIFY => {
                    let m = unsafe { raw.motion };
                    let next_mods = decode_x11_modifiers(m.state);
                    if next_mods != state.modifiers {
                        state.modifiers = next_mods;
                        pending_events.push(Event::Modifiers(state.modifiers));
                    }
                    pending_events.push(Event::PointerMoved {
                        x: m.x as f32,
                        y: m.y as f32,
                    });
                }
                BUTTON_PRESS | BUTTON_RELEASE => {
                    let b = unsafe { raw.button };
                    let pressed = ev_type == BUTTON_PRESS;
                    let next_mods = decode_x11_modifiers(b.state);
                    if next_mods != state.modifiers {
                        state.modifiers = next_mods;
                        pending_events.push(Event::Modifiers(state.modifiers));
                    }
                    presses.extend((pressed && b.button == 1).then_some(b));
                    push_button(&mut pending_events, b, pressed);
                }
                KEY_PRESS | KEY_RELEASE => {
                    let mut k = unsafe { raw.key };
                    let pressed = ev_type == KEY_PRESS;
                    let next_mods = decode_x11_modifiers(k.state);
                    if next_mods != state.modifiers {
                        state.modifiers = next_mods;
                        pending_events.push(Event::Modifiers(state.modifiers));
                    }
                    let shift_index = i32::from((k.state & SHIFT_MASK) != 0);
                    let mut sym = unsafe { (win.lib.lookup_keysym)(&mut k, shift_index) } as u32;
                    if sym == 0 && shift_index != 0 {
                        sym = unsafe { (win.lib.lookup_keysym)(&mut k, 0) } as u32;
                    }
                    if (k.state & LOCK_MASK) != 0 && (0x0061..=0x007A).contains(&sym) {
                        sym -= 0x20;
                    } else if (k.state & LOCK_MASK) != 0 && (0x0041..=0x005A).contains(&sym) {
                        sym += 0x20;
                    }
                    if sym != 0 {
                        pending_events.push(Event::Key(decode_x11_key(
                            sym,
                            state.modifiers,
                            pressed,
                        )));
                    }
                }
                SELECTION_CLEAR => {
                    clipboard.owned = None;
                    clipboard.sensitive = false;
                    clipboard.expires_at = None;
                }
                SELECTION_REQUEST => {
                    let req = unsafe { raw.selection_request };
                    clipboard.handle_selection_request(&win, req);
                }
                SELECTION_NOTIFY => {
                    let notify = unsafe { raw.selection };
                    if let Some(secret) = clipboard.handle_selection_notify(&win, notify, focused) {
                        pending_events.push(Event::Pasted(secret));
                    }
                }
                _ => {}
            }
        }

        frame.follow(frame_changed, || win.frame());
        let title_bar = frame.title_bar(desktop_settings.as_ref().and_then(|s| s.buttons()));
        state.needs_redraw |= state.bar.notice.tell(app, title_bar);

        let pre_tick = app.tick(Instant::now());
        state.needs_redraw |= pre_tick.redraw;
        if pre_tick.session_reset {
            reset_session_host(
                &win,
                &mut clipboard,
                &mut canvas,
                &mut cpu_scratch,
                #[cfg(feature = "gpu")]
                &mut gpu_surface,
                &mut state,
            );
        }
        if pre_tick.close {
            break;
        }

        super::merge_moves(&mut pending_events);
        let mut presses = presses.into_iter();
        for ev in pending_events.drain(..) {
            state.bar.track(&ev);
            let press = match ev {
                Event::PointerButton {
                    button: Button::Left,
                    pressed: true,
                } => presses.next(),
                _ => None,
            };
            if ev.interrupts_paste() {
                clipboard.cancel_paste(&win);
            }
            let session_blocked = app
                .session_monitor()
                .is_some_and(|monitor| monitor.blocked());
            let withheld = (session_blocked || state.awaiting_session) && ev.is_session_input()
                || (!state.presented_once && requires_presented_target(&ev));
            let sent = state.bar.deliver(
                app,
                &ev,
                press.map(|press| press.time as u32),
                frame.support.maximize,
                withheld,
                |app, ev| {
                    let Event::Key(key_event) = ev else {
                        return app.event(ev);
                    };
                    if !key_event.pressed
                        || crate::view::clipboard_key(key_event) != Some(crate::view::Clip::Cut)
                    {
                        return app.event(ev);
                    }
                    let mut wrote = None;
                    let mut write_cb = |secret: &Secret| {
                        let ok = clipboard.set(&win, secret.clone(), false, None);
                        wrote = Some(ok);
                        ok
                    };
                    let cut_reply = app.cut_selection(key_event, &mut write_cb);
                    if let Some(ok) = wrote {
                        app.clipboard_written(ok);
                    }
                    cut_reply
                },
            );
            let reply = match sent {
                Delivery::App(reply) => reply,
                Delivery::Taken(Grab::Move) => {
                    if let Some(press) = press {
                        win.start_move(press);
                    }
                    continue;
                }
                Delivery::Released(Grab::Move) => {
                    win.cancel_move();
                    continue;
                }
                Delivery::Taken(Grab::ToggleMaximize) => {
                    win.toggle_maximize();
                    continue;
                }
                Delivery::Released(Grab::ToggleMaximize) | Delivery::Withheld => continue,
            };
            state.needs_redraw |= reply.redraw;
            if let Some(wanted) = reply.cursor.filter(|&wanted| wanted != cursor) {
                cursor = wanted;
                win.set_cursor(cursor);
            }
            if reply.session_reset {
                reset_session_host(
                    &win,
                    &mut clipboard,
                    &mut canvas,
                    &mut cpu_scratch,
                    #[cfg(feature = "gpu")]
                    &mut gpu_surface,
                    &mut state,
                );
            }
            if reply.close {
                running = false;
                break;
            }
        }
        if !running {
            break;
        }

        let tick_reply = app.tick(Instant::now());
        state.needs_redraw |= tick_reply.redraw;
        if tick_reply.session_reset {
            reset_session_host(
                &win,
                &mut clipboard,
                &mut canvas,
                &mut cpu_scratch,
                #[cfg(feature = "gpu")]
                &mut gpu_surface,
                &mut state,
            );
        }
        if tick_reply.close {
            break;
        }

        while let Some(cmd) = app.take_window_command() {
            match cmd {
                WindowCommand::Minimize => unsafe {
                    (win.lib.iconify_window)(win.display, win.window, win.screen);
                    (win.lib.flush)(win.display);
                },
                WindowCommand::ToggleMaximize => win.toggle_maximize(),
                WindowCommand::Hide => unsafe {
                    (win.lib.unmap_window)(win.display, win.window);
                    (win.lib.flush)(win.display);
                },
                WindowCommand::ShowAndFocus => unsafe {
                    (win.lib.map_window)(win.display, win.window);
                    (win.lib.raise_window)(win.display, win.window);
                    (win.lib.flush)(win.display);
                },
                WindowCommand::Close => {
                    running = false;
                    break;
                }
            }
        }
        if !running {
            break;
        }

        for req in app.clipboard() {
            match req {
                ClipboardRequest::Copy {
                    text,
                    sensitive,
                    clear_after,
                } => {
                    let ok = clipboard.set(&win, text, sensitive, clear_after);
                    app.clipboard_written(ok);
                }
                ClipboardRequest::Paste => {
                    if focused
                        && !state.awaiting_session
                        && let Some(owned) = clipboard.request_paste(&win)
                    {
                        pending_events.push(Event::Pasted(owned));
                    }
                }
            }
        }

        if state.bar.notice.stale(title_bar) {
            continue;
        }

        if !state.needs_redraw
            && super::pace_animation_deadline(
                app.frame_deadline(),
                state.last_frame_start,
                FRAME_PACE_INTERVAL,
            )
            .is_some_and(|deadline| Instant::now() >= deadline)
        {
            state.needs_redraw = true;
        }

        if state.needs_redraw {
            let frame_start = Instant::now();
            state.needs_redraw = false;
            #[cfg(feature = "gpu")]
            let mut presented_gpu = false;
            #[cfg(not(feature = "gpu"))]
            let presented_gpu = false;
            #[cfg(feature = "gpu")]
            if let Some(gpu) = gpu_surface.as_mut() {
                let surface_info = crate::raster::SurfaceInfo::new(
                    width as usize,
                    height as usize,
                    1.0,
                    crate::style::value::Rgba::WHITE,
                );
                let gate = app.session_monitor().map(|m| m.gate());
                match super::prepare_for_gpu(app, surface_info, !state.presented_once) {
                    super::GpuPrepareStep::Render(list) => {
                        match gpu.render_and_present(list, surface_info, || {
                            gate.as_ref().is_none_or(|g| !g.pending())
                        }) {
                            crate::gpu::surface::SurfacePresentResult::Presented => {
                                presented_gpu = true;
                                state.presented_once = true;
                                state.redraw_retry = None;
                                state.last_frame_start = Some(frame_start);
                                if !app.session_monitor().is_some_and(|m| m.pending()) {
                                    state.awaiting_session = false;
                                }
                                app.presented(FrameBackend::Vulkan);
                            }
                            crate::gpu::surface::SurfacePresentResult::Skipped => {
                                presented_gpu = true;
                                if app.session_monitor().is_some_and(|m| m.pending()) {
                                    state.needs_redraw = true;
                                } else {
                                    state.redraw_retry =
                                        Instant::now().checked_add(Duration::from_millis(32));
                                }
                            }
                            crate::gpu::surface::SurfacePresentResult::FallbackToCpu(_) => {
                                state.redraw_retry = None;
                                gpu_surface = None;
                            }
                        }
                    }
                    super::GpuPrepareStep::Skip | super::GpuPrepareStep::Empty => {
                        state.last_frame_start = Some(frame_start);
                        presented_gpu = true;
                        state.redraw_retry = None;
                    }
                    super::GpuPrepareStep::Fallback => {
                        state.redraw_retry = None;
                        gpu_surface = None;
                    }
                }
            }
            if !presented_gpu {
                canvas.ensure(
                    width as usize,
                    height as usize,
                    1.0,
                    crate::style::value::Rgba::WHITE,
                );
                let drawn_over = canvas.stamp();
                let areas = app.draw(&mut canvas);
                if app.session_monitor().is_some_and(|m| m.pending()) {
                    state.needs_redraw = true;
                } else {
                    let upload = choose_upload(state.shown, drawn_over, &areas);
                    win.present_cpu(&canvas, upload, &mut cpu_scratch)?;
                    state.shown = Some(canvas.stamp());
                    state.presented_once = true;
                    state.awaiting_session = false;
                    state.redraw_retry = None;
                    state.last_frame_start = Some(frame_start);
                    app.presented(FrameBackend::Cpu);
                }
            }
        }

        if state.presented_once
            && !state.awaiting_session
            && !app.session_monitor().is_some_and(|m| m.pending())
            && let Some(acc) = access.as_mut()
        {
            acc.sync(app);
        }

        if !pending_events.is_empty() || state.needs_redraw {
            continue;
        }

        let mut next_deadline = super::pace_animation_deadline(
            app.frame_deadline(),
            state.last_frame_start,
            FRAME_PACE_INTERVAL,
        );
        if let Some(task_dl) = app.task_deadline() {
            next_deadline = Some(next_deadline.map_or(task_dl, |cur| cur.min(task_dl)));
        }
        if let Some(clip_dl) = clipboard.expires_at {
            next_deadline = Some(next_deadline.map_or(clip_dl, |cur| cur.min(clip_dl)));
        }
        if let Some(paste_dl) = clipboard.paste_deadline {
            next_deadline = Some(next_deadline.map_or(paste_dl, |cur| cur.min(paste_dl)));
        }
        if let Some(retry_dl) = state.redraw_retry {
            next_deadline = Some(next_deadline.map_or(retry_dl, |cur| cur.min(retry_dl)));
        }
        let timeout = next_deadline.map(|dl| {
            let dur = dl.saturating_duration_since(Instant::now());
            Timespec {
                tv_sec: dur.as_secs() as i64,
                tv_nsec: dur.subsec_nanos() as i64,
            }
        });

        let x11_fd = win.connection_fd();
        let wake_fd = wake_read.as_fd();
        let acc_fd = access.as_ref().map(|acc| acc.fd());
        let set_fd = desktop_settings.as_ref().map(|watcher| watcher.fd());
        let mut fds = Vec::with_capacity(4);
        fds.push(PollFd::new(&x11_fd, PollFlags::IN));
        fds.push(PollFd::new(&wake_fd, PollFlags::IN));
        if let Some(fd) = acc_fd.as_ref() {
            fds.push(PollFd::new(fd, PollFlags::IN));
        }
        if let Some(fd) = set_fd.as_ref() {
            fds.push(PollFd::new(fd, PollFlags::IN));
        }

        if unsafe { (win.lib.pending)(win.display) } == 0 {
            let _ = poll(&mut fds, timeout.as_ref());
            drain_fd(wake_read.as_fd());
            if fds[0].revents().intersects(PollFlags::ERR | PollFlags::HUP) {
                win.connection_lost = true;
                break;
            }
        }
    }

    clipboard.clear(&win);
    cpu_scratch.zeroize();
    canvas.reset(1, 1, 1.0, crate::style::value::Rgba::WHITE);
    canvas.glyphs.clear();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::Key;

    #[test]
    fn a_panel_has_no_frame_and_one_size_and_stays_on_top() {
        let names = std::cell::RefCell::new(Vec::new());
        let intern = |name: &CStr| {
            let mut names = names.borrow_mut();
            let name = name.to_str().unwrap().to_owned();
            let at = names.iter().position(|known| *known == name);
            at.unwrap_or_else(|| {
                names.push(name);
                names.len() - 1
            }) as Atom
                + 100
        };
        let properties = panel_properties(620, 486, &intern);
        let values = |name: &CStr| {
            let name = intern(name);
            let found = properties.iter().find(|property| property.name == name);
            found.unwrap().values.clone()
        };
        assert_eq!(values(c"_MOTIF_WM_HINTS"), [2, 0, 0, 0, 0]);
        assert_eq!(
            values(c"_NET_WM_WINDOW_TYPE"),
            [intern(c"_NET_WM_WINDOW_TYPE_DIALOG")]
        );
        assert!(values(c"_NET_WM_STATE").contains(&intern(c"_NET_WM_STATE_ABOVE")));
        assert!(values(c"_NET_WM_STATE").contains(&intern(c"_NET_WM_STATE_SKIP_TASKBAR")));
        let size = values(c"WM_NORMAL_HINTS");
        assert_eq!((size.len(), size[0]), (18, 48));
        assert_eq!(size[5..9], [620, 486, 620, 486]);
    }

    #[test]
    fn x11_size_clamping_modifiers_and_keysyms_behave_deterministically() {
        assert_eq!(clamp_x11_size(0, 0), (1, 1));
        assert_eq!(clamp_x11_size(1200, 800), (1200, 800));
        let (w, h) = clamp_x11_size(30_000, 30_000);
        assert!(u64::from(w) * u64::from(h) <= MAX_PIXELS);

        let mods = decode_x11_modifiers(SHIFT_MASK | CONTROL_MASK | MOD1_MASK | MOD4_MASK);
        assert!(mods.shift && mods.ctrl && mods.alt && mods.logo);
        assert_eq!(decode_x11_modifiers(0), Modifiers::default());

        let key = decode_x11_key(b'a' as u32, Modifiers::default(), true);
        assert_eq!(key.key, Key::Char('a'));
        assert_eq!(key.text.as_ref().map(|s| s.expose()), Some("a"));

        let ctrl_a = decode_x11_key(b'a' as u32, decode_x11_modifiers(CONTROL_MASK), true);
        assert_eq!(ctrl_a.key, Key::Char('a'));
        assert!(ctrl_a.text.is_none());

        let enter = decode_x11_key(xkbcommon_dl::keysyms::Return, Modifiers::default(), true);
        assert_eq!(enter.key, Key::Enter);
        assert!(enter.text.is_none());
    }

    #[test]
    fn a_reset_waits_for_a_frame_and_repeats_the_title_bar() {
        let mut state = SessionState {
            presented_once: true,
            last_frame_start: Some(Instant::now()),
            ..SessionState::default()
        };
        assert!(!state.bar.notice.stale(TitleBarState::default()));
        state.reset();
        assert!(state.awaiting_session && state.needs_redraw && !state.presented_once);
        assert!(state.last_frame_start.is_none());
        assert!(state.bar.notice.stale(TitleBarState::default()));
    }

    fn canvas() -> Canvas {
        Canvas::new(8, 8, 1.0, crate::style::value::Rgba::WHITE)
    }

    const CHANGED: [PixelRect; 1] = [PixelRect {
        x: 2,
        y: 3,
        width: 4,
        height: 1,
    }];

    #[test]
    fn a_small_change_sends_only_its_own_pixels() {
        let canvas = canvas();
        let shown = Some(canvas.stamp());
        assert_eq!(
            choose_upload(shown, canvas.stamp(), &CHANGED),
            Upload::Areas(&CHANGED)
        );
        assert_eq!(choose_upload(shown, canvas.stamp(), &[]), Upload::Nothing);
    }

    #[test]
    fn a_window_that_lost_its_picture_gets_all_of_it() {
        let canvas = canvas();
        let mut state = SessionState::default();
        for areas in [&CHANGED[..], &[]] {
            assert_eq!(
                choose_upload(state.shown, canvas.stamp(), areas),
                Upload::Everything
            );
        }
        for lose in [SessionState::expose, SessionState::reset] {
            state.shown = Some(canvas.stamp());
            state.needs_redraw = false;
            lose(&mut state);
            assert!(state.needs_redraw);
            for areas in [&CHANGED[..], &[]] {
                assert_eq!(
                    choose_upload(state.shown, canvas.stamp(), areas),
                    Upload::Everything
                );
            }
        }
    }

    #[test]
    fn a_picture_the_window_never_showed_makes_the_next_one_complete() {
        let mut canvas = canvas();
        let shown = Some(canvas.stamp());
        let mut held_back = |change: &dyn Fn(&mut Canvas)| {
            change(&mut canvas);
            choose_upload(shown, canvas.stamp(), &CHANGED) == Upload::Everything
        };
        assert!(held_back(&|c| c.redraw(&Default::default(), &CHANGED)));
        assert!(held_back(&|c| {
            c.ensure(9, 8, 1.0, crate::style::value::Rgba::WHITE);
            c.ensure(8, 8, 1.0, crate::style::value::Rgba::WHITE);
        }));
    }

    fn left_press_at(x: c_int, y: c_int) -> XButtonEvent {
        let mut press: XButtonEvent = unsafe { std::mem::zeroed() };
        (press.x, press.y, press.button) = (x, y, 1);
        press
    }

    #[test]
    fn a_still_double_click_maximizes_after_the_window_manager_took_the_pointer() {
        use crate::platform::title_bar::Drag;
        let press = left_press_at(40, 12);
        let mut drag = Drag::default();
        let mut click = |time| {
            let mut events = Vec::new();
            push_button(&mut events, press, true);
            events.iter().for_each(|event| drag.track(event));
            let grab = drag.press(time, true, |x, y| (x, y) == (40.0, 12.0));
            drag.track(&Event::PointerLeft);
            grab
        };
        assert_eq!(click(1_000), Some(Grab::Move));
        assert_eq!(click(1_200), Some(Grab::ToggleMaximize));
    }

    #[test]
    fn mouse_buttons_and_the_wheel_become_the_right_events() {
        let sent = |button, pressed| {
            let mut events = Vec::new();
            let mut press = left_press_at(5, 6);
            press.button = button;
            push_button(&mut events, press, pressed);
            events
        };
        for (number, button) in [
            (1, Button::Left),
            (2, Button::Middle),
            (3, Button::Right),
            (8, Button::Other(8)),
        ] {
            assert!(matches!(
                sent(number, true)[..],
                [Event::PointerMoved { x: 5.0, y: 6.0 }, Event::PointerButton { button: b, pressed: true }] if b == button
            ));
            assert!(matches!(
                sent(number, false)[..],
                [Event::PointerButton { button: b, pressed: false }] if b == button
            ));
        }
        for (number, way) in [
            (4, (0.0, -SCROLL_STEP)),
            (5, (0.0, SCROLL_STEP)),
            (6, (-SCROLL_STEP, 0.0)),
            (7, (SCROLL_STEP, 0.0)),
        ] {
            assert!(matches!(sent(number, true)[..], [Event::Wheel { dx, dy }] if (dx, dy) == way));
            assert!(sent(number, false).is_empty());
        }
    }

    #[test]
    fn each_window_manager_hint_is_noticed_on_its_own_window() {
        const ROOT: Window = 1;
        const APP: Window = 2;
        let hints = FrameHints {
            root: ROOT,
            window: APP,
            supported: 10,
            state: 11,
            extents: 12,
            allowed: 14,
        };
        for (window, atom, noticed) in [
            (ROOT, 10, true),
            (APP, 11, true),
            (APP, 12, true),
            (APP, 14, true),
            (APP, 10, false),
            (ROOT, 11, false),
            (ROOT, 12, false),
            (ROOT, 14, false),
            (APP, 13, false),
            (3, 11, false),
        ] {
            assert_eq!(hints.changed(window, atom), noticed, "{window} {atom}");
        }
    }

    #[test]
    fn the_buttons_follow_the_window_manager_when_its_hints_change() {
        let all = Support {
            minimize: true,
            maximize: true,
            title_bar: false,
        };
        let mut frame = Frame {
            maximized: false,
            support: all,
        };
        let framed = Frame {
            maximized: true,
            support: Support {
                title_bar: true,
                ..all
            },
        };
        let usual = frame.title_bar(None);
        assert_eq!(usual, TitleBarState::default());
        frame.follow(false, || unreachable!());
        assert_eq!(frame.title_bar(None), usual);
        frame.follow(true, || framed);
        let told = frame.title_bar(None);
        assert!(told.maximized);
        assert_eq!(told.buttons, WindowButtons::new([], []));
    }

    #[test]
    fn a_move_request_names_the_pressed_button_and_its_place_on_screen() {
        let mut press: XButtonEvent = unsafe { std::mem::zeroed() };
        (press.x, press.y) = (40, 12);
        (press.x_root, press.y_root) = (640, 212);
        press.button = 1;
        assert_eq!(move_request(press), [640, 212, 8, 1, 1]);
        assert_eq!(CANCEL_MOVE, [0, 0, 11, 0, 1]);
    }

    #[test]
    fn x11_support_comes_from_the_window_manager_hints() {
        let support = |minimize, maximize, title_bar| Support {
            minimize,
            maximize,
            title_bar,
        };
        for (supported, extents, expected) in [
            (
                &[1, 7, 8, 9][..],
                &[4, 4, 30, 4][..],
                support(true, true, true),
            ),
            (&[9, 8, 7], &[0, 0, 0, 0], support(true, true, false)),
            (&[9, 8, 7], &[2, 2, 2, 2], support(true, true, false)),
            (&[8, 9], &[], support(false, true, false)),
            (&[7, 8], &[], support(true, false, false)),
            (&[1, 2], &[1, 1, 1], support(false, false, false)),
            (&[], &[0, 0, 30, 0, 0], support(false, false, false)),
            (&[], &[0, 0, 0, 30], support(false, false, false)),
        ] {
            assert_eq!(
                frame_support(&ACTIONS, supported, None, extents),
                expected,
                "{supported:?} {extents:?}"
            );
        }
        assert!(!has_all(&[8], &ACTIONS.maximized));
        assert!(has_all(&[9, 3, 8], &ACTIONS.maximized));
    }

    const ACTIONS: FrameActions = FrameActions {
        allowed: 6,
        minimize: 7,
        maximized: [8, 9],
        maximize: [18, 19],
    };

    #[test]
    fn a_window_shows_only_the_buttons_its_window_manager_allows_it() {
        const ALL: &[Atom] = &[6, 7, 8, 9];
        for (supported, allowed, minimize, maximize) in [
            (ALL, None, true, true),
            (ALL, Some(&[7, 18, 19, 30][..]), true, true),
            (ALL, Some(&[7, 30]), true, false),
            (ALL, Some(&[18, 19]), false, true),
            (ALL, Some(&[7, 18]), true, false),
            (ALL, Some(&[7, 8, 9]), true, false),
            (ALL, Some(&[]), false, false),
            (&[6, 8, 9], Some(&[7, 18, 19]), false, true),
            (&[6, 7], Some(&[7, 18, 19]), true, false),
            (&[7, 8, 9], Some(&[]), true, true),
        ] {
            let support = frame_support(&ACTIONS, supported, allowed, &[]);
            assert_eq!(
                (support.minimize, support.maximize),
                (minimize, maximize),
                "{supported:?} {allowed:?}"
            );
        }
    }
}
