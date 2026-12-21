use super::{Secret, Waker};
use std::sync::{Arc, mpsc};
use std::thread::{Builder, JoinHandle};
use std::time::{Duration, Instant};

pub(super) struct Reader {
    wake: Waker,
    worker: Option<JoinHandle<()>>,
    pending: Option<Pending>,
}

struct Pending {
    current: Arc<dyn Fn() -> bool + Send + Sync>,
    deadline: Instant,
    result: mpsc::Receiver<Secret>,
}

impl Reader {
    pub(super) fn new(wake: Waker) -> Self {
        Self {
            wake,
            worker: None,
            pending: None,
        }
    }

    pub(super) fn deadline(&self) -> Option<Instant> {
        Some(self.pending.as_ref()?.deadline)
    }

    pub(super) fn cancel(&mut self) {
        self.pending = None;
    }

    pub(super) fn start(
        &mut self,
        current: impl Fn() -> bool + Send + Sync + 'static,
        read: impl FnOnce(&dyn Fn() -> bool) -> Option<Secret> + Send + 'static,
    ) {
        self.cancel();
        if self
            .worker
            .as_ref()
            .is_some_and(|worker| !worker.is_finished())
        {
            return;
        }
        let current = Arc::new(current);
        let deadline = Instant::now() + Duration::from_secs(5);
        let (send, result) = mpsc::channel();
        let wake = self.wake.clone();
        let permit = Arc::downgrade(&current);
        let worker = Builder::new().name("clipboard".into()).spawn(move || {
            let active =
                || Instant::now() < deadline && permit.upgrade().is_some_and(|current| current());
            if active()
                && let Some(text) = read(&active)
                && active()
            {
                let _ = send.send(text);
            }
            drop(send);
            if permit.strong_count() != 0 {
                wake.wake();
            }
        });
        if let Ok(worker) = worker {
            self.worker = Some(worker);
            self.pending = Some(Pending {
                current,
                deadline,
                result,
            });
        }
    }

    pub(super) fn take(&mut self, now: Instant) -> Option<Secret> {
        let pending = self.pending.as_ref()?;
        if now >= pending.deadline || !(pending.current)() {
            self.cancel();
            return None;
        }
        let result = pending.result.try_recv();
        if matches!(result, Err(mpsc::TryRecvError::Empty)) {
            return None;
        }
        self.cancel();
        result.ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::session::{HostState, Monitor};

    fn reader() -> Reader {
        Reader::new(Waker(Arc::new(|| {})))
    }

    #[test]
    fn a_stalled_read_can_be_retired_without_waiting_or_queueing_more_reads() {
        let mut reader = reader();
        let (started, wait) = mpsc::channel();
        let (release, blocked) = mpsc::channel();
        reader.start(
            || true,
            move |active| {
                started.send(()).unwrap();
                blocked.recv_timeout(Duration::from_secs(3)).unwrap();
                assert!(!active());
                Some(Secret::from("late"))
            },
        );
        wait.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(reader.take(Instant::now()).is_none());
        reader.start(|| true, |_| panic!("concurrent read"));
        assert!(reader.deadline().is_none());
        release.send(()).unwrap();
        reader.worker.take().unwrap().join().unwrap();
        assert!(reader.take(Instant::now()).is_none());
        reader.start(|| true, |_| Some(Secret::from("new")));
        reader.worker.take().unwrap().join().unwrap();
        assert_eq!(reader.take(Instant::now()), Some(Secret::from("new")));
        assert!(reader.take(Instant::now()).is_none());
    }

    #[test]
    fn completed_results_expire_and_do_not_cross_a_fast_unlock() {
        for lock in [false, true] {
            let (monitor, mut source) = Monitor::from_host(HostState::Active);
            let gate = monitor.gate();
            let generation = gate.generation().unwrap();
            let mut reader = reader();
            reader.start(
                move || gate.generation() == Some(generation),
                |_| Some(Secret::from("old")),
            );
            reader.worker.take().unwrap().join().unwrap();
            let now = if lock {
                source.notify(HostState::Blocked);
                source.notify(HostState::Active);
                assert!(monitor.take());
                Instant::now()
            } else {
                reader.deadline().unwrap()
            };
            assert!(reader.take(now).is_none());
            assert!(reader.deadline().is_none());
        }
    }
}
