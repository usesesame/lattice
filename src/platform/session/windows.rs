mod native;

use super::{Gate, HostSession, Monitor};
use std::cell::Cell;
use std::io;
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub(super) struct Listener {
    stop: Arc<native::Stop>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stop.signal();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Monitor {
    pub fn system() -> io::Result<Self> {
        let gate = Gate::new();
        let source = HostSession(gate.clone());
        let stop = Arc::new(native::Stop::new()?);
        let cancel = stop.clone();
        let (ready, started) = mpsc::sync_channel(1);
        let thread = thread::Builder::new()
            .name("lattice-session".into())
            .spawn(move || {
                if let Err(error) = native::listen(source, &cancel, &ready) {
                    let _ = ready.try_send(Err(error));
                }
            })?;
        match started.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(())) => Ok(Self {
                gate,
                listener: Some(Listener {
                    stop,
                    thread: Some(thread),
                }),
            }),
            result => {
                stop.signal();
                gate.close();
                Err(match result {
                    Ok(Err(error)) => error,
                    _ => io::Error::other("Windows session listener did not start"),
                })
            }
        }
    }
}

#[derive(Default, Clone, Copy)]
struct Holds {
    sleeping: bool,
    disconnected: bool,
    locked: bool,
    signing_out: bool,
}

struct Watch {
    session: u32,
    gate: Gate,
    holds: Cell<Holds>,
    dirty: Cell<bool>,
    blocked: Cell<bool>,
}

impl Watch {
    fn new(session: u32, gate: Gate) -> Self {
        Self {
            session,
            gate,
            holds: Cell::default(),
            dirty: Cell::new(true),
            blocked: Cell::new(false),
        }
    }

    fn message(&self, message: u32, event: usize, session: isize) {
        let mut holds = self.holds.get();
        match message {
            WM_WTSSESSION_CHANGE if session as usize == self.session as usize => match event as u32
            {
                WTS_SESSION_LOCK => holds.locked = true,
                WTS_SESSION_UNLOCK => holds.locked = false,
                WTS_CONSOLE_DISCONNECT | WTS_REMOTE_DISCONNECT => holds.disconnected = true,
                WTS_CONSOLE_CONNECT | WTS_REMOTE_CONNECT => holds.disconnected = false,
                WTS_SESSION_LOGOFF | WTS_SESSION_TERMINATE => return self.gate.close(),
                WTS_SESSION_LOGON | WTS_SESSION_REMOTE_CONTROL => {}
                _ => return,
            },
            WM_POWERBROADCAST => match event as u32 {
                PBT_APMSUSPEND => holds.sleeping = true,
                PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND | PBT_APMRESUMECRITICAL => {
                    holds.sleeping = false
                }
                _ => return,
            },
            WM_QUERYENDSESSION => holds.signing_out = true,
            WM_ENDSESSION if event == 0 => holds.signing_out = false,
            WM_ENDSESSION | WM_DESTROY | WM_CLOSE => return self.gate.close(),
            _ => return,
        }
        self.holds.set(holds);
        self.dirty.set(true);
        self.blocked.set(true);
        self.gate.publish(true);
    }

    fn refresh(&self, query: impl FnOnce(u32) -> io::Result<bool>) -> io::Result<()> {
        self.dirty.set(false);
        let holds = self.holds.get();
        let blocked = holds.locked
            || holds.sleeping
            || holds.disconnected
            || holds.signing_out
            || !query(self.session).inspect_err(|_| self.gate.close())?;
        if !self.dirty.get() && self.blocked.replace(blocked) != blocked {
            self.gate.publish(blocked);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
