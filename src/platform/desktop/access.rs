use crate::platform::{AccessRequest, Waker, access_request};
use accesskit::{ActionHandler, ActionRequest, ActivationHandler, DeactivationHandler, TreeUpdate};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};
use winit::{event_loop::ActiveEventLoop, window::Window};

pub(super) const MAX_QUEUED: usize = 256;

#[derive(Default, PartialEq, Eq)]
enum State {
    #[default]
    Inactive,
    Initial,
    Ready,
    Suspended,
    Closed,
}

#[derive(Default)]
struct Inbox {
    state: State,
    root: Option<accesskit::NodeId>,
    requests: VecDeque<AccessRequest>,
}

#[derive(Clone)]
pub(super) struct Handlers {
    inbox: Arc<Mutex<Inbox>>,
    wake: Waker,
}

impl Handlers {
    pub fn new(wake: Waker) -> Self {
        Self {
            inbox: Default::default(),
            wake,
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inbox> {
        self.inbox.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn attach(&self, el: &ActiveEventLoop, window: &Window) -> accesskit_winit::Adapter {
        accesskit_winit::Adapter::with_direct_handlers(
            el,
            window,
            self.clone(),
            self.clone(),
            self.clone(),
        )
    }

    pub fn needs_tree(&self) -> bool {
        self.lock().state == State::Initial
    }

    pub fn suspend(&self) {
        let mut inbox = self.lock();
        inbox.requests.clear();
        if inbox.state == State::Ready {
            inbox.state = State::Suspended;
        }
    }

    pub fn retire(&self) -> Option<TreeUpdate> {
        let mut inbox = self.lock();
        inbox.requests.clear();
        let root = inbox.root.take()?;
        inbox.state = State::Initial;
        Some(TreeUpdate {
            nodes: vec![(root, accesskit::Node::new(accesskit::Role::Window))],
            tree: Some(accesskit::TreeInfo::new(root)),
            tree_id: accesskit::TreeId::ROOT,
            focus: root,
        })
    }

    pub fn pop(&self) -> Option<AccessRequest> {
        self.lock().requests.pop_front()
    }

    pub fn wake_if_pending(&self) {
        if !self.lock().requests.is_empty() {
            self.wake.wake();
        }
    }

    pub fn update(&self, build: impl FnOnce(bool) -> TreeUpdate) -> TreeUpdate {
        let full = self.needs_tree();
        let tree = build(full);
        let mut inbox = self.lock();
        if (full && inbox.state == State::Initial) || inbox.state == State::Suspended {
            inbox.state = State::Ready;
        }
        if inbox.state == State::Ready
            && let Some(info) = &tree.tree
        {
            inbox.root = Some(info.root);
        }
        tree
    }

    fn reset(&self, state: State) {
        let mut inbox = self.lock();
        if inbox.state != State::Closed {
            inbox.root = None;
            inbox.state = state;
            inbox.requests.clear();
        }
    }

    pub fn close(&self) {
        self.reset(State::Closed);
    }
}

impl ActivationHandler for Handlers {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        self.reset(State::Initial);
        if self.needs_tree() {
            self.wake.wake();
        }
        None
    }
}

impl ActionHandler for Handlers {
    fn do_action(&mut self, request: ActionRequest) {
        let Some(request) = access_request(request) else {
            return;
        };
        let mut inbox = self.lock();
        if inbox.state != State::Ready || inbox.requests.len() >= MAX_QUEUED {
            return;
        }
        inbox.requests.push_back(request);
        if inbox.requests.len() == 1 {
            drop(inbox);
            self.wake.wake();
        }
    }
}

impl DeactivationHandler for Handlers {
    fn deactivate_accessibility(&mut self) {
        self.reset(State::Inactive);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use accesskit::{Action, ActionData, NodeId, TreeId, TreeInfo};
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn handlers() -> (Handlers, Arc<AtomicUsize>) {
        let count = Arc::new(AtomicUsize::new(0));
        let wake = count.clone();
        (
            Handlers::new(Waker(Arc::new(move || {
                wake.fetch_add(1, Ordering::Relaxed);
            }))),
            count,
        )
    }

    fn tree(full: bool) -> TreeUpdate {
        TreeUpdate {
            nodes: vec![],
            tree: full.then(|| TreeInfo::new(NodeId(0))),
            tree_id: TreeId::ROOT,
            focus: NodeId(0),
        }
    }

    fn click(id: u64) -> ActionRequest {
        ActionRequest {
            action: Action::Click,
            target_tree: TreeId::ROOT,
            target_node: NodeId(id),
            data: None,
        }
    }

    #[test]
    fn activation_and_interrupted_frames_reject_stale_actions() {
        let (mut h, count) = handlers();
        h.do_action(click(1));
        assert!(h.pop().is_none());
        assert!(h.request_initial_tree().is_none());
        assert_eq!(count.load(Ordering::Relaxed), 1);
        h.suspend();
        h.do_action(click(2));
        assert!(h.pop().is_none());
        assert!(h.update(tree).tree.is_some());
        assert!(h.update(tree).tree.is_none());
        h.do_action(click(3));
        h.suspend();
        h.do_action(click(4));
        assert!(h.pop().is_none());
        assert!(h.update(tree).tree.is_none());
        h.do_action(click(5));
        assert_eq!(h.pop().unwrap().target, 5);
        h.do_action(click(6));
        h.deactivate_accessibility();
        assert!(h.pop().is_none());
        h.request_initial_tree();
        assert!(h.update(tree).tree.is_some());
        h.do_action(click(7));
        h.close();
        h.request_initial_tree();
        h.do_action(click(8));
        assert!(!h.needs_tree());
        assert!(h.pop().is_none());
    }

    #[test]
    fn retiring_a_hidden_window_drops_the_old_tree_before_another_frame() {
        let (mut h, _) = handlers();
        assert!(h.retire().is_none());
        h.request_initial_tree();
        h.update(tree);
        h.do_action(click(42));
        h.suspend();
        let empty = h.retire().unwrap();
        assert_eq!(empty.focus, NodeId(0));
        assert_eq!(empty.nodes.len(), 1);
        assert!(empty.nodes[0].1.children().is_empty());
        h.do_action(click(42));
        assert!(h.pop().is_none());
        assert!(h.retire().is_none());
        assert!(h.update(tree).tree.is_some());
        h.do_action(click(43));
        assert_eq!(h.pop().unwrap().target, 43);
        h.close();
        assert!(h.retire().is_none());
    }

    #[test]
    fn callbacks_bound_and_validate_requests_and_coalesce_wakes() {
        let (mut h, count) = handlers();
        h.request_initial_tree();
        h.update(tree);
        let mut producer = h.clone();
        std::thread::spawn(move || {
            producer.do_action(ActionRequest {
                data: Some(ActionData::Value("fictional".into())),
                ..click(1000)
            });
            producer.do_action(ActionRequest {
                action: Action::SetValue,
                data: Some(ActionData::Value(
                    "x".repeat(crate::platform::MAX_ACCESS_VALUE + 1).into(),
                )),
                ..click(1001)
            });
            for id in 0..MAX_QUEUED + 40 {
                producer.do_action(click(id as u64));
            }
        })
        .join()
        .unwrap();
        assert_eq!(count.load(Ordering::Relaxed), 2);
        for id in 0..MAX_QUEUED {
            assert_eq!(h.pop().unwrap().target, id as u64);
        }
        assert!(h.pop().is_none());
    }
}
