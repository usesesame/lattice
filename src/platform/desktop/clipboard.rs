#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "windows")]
mod windows;

use super::{App, Event, Reply, Waker, Window};
use crate::platform::{ClipboardRequest, paste::Reader, session::Gate};
use crate::secret::Secret;
use crate::view::{Clip, clipboard_key};
#[cfg(target_os = "macos")]
use macos::{Access, Owned};
use std::sync::Arc;
use std::time::{Duration, Instant};
#[cfg(target_os = "windows")]
use windows::{Access, Owned};

const MAX_BYTES: usize = 4 * 1024 * 1024;

struct Session(Option<(Gate, u64)>);

impl Session {
    fn new(gate: Option<Gate>) -> Option<Self> {
        Some(Self(match gate {
            Some(gate) => {
                let generation = gate.generation()?;
                Some((gate, generation))
            }
            None => None,
        }))
    }

    fn current(&self) -> bool {
        self.0
            .as_ref()
            .is_none_or(|(gate, generation)| gate.generation() == Some(*generation))
    }
}

pub(super) struct Clipboard {
    owned: Option<Owned>,
    reader: Reader,
}

impl Clipboard {
    pub(super) fn new(waker: Waker) -> Self {
        Self {
            owned: None,
            reader: Reader::new(waker),
        }
    }

    pub(super) fn reset(&mut self) {
        self.reader.cancel();
        self.clear();
    }

    pub(super) fn pasted(&mut self, now: Instant) -> Option<Secret> {
        self.reader.take(now)
    }

    pub(super) fn deadline(&self) -> Option<Instant> {
        self.owned
            .as_ref()
            .and_then(|item| item.deadline)
            .into_iter()
            .chain(self.reader.deadline())
            .min()
    }

    pub(super) fn expire(&mut self, now: Instant) {
        if self
            .owned
            .as_ref()
            .and_then(|item| item.deadline)
            .is_some_and(|at| at <= now)
        {
            self.clear();
        }
    }

    fn clear(&mut self) {
        let Some(mut item) = self.owned.take() else {
            return;
        };
        if item.release() {
            return;
        }
        item.deadline = Some(Instant::now() + Duration::from_millis(100));
        self.owned = Some(item);
    }

    pub(super) fn shutdown(&mut self) {
        self.reader.cancel();
        for delay in [0, 10, 25, 50, 100] {
            if self.owned.is_none() {
                break;
            }
            std::thread::sleep(Duration::from_millis(delay));
            self.clear();
        }
    }

    fn write(
        &mut self,
        access: &Access,
        text: &Secret,
        sensitive: bool,
        clear_after: Option<Duration>,
    ) -> bool {
        if text.is_empty() || text.len() > MAX_BYTES || text.expose().contains('\0') {
            return false;
        }
        let now = Instant::now();
        let deadline = clear_after.map(|d| now.checked_add(d).unwrap_or(now));
        deadline != Some(now) && self.publish(access, text, sensitive, deadline)
    }

    pub(super) fn copy_late(&mut self, app: &mut dyn App, window: Option<&Arc<Window>>) {
        for request in app.clipboard() {
            let ClipboardRequest::Copy {
                text,
                sensitive,
                clear_after,
            } = request
            else {
                continue;
            };
            let written = Session::new(app.session_monitor().map(|m| m.gate()))
                .and_then(|session| Access::for_window(window?, session))
                .is_some_and(|access| self.write(&access, &text, sensitive, clear_after));
            app.clipboard_written(written);
        }
    }

    pub(super) fn dispatch(
        &mut self,
        app: &mut dyn App,
        window: Option<&Arc<Window>>,
        ready: bool,
        event: &Event,
    ) -> Reply {
        if event.interrupts_paste() {
            self.reader.cancel();
        }
        let key = match event {
            Event::Key(key) if key.pressed => Some(key),
            Event::PointerButton { pressed: false, .. }
            | Event::TouchUp { .. }
            | Event::Access(_) => None,
            _ => return app.event(event),
        };
        let access = window.filter(|_| ready).and_then(|w| {
            let session = Session::new(app.session_monitor().map(|m| m.gate()))?;
            Access::for_window(w, session)
        });
        if let Some(key) = key
            && clipboard_key(key) == Some(Clip::Cut)
        {
            return app.cut_selection(key, &mut |text| {
                access
                    .as_ref()
                    .is_some_and(|a| self.write(a, text, false, None))
            });
        }
        let reply = app.event(event);
        if reply.close || reply.session_reset {
            return reply;
        }
        for request in app.clipboard() {
            match request {
                ClipboardRequest::Copy {
                    text,
                    sensitive,
                    clear_after,
                } => {
                    let written = access
                        .as_ref()
                        .is_some_and(|access| self.write(access, &text, sensitive, clear_after));
                    app.clipboard_written(written);
                }
                ClipboardRequest::Paste if key.and_then(clipboard_key) == Some(Clip::Paste) => {
                    if let Some(access) = access {
                        self.request(access);
                    }
                    break;
                }
                ClipboardRequest::Paste => {}
            }
        }
        reply
    }
}
