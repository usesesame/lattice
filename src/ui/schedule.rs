use super::Context;
use crate::platform::Waker;
use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

pub const MESSAGE_CAPACITY: usize = 1024;
pub const TIMER_CAPACITY: usize = 256;
pub const BATCH_SIZE: usize = 32;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct TimerId(u64);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ScheduleError {
    Full,
    Closed,
    InvalidDeadline,
}

struct Inbox<Msg> {
    pending: VecDeque<Msg>,
    wake: Option<Waker>,
    closed: bool,
}

pub struct Sender<Msg>(Weak<Mutex<Inbox<Msg>>>);

impl<Msg> Clone for Sender<Msg> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<Msg> std::fmt::Debug for Sender<Msg> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Sender")
    }
}

impl<Msg> Sender<Msg> {
    pub fn send(&self, message: Msg) -> Result<(), ScheduleError> {
        let inbox = self.0.upgrade().ok_or(ScheduleError::Closed)?;
        let mut inbox = inbox.lock().unwrap_or_else(|e| e.into_inner());
        if inbox.closed {
            return Err(ScheduleError::Closed);
        }
        if inbox.pending.len() >= MESSAGE_CAPACITY {
            return Err(ScheduleError::Full);
        }
        inbox.pending.push_back(message);
        if inbox.pending.len() == 1
            && let Some(wake) = &inbox.wake
        {
            wake.wake();
        }
        Ok(())
    }
}

enum Timer<Msg> {
    Once(Msg),
    Repeat(Duration, Box<dyn Fn() -> Msg>),
}

pub(super) struct Schedule<Msg> {
    pub now: Instant,
    inbox: Arc<Mutex<Inbox<Msg>>>,
    timers: BTreeMap<(Instant, TimerId), Timer<Msg>>,
    closed: bool,
}

impl<Msg> Schedule<Msg> {
    pub fn new(now: Instant) -> Self {
        Self {
            now,
            inbox: Arc::new(Mutex::new(Inbox {
                pending: VecDeque::new(),
                wake: None,
                closed: false,
            })),
            timers: BTreeMap::new(),
            closed: false,
        }
    }

    pub fn connect(&self, waker: Waker) {
        self.inbox.lock().unwrap().wake = Some(waker);
    }

    pub fn shutdown(&mut self) {
        self.closed = true;
        let pending = {
            let mut inbox = self.inbox.lock().unwrap();
            inbox.closed = true;
            inbox.wake = None;
            std::mem::take(&mut inbox.pending)
        };
        self.timers.clear();
        drop(pending);
    }

    fn add(&mut self, delay: Duration, timer: Timer<Msg>) -> Result<TimerId, ScheduleError> {
        if self.closed {
            return Err(ScheduleError::Closed);
        }
        if self.timers.len() >= TIMER_CAPACITY {
            return Err(ScheduleError::Full);
        }
        let at = self
            .now
            .checked_add(delay)
            .ok_or(ScheduleError::InvalidDeadline)?;
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = TimerId(
            NEXT.try_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
                .map_err(|_| ScheduleError::Full)?,
        );
        self.timers.insert((at, id), timer);
        Ok(id)
    }

    pub fn deadline(&self) -> Option<Instant> {
        if !self.inbox.lock().unwrap().pending.is_empty() {
            return Some(self.now);
        }
        self.timers.first_key_value().map(|(&(at, _), _)| at)
    }

    pub fn drain(&self) -> Vec<Msg> {
        let mut inbox = self.inbox.lock().unwrap();
        let n = inbox.pending.len().min(BATCH_SIZE);
        inbox.pending.drain(..n).collect()
    }

    pub fn due(&self) -> Vec<(Instant, TimerId)> {
        self.timers
            .keys()
            .copied()
            .take_while(|(at, _)| *at <= self.now)
            .take(BATCH_SIZE)
            .collect()
    }

    pub fn fire(&mut self, key: (Instant, TimerId)) -> Option<Msg> {
        match self.timers.remove(&key)? {
            Timer::Once(msg) => Some(msg),
            Timer::Repeat(interval, make) => {
                let message = make();
                if let Some(next) = self.now.checked_add(interval) {
                    self.timers
                        .insert((next, key.1), Timer::Repeat(interval, make));
                }
                Some(message)
            }
        }
    }
}

impl<Msg> Drop for Schedule<Msg> {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl<Msg> Context<Msg> {
    pub fn sender(&self) -> Sender<Msg> {
        Sender(Arc::downgrade(&self.schedule.inbox))
    }

    pub fn after(&mut self, delay: Duration, message: Msg) -> Result<TimerId, ScheduleError> {
        self.schedule.add(delay, Timer::Once(message))
    }

    pub fn every(
        &mut self,
        interval: Duration,
        make: impl Fn() -> Msg + 'static,
    ) -> Result<TimerId, ScheduleError> {
        if interval.is_zero() {
            return Err(ScheduleError::InvalidDeadline);
        }
        self.schedule
            .add(interval, Timer::Repeat(interval, Box::new(make)))
    }

    pub fn cancel(&mut self, id: TimerId) -> bool {
        let timers = &mut self.schedule.timers;
        let Some(key) = timers
            .keys()
            .find(|(_, candidate)| *candidate == id)
            .copied()
        else {
            return false;
        };
        timers.remove(&key).is_some()
    }
}
