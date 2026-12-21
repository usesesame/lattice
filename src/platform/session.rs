#[cfg(target_os = "linux")]
mod linux;
#[cfg(any(target_os = "macos", test))]
mod macos;
#[cfg(target_os = "windows")]
mod windows;

use super::Waker;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

const PENDING: u64 = 1;
const BLOCKED: u64 = 2;
const CLOSED: u64 = 4;
const GENERATION: u64 = 8;

struct State {
    status: AtomicU64,
    wake: OnceLock<Waker>,
}

#[derive(Clone)]
pub struct Gate(Arc<State>);

impl Gate {
    fn new() -> Self {
        Self(Arc::new(State {
            status: AtomicU64::new(0),
            wake: OnceLock::new(),
        }))
    }

    pub fn generation(&self) -> Option<u64> {
        let value = self.0.status.load(Ordering::Acquire);
        (value & (PENDING | BLOCKED) == 0).then_some(value / GENERATION)
    }

    pub(crate) fn pending(&self) -> bool {
        self.0.status.load(Ordering::Acquire) & PENDING != 0
    }

    fn publish(&self, blocked: bool) {
        self.transition(if blocked { BLOCKED } else { 0 });
    }

    fn close(&self) {
        self.transition(BLOCKED | CLOSED);
    }

    fn transition(&self, flags: u64) {
        if self
            .0
            .status
            .try_update(Ordering::AcqRel, Ordering::Acquire, |value| {
                (value & CLOSED == 0)
                    .then(|| (value & !(GENERATION - 1)).wrapping_add(GENERATION) | PENDING | flags)
            })
            .is_ok()
            && let Some(wake) = self.0.wake.get()
        {
            wake.wake();
        }
    }
}

pub struct Monitor {
    gate: Gate,
    #[cfg(target_os = "linux")]
    listener: Option<linux::Listener>,
    #[cfg(target_os = "macos")]
    listener: Option<macos::Listener>,
    #[cfg(target_os = "windows")]
    listener: Option<windows::Listener>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum HostState {
    Active,
    Blocked,
}

pub struct HostSession(Gate);

impl HostSession {
    pub fn notify(&mut self, state: HostState) {
        self.0.publish(state == HostState::Blocked);
    }
}

impl Drop for HostSession {
    fn drop(&mut self) {
        self.0.close();
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        self.gate.close();
        #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
        self.listener.take();
    }
}

impl Monitor {
    pub fn from_host(initial: HostState) -> (Self, HostSession) {
        let gate = Gate::new();
        if initial == HostState::Blocked {
            gate.publish(true);
        }
        let source = HostSession(gate.clone());
        (
            Self {
                gate,
                #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
                listener: None,
            },
            source,
        )
    }

    pub fn gate(&self) -> Gate {
        self.gate.clone()
    }

    pub(crate) fn attach(&self, wake: Waker) {
        let _ = self.gate.0.wake.set(wake);
        if self.pending() {
            self.gate.0.wake.get().unwrap().wake();
        }
    }

    pub(crate) fn pending(&self) -> bool {
        self.gate.pending()
    }

    pub(crate) fn take(&self) -> bool {
        self.pending() && self.gate.0.status.fetch_and(!PENDING, Ordering::AcqRel) & PENDING != 0
    }

    pub(crate) fn blocked(&self) -> bool {
        self.gate.generation().is_none()
    }
}

#[cfg(test)]
mod tests;
