#[cfg(target_os = "macos")]
mod native;

use super::Gate;
#[cfg(target_os = "macos")]
use super::{HostSession, Monitor};
use std::io;
use std::sync::Mutex;
#[cfg(target_os = "macos")]
use std::sync::{Arc, mpsc};
#[cfg(target_os = "macos")]
use std::thread;
#[cfg(target_os = "macos")]
use std::time::Duration;

const IOKIT_CAN_SYSTEM_SLEEP: u32 = 0xE000_0270;
const IOKIT_SYSTEM_WILL_SLEEP: u32 = 0xE000_0280;
const IOKIT_SYSTEM_WILL_NOT_SLEEP: u32 = 0xE000_0290;
const IOKIT_SYSTEM_HAS_POWERED_ON: u32 = 0xE000_0300;

#[cfg(target_os = "macos")]
pub(super) struct Listener {
    stop: Arc<native::Stop>,
    thread: Option<thread::JoinHandle<()>>,
}

#[cfg(target_os = "macos")]
impl Drop for Listener {
    fn drop(&mut self) {
        self.stop.signal();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(target_os = "macos")]
impl Monitor {
    pub fn system() -> io::Result<Self> {
        let gate = Gate::new();
        let source = HostSession(gate.clone());
        let stop = Arc::new(native::Stop::new());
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
                if let Ok(Err(error)) = result {
                    let _ = thread.join();
                    return Err(error);
                }
                Err(io::Error::other("macOS session listener did not start"))
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SessionEvent {
    ScreenLocked,
    ScreenUnlocked,
    WillSleep,
    DidWake,
    ScreensDidSleep,
    ScreensDidWake,
    SessionResigned,
    SessionBecameActive,
    WillPowerOff,
}

#[derive(Default, Clone, Copy)]
struct Holds {
    locked: bool,
    sleeping: bool,
    screens_asleep: bool,
    console_inactive: bool,
}

impl Holds {
    fn any(self) -> bool {
        self.locked || self.sleeping || self.screens_asleep || self.console_inactive
    }
}

struct WatchState {
    holds: Holds,
    dirty: bool,
    blocked: bool,
    sequence: u64,
}

pub(super) struct Watch {
    gate: Gate,
    state: Mutex<WatchState>,
}

impl Watch {
    pub(super) fn new(gate: Gate) -> Self {
        Self {
            gate,
            state: Mutex::new(WatchState {
                holds: Holds::default(),
                dirty: true,
                blocked: false,
                sequence: 0,
            }),
        }
    }

    pub(super) fn event(&self, event: SessionEvent) {
        if event == SessionEvent::WillPowerOff {
            self.gate.close();
            return;
        }
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match event {
            SessionEvent::ScreenLocked => state.holds.locked = true,
            SessionEvent::ScreenUnlocked => state.holds.locked = false,
            SessionEvent::WillSleep => state.holds.sleeping = true,
            SessionEvent::DidWake => state.holds.sleeping = false,
            SessionEvent::ScreensDidSleep => state.holds.screens_asleep = true,
            SessionEvent::ScreensDidWake => state.holds.screens_asleep = false,
            SessionEvent::SessionResigned => state.holds.console_inactive = true,
            SessionEvent::SessionBecameActive => state.holds.console_inactive = false,
            SessionEvent::WillPowerOff => unreachable!(),
        }
        state.dirty = true;
        state.blocked = true;
        state.sequence = state.sequence.wrapping_add(1);
        self.gate.publish(true);
    }

    pub(super) fn is_dirty(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .dirty
    }

    pub(super) fn refresh(&self, query: impl FnOnce() -> io::Result<bool>) -> io::Result<()> {
        let (holds, start_seq) = {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            state.dirty = false;
            (state.holds, state.sequence)
        };
        let blocked = holds.any() || !query().inspect_err(|_| self.gate.close())?;
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if !state.dirty && state.sequence == start_seq && state.blocked != blocked {
            state.blocked = blocked;
            self.gate.publish(blocked);
        }
        Ok(())
    }
}

pub(super) fn decode_session_state(
    on_console: Option<bool>,
    screen_locked: Option<bool>,
) -> io::Result<bool> {
    if on_console != Some(true) {
        return Ok(false);
    }
    Ok(screen_locked != Some(true))
}

pub(super) fn classify_notification(name: &str) -> Option<SessionEvent> {
    match name {
        "com.apple.screenIsLocked" => Some(SessionEvent::ScreenLocked),
        "com.apple.screenIsUnlocked" => Some(SessionEvent::ScreenUnlocked),
        "NSWorkspaceWillSleepNotification" => Some(SessionEvent::WillSleep),
        "NSWorkspaceDidWakeNotification" => Some(SessionEvent::DidWake),
        "NSWorkspaceScreensDidSleepNotification" => Some(SessionEvent::ScreensDidSleep),
        "NSWorkspaceScreensDidWakeNotification" => Some(SessionEvent::ScreensDidWake),
        "NSWorkspaceSessionDidResignActiveNotification" => Some(SessionEvent::SessionResigned),
        "NSWorkspaceSessionDidBecomeActiveNotification" => Some(SessionEvent::SessionBecameActive),
        "NSWorkspaceWillPowerOffNotification" => Some(SessionEvent::WillPowerOff),
        _ => None,
    }
}

pub(super) fn classify_iokit_power_message(message: u32) -> Option<SessionEvent> {
    match message {
        IOKIT_SYSTEM_WILL_SLEEP => Some(SessionEvent::WillSleep),
        IOKIT_SYSTEM_WILL_NOT_SLEEP | IOKIT_SYSTEM_HAS_POWERED_ON => Some(SessionEvent::DidWake),
        _ => None,
    }
}

pub(super) fn iokit_requires_power_ack(message: u32) -> bool {
    matches!(message, IOKIT_CAN_SYSTEM_SLEEP | IOKIT_SYSTEM_WILL_SLEEP)
}

#[cfg(test)]
mod tests;
