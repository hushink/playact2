use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use playact2::{
    AsyncActionNode, AsyncNodeAdapter, Node, NodeContext, NodeError, NodeKind, NodeState, Status,
    TreeBuilder, node,
};

#[derive(Clone)]
struct Shared {
    starts: Arc<AtomicUsize>,
    polls: Arc<AtomicUsize>,
    cancels: Arc<AtomicUsize>,
    poll_status: Arc<Mutex<Status>>,
    start_error: Arc<Mutex<Option<&'static str>>>,
    poll_error: Arc<Mutex<Option<&'static str>>>,
    cancel_error: Arc<Mutex<Option<&'static str>>>,
}

impl Shared {
    fn new(status: Status) -> Self {
        Self {
            starts: Arc::new(AtomicUsize::new(0)),
            polls: Arc::new(AtomicUsize::new(0)),
            cancels: Arc::new(AtomicUsize::new(0)),
            poll_status: Arc::new(Mutex::new(status)),
            start_error: Arc::new(Mutex::new(None)),
            poll_error: Arc::new(Mutex::new(None)),
            cancel_error: Arc::new(Mutex::new(None)),
        }
    }

    fn counts(&self) -> (usize, usize, usize) {
        (
            self.starts.load(Ordering::SeqCst),
            self.polls.load(Ordering::SeqCst),
            self.cancels.load(Ordering::SeqCst),
        )
    }

    fn set_status(&self, status: Status) {
        *self.poll_status.lock().unwrap() = status;
    }
}

struct MockAsync {
    shared: Shared,
}

impl AsyncActionNode for MockAsync {
    fn start(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.shared.starts.fetch_add(1, Ordering::SeqCst);
        if let Some(message) = *self.shared.start_error.lock().unwrap() {
            return Err(NodeError::new(message));
        }
        Ok(())
    }

    fn poll(&mut self, _ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        self.shared.polls.fetch_add(1, Ordering::SeqCst);
        if let Some(message) = *self.shared.poll_error.lock().unwrap() {
            return Err(NodeError::new(message));
        }
        Ok(*self.shared.poll_status.lock().unwrap())
    }

    fn cancel(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.shared.cancels.fetch_add(1, Ordering::SeqCst);
        if let Some(message) = *self.shared.cancel_error.lock().unwrap() {
            return Err(NodeError::new(message));
        }
        Ok(())
    }
}

fn build_tree(shared: &Shared) -> playact2::Tree {
    let adapter = AsyncNodeAdapter::new(MockAsync {
        shared: shared.clone(),
    });
    assert_eq!(adapter.kind(), NodeKind::Action);
    TreeBuilder::new().build(node(adapter)).unwrap()
}

#[test]
fn adapter_starts_once_polls_until_completed_and_restarts_next_activation() {
    let shared = Shared::new(Status::Running);
    let mut tree = build_tree(&shared);

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(shared.counts(), (1, 1, 0));
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(shared.counts(), (1, 2, 0));

    shared.set_status(Status::Success);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(shared.counts(), (1, 3, 0));

    // Ticking again after completion starts a new activation and calls start again.
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(shared.counts(), (2, 4, 0));
}

#[test]
fn adapter_resets_started_state_for_failure_and_skipped_results() {
    for (status, expected) in [
        (Status::Failure, NodeState::Failure),
        (Status::Skipped, NodeState::Skipped),
    ] {
        let shared = Shared::new(status);
        let mut tree = build_tree(&shared);
        assert_eq!(tree.tick_once().unwrap(), expected);
        assert_eq!(shared.counts(), (1, 1, 0));
        assert_eq!(tree.tick_once().unwrap(), expected);
        assert_eq!(shared.counts(), (2, 2, 0));
    }
}

#[test]
fn adapter_halt_cancels_and_resets_for_next_activation() {
    let shared = Shared::new(Status::Running);
    let mut tree = build_tree(&shared);

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(shared.counts(), (1, 1, 0));

    tree.halt().unwrap();
    assert_eq!(shared.counts(), (1, 1, 1));

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(shared.counts(), (2, 2, 1));
}

#[test]
fn adapter_halt_cancel_error_resets_state_and_allows_restart() {
    let shared = Shared::new(Status::Running);
    let mut tree = build_tree(&shared);
    let root = tree.root_id();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    *shared.cancel_error.lock().unwrap() = Some("cancel boom");
    let err = tree.halt().unwrap_err();
    assert!(err.to_string().contains("cancel boom"), "{err}");
    assert_eq!(tree.state(root), NodeState::Idle);

    *shared.cancel_error.lock().unwrap() = None;
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(shared.counts(), (2, 2, 1));
}

#[test]
fn adapter_start_error_is_retried_on_next_tick() {
    let shared = Shared::new(Status::Running);
    *shared.start_error.lock().unwrap() = Some("start boom");
    let mut tree = build_tree(&shared);

    let err = tree.tick_once().unwrap_err();
    assert!(err.to_string().contains("start boom"), "{err}");
    assert_eq!(shared.counts(), (1, 0, 0));

    *shared.start_error.lock().unwrap() = None;
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(shared.counts(), (2, 1, 0));
}

#[test]
fn adapter_poll_error_resets_started_state_for_new_activation() {
    let shared = Shared::new(Status::Running);
    *shared.poll_error.lock().unwrap() = Some("poll boom");
    let mut tree = build_tree(&shared);

    let err = tree.tick_once().unwrap_err();
    assert!(err.to_string().contains("poll boom"), "{err}");
    assert_eq!(shared.counts(), (1, 1, 0));

    *shared.poll_error.lock().unwrap() = None;
    shared.set_status(Status::Success);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(shared.counts(), (2, 2, 0));
}
