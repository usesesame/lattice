use super::poll_timeout;
use rustix::event::{PollFd, PollFlags, poll};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};
use wayland_client::backend::WaylandError;
use wayland_client::protocol::{
    wl_callback::{self, WlCallback},
    wl_registry::{self, WlRegistry},
    wl_seat::{self, Capability, WlSeat},
};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::ext::idle_notify::v1::client::{
    ext_idle_notification_v1::{self, ExtIdleNotificationV1},
    ext_idle_notifier_v1::{ExtIdleNotifierV1, REQ_GET_INPUT_IDLE_NOTIFICATION_SINCE},
};

#[derive(Clone, Copy)]
struct Pace {
    quiet: Duration,
    every: Duration,
    trust: Duration,
}

const PACE: Pace = Pace {
    quiet: Duration::from_secs(20),
    every: Duration::from_secs(4),
    trust: Duration::from_secs(6),
};

struct Proof {
    pace: Pace,
    idle: bool,
    steady: Option<Instant>,
    answered: Option<Instant>,
    settled: bool,
    used: Option<Instant>,
}

impl Proof {
    fn new(pace: Pace) -> Self {
        Self {
            pace,
            idle: false,
            steady: None,
            answered: None,
            settled: false,
            used: None,
        }
    }

    fn holds(&self, now: Instant) -> bool {
        self.answered
            .is_none_or(|last| now.saturating_duration_since(last) <= self.pace.trust)
    }

    fn answer(&mut self, asked: Instant, now: Instant) {
        self.answered = Some(asked);
        let steady = *self.steady.get_or_insert(now);
        if !self.idle && self.settled {
            self.used = asked.checked_sub(self.pace.quiet);
        }
        self.settled |= asked >= steady + self.pace.quiet + self.pace.every;
    }

    fn idle_for(&self, now: Instant) -> Option<Duration> {
        self.used
            .filter(|_| self.holds(now))
            .map(|used| now.saturating_duration_since(used))
    }
}

fn open(proof: &Mutex<Proof>) -> MutexGuard<'_, Proof> {
    proof.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(in crate::platform) struct IdleWatch(Arc<Mutex<Proof>>);

impl IdleWatch {
    pub fn start() -> Option<Self> {
        Self::on(Connection::connect_to_env().ok()?, PACE)
    }

    fn on(conn: Connection, pace: Pace) -> Option<Self> {
        let queue = conn.new_event_queue();
        conn.display().get_registry(&queue.handle(), ());
        let proof = Arc::new(Mutex::new(Proof::new(pace)));
        let watcher = Watcher {
            conn,
            pace,
            proof: Arc::downgrade(&proof),
            seat: None,
            devices: None,
            notifier: None,
            notification: None,
            question: None,
            ask_at: None,
        };
        std::thread::Builder::new()
            .name("lattice-idle".into())
            .spawn(move || watcher.run(queue))
            .ok()?;
        Some(Self(proof))
    }

    pub fn idle_for(&self) -> Option<Duration> {
        open(&self.0).idle_for(Instant::now())
    }
}

struct Watcher {
    conn: Connection,
    pace: Pace,
    proof: Weak<Mutex<Proof>>,
    seat: Option<(u32, WlSeat)>,
    devices: Option<WEnum<Capability>>,
    notifier: Option<(u32, ExtIdleNotifierV1)>,
    notification: Option<ExtIdleNotificationV1>,
    question: Option<(WlCallback, Instant)>,
    ask_at: Option<Instant>,
}

impl Watcher {
    fn run(mut self, mut queue: EventQueue<Self>) {
        while self.proof.strong_count() > 0 && self.turn(&mut queue).is_ok() {}
        self.stop();
    }

    fn turn(&mut self, queue: &mut EventQueue<Self>) -> Result<(), ()> {
        queue.dispatch_pending(self).map_err(drop)?;
        if self.ask_at.is_some_and(|at| at <= Instant::now()) {
            let asked = Instant::now();
            let question = self.conn.display().sync(&queue.handle(), ());
            self.question = Some((question, asked));
            self.ask_at = None;
        }
        queue.flush().map_err(drop)?;
        let Some(guard) = queue.prepare_read() else {
            return Ok(());
        };
        let check = self
            .question
            .is_some()
            .then(|| Instant::now() + self.pace.every);
        let next = self.ask_at.or(check);
        let ready = poll(
            &mut [PollFd::new(
                &guard.connection_fd(),
                PollFlags::IN | PollFlags::ERR,
            )],
            poll_timeout(next).as_ref(),
        );
        if ready.is_ok_and(|ready| ready > 0) {
            match guard.read() {
                Err(WaylandError::Io(error)) if error.kind() == std::io::ErrorKind::WouldBlock => {}
                read => drop(read.map_err(drop)?),
            }
        }
        Ok(())
    }

    fn proof(&self, change: impl FnOnce(&mut Proof)) {
        if let Some(proof) = self.proof.upgrade() {
            change(&mut open(&proof));
        }
    }

    fn start(&mut self, qh: &QueueHandle<Self>) {
        self.stop();
        if let (Some((_, notifier)), Some((_, seat))) = (&self.notifier, &self.seat) {
            let quiet = self.pace.quiet.as_millis() as u32;
            self.notification = Some(notifier.get_input_idle_notification(quiet, seat, qh, ()));
            self.ask_at = Some(Instant::now());
        }
    }

    fn stop(&mut self) {
        if let Some(notification) = self.notification.take() {
            notification.destroy();
        }
        self.question = None;
        self.ask_at = None;
        self.proof(|proof| *proof = Proof::new(proof.pace));
    }
}

impl Dispatch<WlRegistry, ()> for Watcher {
    fn event(
        watcher: &mut Self,
        registry: &WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        match event {
            wl_registry::Event::Global {
                name, interface, ..
            } if interface == WlSeat::interface().name && watcher.seat.is_none() => {
                watcher.seat = Some((name, registry.bind(name, 1, qh, ())));
                watcher.start(qh);
            }
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } if interface == ExtIdleNotifierV1::interface().name
                && version >= REQ_GET_INPUT_IDLE_NOTIFICATION_SINCE
                && watcher.notifier.is_none() =>
            {
                let notifier = registry.bind(name, REQ_GET_INPUT_IDLE_NOTIFICATION_SINCE, qh, ());
                watcher.notifier = Some((name, notifier));
                watcher.start(qh);
            }
            wl_registry::Event::GlobalRemove { name } => {
                let seat = watcher.seat.take_if(|(seat, _)| *seat == name);
                let notifier = watcher.notifier.take_if(|(ours, _)| *ours == name);
                if seat.is_some() || notifier.is_some() {
                    watcher.stop();
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<WlSeat, ()> for Watcher {
    fn event(
        watcher: &mut Self,
        seat: &WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities { capabilities } = event
            && watcher.seat.as_ref().is_some_and(|(_, ours)| ours == seat)
            && watcher
                .devices
                .replace(capabilities)
                .is_some_and(|before| before != capabilities)
        {
            watcher.start(qh);
        }
    }
}

impl Dispatch<ExtIdleNotificationV1, ()> for Watcher {
    fn event(
        watcher: &mut Self,
        notification: &ExtIdleNotificationV1,
        event: ext_idle_notification_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if watcher.notification.as_ref() == Some(notification) {
            let idle = matches!(event, ext_idle_notification_v1::Event::Idled);
            watcher.proof(|proof| proof.idle = idle);
            if !idle && watcher.question.is_none() {
                watcher.ask_at = Some(Instant::now());
            }
        }
    }
}

impl Dispatch<WlCallback, ()> for Watcher {
    fn event(
        watcher: &mut Self,
        callback: &WlCallback,
        _: wl_callback::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        let Some((_, asked)) = watcher.question.take_if(|(ours, _)| ours == callback) else {
            return;
        };
        let now = Instant::now();
        let mut holds = true;
        watcher.proof(|proof| {
            holds = proof.holds(now);
            if holds {
                proof.answer(asked, now);
            }
        });
        if holds {
            watcher.ask_at = Some(now + watcher.pace.every);
        } else {
            watcher.start(qh);
        }
    }
}

delegate_noop!(Watcher: ExtIdleNotifierV1);

#[cfg(test)]
mod tests;
