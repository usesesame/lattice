use super::{AccessRequest, App, Event, access_request};
use accesskit::{ActionHandler, ActionRequest, ActivationHandler, DeactivationHandler, TreeUpdate};
use rustix::fd::{AsFd, BorrowedFd, OwnedFd};
use rustix::pipe::{PipeFlags, pipe_with};
use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, MutexGuard};

pub(crate) const MAX_QUEUED: usize = 256;

#[derive(Default)]
struct Inbox {
    requests: VecDeque<AccessRequest>,
    full: bool,
    dropped: usize,
}

pub(crate) struct Shared {
    inbox: Mutex<Inbox>,
    wake: OwnedFd,
}

impl Shared {
    fn new(wake: OwnedFd) -> Shared {
        Shared {
            inbox: Mutex::new(Inbox::default()),
            wake,
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inbox> {
        self.inbox.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn ring(&self) {
        let _ = rustix::io::write(&self.wake, &[1]);
    }

    pub(crate) fn request(&self, request: ActionRequest) {
        let Some(request) = access_request(request) else {
            return;
        };
        let mut inbox = self.lock();
        if inbox.requests.len() >= MAX_QUEUED {
            inbox.dropped += 1;
            return;
        }
        inbox.requests.push_back(request);
        drop(inbox);
        self.ring();
    }

    fn activate(&self) {
        self.lock().full = true;
        self.ring();
    }

    fn deactivate(&self) {
        self.lock().full = false;
    }

    fn take(&self, events: &mut Vec<Event>) -> usize {
        let mut inbox = self.lock();
        events.extend(inbox.requests.drain(..).map(Event::Access));
        std::mem::take(&mut inbox.dropped)
    }

    fn take_full(&self) -> bool {
        std::mem::take(&mut self.lock().full)
    }
}

struct Activation(Arc<Shared>);

impl ActivationHandler for Activation {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        self.0.activate();
        None
    }
}

struct Actions(Arc<Shared>);

impl ActionHandler for Actions {
    fn do_action(&mut self, request: ActionRequest) {
        self.0.request(request);
    }
}

struct Deactivation(Arc<Shared>);

impl DeactivationHandler for Deactivation {
    fn deactivate_accessibility(&mut self) {
        self.0.deactivate();
    }
}

pub(crate) struct Access {
    adapter: Option<accesskit_unix::Adapter>,
    shared: Arc<Shared>,
    read: OwnedFd,
    title: String,
}

fn wake_pipe() -> Option<(OwnedFd, Arc<Shared>)> {
    match pipe_with(PipeFlags::CLOEXEC | PipeFlags::NONBLOCK) {
        Ok((read, write)) => Some((read, Arc::new(Shared::new(write)))),
        Err(e) => {
            eprintln!("lattice: no pipe for screen reader requests, so accessibility is off: {e}");
            None
        }
    }
}

impl Access {
    pub(crate) fn new(title: &str) -> Option<Access> {
        let (read, shared) = wake_pipe()?;
        let adapter = accesskit_unix::Adapter::new(
            Activation(shared.clone()),
            Actions(shared.clone()),
            Deactivation(shared.clone()),
        );
        Some(Access {
            adapter: Some(adapter),
            shared,
            read,
            title: title.to_string(),
        })
    }

    pub(crate) fn fd(&self) -> BorrowedFd<'_> {
        self.read.as_fd()
    }

    pub(crate) fn drain(&mut self, events: &mut Vec<Event>) {
        let mut buf = [0u8; 64];
        while matches!(rustix::io::read(&self.read, &mut buf), Ok(n) if n > 0) {}
        let dropped = self.shared.take(events);
        if dropped > 0 {
            eprintln!("lattice: dropped {dropped} screen reader requests over the queue limit");
        }
    }

    fn guarded(&mut self, f: impl FnOnce(&mut accesskit_unix::Adapter)) {
        let Some(adapter) = self.adapter.as_mut() else {
            return;
        };
        if catch_unwind(AssertUnwindSafe(|| f(adapter))).is_err() {
            eprintln!("lattice: the screen reader adapter failed, so accessibility is off");
            if let Some(a) = self.adapter.take() {
                std::mem::forget(a);
            }
        }
    }

    pub(crate) fn window_focus(&mut self, focused: bool) {
        self.guarded(|a| a.update_window_focus_state(focused));
    }

    pub(crate) fn sync(&mut self, app: &mut dyn App) {
        if self.adapter.is_none() {
            return;
        }
        let shared = self.shared.clone();
        let title = self.title.clone();
        self.guarded(|a| {
            a.update_if_active(tree_factory(&shared, |full| {
                app.accessibility(&title, full)
            }))
        });
    }
}

fn tree_factory<'a>(
    shared: &'a Shared,
    build: impl FnOnce(bool) -> TreeUpdate + 'a,
) -> impl FnOnce() -> TreeUpdate + 'a {
    move || build(shared.take_full())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::AccessAction;
    use accesskit::{Action, ActionData, NodeId, TreeId};

    fn shared() -> (OwnedFd, Arc<Shared>) {
        wake_pipe().expect("pipe")
    }

    fn click(node: u64) -> ActionRequest {
        ActionRequest {
            action: Action::Click,
            target_tree: TreeId::ROOT,
            target_node: NodeId(node),
            data: None,
        }
    }

    #[test]
    fn a_flood_of_requests_is_capped_and_counted() {
        let (read, s) = shared();
        for i in 0..(MAX_QUEUED as u64 + 40) {
            s.request(click(i));
        }
        let mut events = Vec::new();
        assert_eq!(s.take(&mut events), 40);
        assert_eq!(events.len(), MAX_QUEUED);
        assert!(matches!(
            &events[0],
            Event::Access(AccessRequest {
                target: 0,
                action: AccessAction::Click
            })
        ));
        let mut buf = [0u8; 8];
        assert!(rustix::io::read(&read, &mut buf).is_ok_and(|n| n > 0));
        assert_eq!(s.take(&mut events), 0);
        assert_eq!(events.len(), MAX_QUEUED);
    }

    #[test]
    fn requests_that_do_not_convert_are_not_queued() {
        let (_read, s) = shared();
        s.request(ActionRequest {
            action: Action::Click,
            target_tree: TreeId::ROOT,
            target_node: NodeId(3),
            data: Some(ActionData::NumericValue(1.0)),
        });
        s.request(ActionRequest {
            action: Action::Increment,
            target_tree: TreeId::ROOT,
            target_node: NodeId(3),
            data: Some(ActionData::NumericValue(2.)),
        });
        let mut events = Vec::new();
        s.take(&mut events);
        assert!(events.is_empty());
    }

    #[test]
    fn the_full_tree_flag_is_read_when_the_tree_is_built() {
        let (_read, s) = shared();
        let factory = tree_factory(&s, |full| TreeUpdate {
            nodes: Vec::new(),
            tree: full.then_some(accesskit::TreeInfo {
                root: NodeId(0),
                toolkit_name: None,
                toolkit_version: None,
            }),
            tree_id: TreeId::ROOT,
            focus: NodeId(0),
        });
        Activation(s.clone()).request_initial_tree();
        assert!(factory().tree.is_some());
        assert!(!s.take_full());
    }

    #[test]
    fn activation_asks_for_a_full_tree_once() {
        let (_read, s) = shared();
        assert!(!s.take_full());
        Activation(s.clone()).request_initial_tree();
        assert!(s.take_full());
        assert!(!s.take_full());
        Activation(s.clone()).request_initial_tree();
        Deactivation(s.clone()).deactivate_accessibility();
        assert!(!s.take_full());
    }

    #[test]
    fn a_full_wake_pipe_never_blocks_a_request() {
        let (_read, s) = shared();
        for _ in 0..200_000 {
            s.ring();
        }
        s.request(click(1));
        let mut events = Vec::new();
        s.take(&mut events);
        assert_eq!(events.len(), 1);
    }
}
