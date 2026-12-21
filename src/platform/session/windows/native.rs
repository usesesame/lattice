use super::{HostSession, Watch};
use std::cell::OnceCell;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};
use std::sync::mpsc::SyncSender;
use std::time::{Duration, Instant};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WAIT_OBJECT_0, WAIT_TIMEOUT, WPARAM},
    System::{
        Power::{
            HPOWERNOTIFY, RegisterSuspendResumeNotification, UnregisterSuspendResumeNotification,
        },
        RemoteDesktop::*,
        Threading::{CreateEventW, SetEvent},
    },
    UI::{
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

thread_local! {
    static WATCH: OnceCell<Watch> = const { OnceCell::new() };
}

fn failed(operation: &str) -> io::Error {
    let cause = io::Error::last_os_error();
    io::Error::new(cause.kind(), format!("{operation}: {cause}"))
}

pub(super) struct Stop(OwnedHandle);

impl Stop {
    pub(super) fn new() -> io::Result<Self> {
        let handle = unsafe { CreateEventW(null(), 1, 0, null()) };
        if handle.is_null() {
            return Err(failed("CreateEventW"));
        }
        Ok(Self(unsafe { OwnedHandle::from_raw_handle(handle) }))
    }

    pub(super) fn signal(&self) {
        unsafe {
            SetEvent(self.0.as_raw_handle());
        }
    }
}

fn active(session: u32) -> io::Result<bool> {
    let mut buffer = null_mut();
    let mut bytes = 0;
    if unsafe {
        WTSQuerySessionInformationW(
            WTS_CURRENT_SERVER_HANDLE,
            session,
            WTSSessionInfoEx,
            &mut buffer,
            &mut bytes,
        )
    } == 0
    {
        return Err(failed("WTSQuerySessionInformationW for WTSSessionInfoEx"));
    }
    if buffer.is_null() {
        return Err(io::Error::other("missing Windows session state"));
    }
    let result = if bytes as usize >= size_of::<WTSINFOEXW>() {
        let info = unsafe { buffer.cast::<WTSINFOEXW>().read_unaligned() };
        decode(session, &info)
    } else {
        Err(io::Error::other("incomplete Windows session state"))
    };
    unsafe {
        WTSFreeMemory(buffer.cast());
    }
    result
}

fn decode(session: u32, info: &WTSINFOEXW) -> io::Result<bool> {
    if info.Level != 1 {
        return Err(io::Error::other("unsupported Windows session state"));
    }
    let state = unsafe { &info.Data.WTSInfoExLevel1 };
    if state.SessionId != session {
        return Err(io::Error::other("wrong Windows session"));
    }
    match state.SessionFlags as u32 {
        WTS_SESSIONSTATE_UNLOCK => Ok(state.SessionState == WTSActive),
        WTS_SESSIONSTATE_LOCK => Ok(false),
        _ => Err(io::Error::other("unknown Windows lock state")),
    }
}

unsafe extern "system" fn receive(
    hwnd: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    WATCH.with(|slot| {
        if let Some(watch) = slot.get() {
            watch.message(message, w, l);
        }
    });
    match message {
        WM_CLOSE => 0,
        WM_QUERYENDSESSION | WM_POWERBROADCAST => 1,
        _ => unsafe { DefSubclassProc(hwnd, message, w, l) },
    }
}

struct Window {
    hwnd: HWND,
    registered: bool,
    power: HPOWERNOTIFY,
}

impl Window {
    fn create() -> io::Result<Self> {
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                windows_sys::core::w!("STATIC"),
                null(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                null_mut(),
                null(),
            )
        };
        if hwnd.is_null() {
            return Err(failed("CreateWindowExW"));
        }
        let window = Self {
            hwnd,
            registered: false,
            power: 0,
        };
        if unsafe { SetWindowSubclass(hwnd, Some(receive), 1, 0) } == 0 {
            return Err(io::Error::other("Windows session callback unavailable"));
        }
        Ok(window)
    }

    fn subscribe(&mut self) -> io::Result<()> {
        if unsafe { WTSRegisterSessionNotification(self.hwnd, NOTIFY_FOR_THIS_SESSION) } == 0 {
            return Err(failed("WTSRegisterSessionNotification"));
        }
        self.registered = true;
        self.power =
            unsafe { RegisterSuspendResumeNotification(self.hwnd, DEVICE_NOTIFY_WINDOW_HANDLE) };
        if self.power == 0 {
            return Err(failed("RegisterSuspendResumeNotification"));
        }
        Ok(())
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            if self.power != 0 {
                UnregisterSuspendResumeNotification(self.power);
            }
            if self.registered {
                WTSUnRegisterSessionNotification(self.hwnd);
            }
            RemoveWindowSubclass(self.hwnd, Some(receive), 1);
            DestroyWindow(self.hwnd);
        }
    }
}

pub(super) fn listen(
    source: HostSession,
    stop: &Stop,
    ready: &SyncSender<io::Result<()>>,
) -> io::Result<()> {
    let mut session = 0;
    if unsafe { ProcessIdToSessionId(std::process::id(), &mut session) } == 0 {
        return Err(failed("ProcessIdToSessionId"));
    }
    WATCH.with(|slot| {
        let watch = slot.get_or_init(|| Watch::new(session, source.0.clone()));
        let mut window = Window::create()?;
        window.subscribe()?;
        watch.refresh(active)?;
        if ready.send(Ok(())).is_err() {
            return Ok(());
        }
        pump(watch, stop)
    })
}

fn pump(watch: &Watch, stop: &Stop) -> io::Result<()> {
    let handle = stop.0.as_raw_handle();
    let interval = Duration::from_secs(5);
    let mut check = Instant::now() + interval;
    loop {
        let timeout = check.saturating_duration_since(Instant::now()).as_millis() as u32;
        let result = unsafe {
            MsgWaitForMultipleObjectsEx(1, &handle, timeout, QS_ALLINPUT, MWMO_INPUTAVAILABLE)
        };
        if result == WAIT_OBJECT_0 {
            return Ok(());
        }
        if result != WAIT_TIMEOUT && result != WAIT_OBJECT_0 + 1 {
            return Err(failed("MsgWaitForMultipleObjectsEx"));
        }
        let mut msg = MSG::default();
        for _ in 0..64 {
            if unsafe { PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) } == 0 {
                break;
            }
            if msg.message == WM_QUIT {
                return Ok(());
            }
            if matches!(
                msg.message,
                WM_WTSSESSION_CHANGE
                    | WM_POWERBROADCAST
                    | WM_QUERYENDSESSION
                    | WM_ENDSESSION
                    | WM_CLOSE
            ) {
                unsafe {
                    DispatchMessageW(&msg);
                }
            }
        }
        if watch.dirty.get() || Instant::now() >= check {
            watch.refresh(active)?;
            check = Instant::now() + interval;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::session::{HostState, Monitor};

    #[test]
    fn only_a_matching_active_unlocked_session_can_open_the_gate() {
        let mut info = WTSINFOEXW::default();
        assert!(decode(7, &info).is_err());
        info.Level = 1;
        info.Data.WTSInfoExLevel1.SessionId = 7;
        assert!(decode(8, &info).is_err());
        info.Data.WTSInfoExLevel1.SessionFlags = -1;
        assert!(decode(7, &info).is_err());
        info.Data.WTSInfoExLevel1.SessionFlags = WTS_SESSIONSTATE_UNLOCK as i32;
        info.Data.WTSInfoExLevel1.SessionState = WTSDisconnected;
        assert!(!decode(7, &info).unwrap());
        info.Data.WTSInfoExLevel1.SessionState = WTSActive;
        assert!(decode(7, &info).unwrap());
        info.Data.WTSInfoExLevel1.SessionFlags = WTS_SESSIONSTATE_LOCK as i32;
        assert!(!decode(7, &info).unwrap());
    }

    #[test]
    fn a_real_hidden_window_receives_notifications_and_exits_on_stop() {
        let (monitor, _source) = Monitor::from_host(HostState::Active);
        let gate = monitor.gate();
        let stop = std::sync::Arc::new(Stop::new().unwrap());
        let cancel = stop.clone();
        let (ready, receiver) = std::sync::mpsc::channel();
        let listener = std::thread::spawn(move || {
            WATCH.with(|slot| {
                let watch = slot.get_or_init(|| Watch::new(7, gate));
                let window = Window::create().unwrap();
                ready.send(window.hwnd as usize).unwrap();
                pump(watch, &cancel).unwrap();
            });
        });
        let hwnd = receiver.recv_timeout(Duration::from_secs(5)).unwrap() as HWND;
        unsafe {
            SendMessageW(hwnd, WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK as usize, 7);
        }
        assert!(monitor.take() && monitor.blocked());
        unsafe {
            SendMessageW(hwnd, WM_POWERBROADCAST, PBT_APMSUSPEND as usize, 0);
        }
        assert!(monitor.take() && monitor.blocked());
        stop.signal();
        listener.join().unwrap();
        assert_eq!(unsafe { IsWindow(hwnd) }, 0);
    }
}
