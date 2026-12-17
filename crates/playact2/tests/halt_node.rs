use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use playact2::{
    Node, NodeContext, NodeError, NodeId, NodeKind, NodeState, Observer, ObserverEvent, Status,
    TreeBuilder, node, seq,
};

struct RunningNode {
    halts: Arc<AtomicUsize>,
}

impl Node for RunningNode {
    fn tick(&mut self, _ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        Ok(Status::Running)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.halts.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

struct StateCapture(Arc<Mutex<Vec<(NodeId, NodeState, NodeState)>>>);

impl Observer for StateCapture {
    fn on_event(&mut self, event: &ObserverEvent) {
        if let ObserverEvent::NodeStateChanged(change) = event {
            self.0
                .lock()
                .unwrap()
                .push((change.node, change.old, change.new));
        }
    }
}

#[test]
fn halt_node_halts_running_node_and_emits_state_transition() {
    let halts = Arc::new(AtomicUsize::new(0));
    let events = Arc::new(Mutex::new(Vec::new()));
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(StateCapture(Arc::clone(&events))))
        .build(
            seq().named("root").child(
                node(RunningNode {
                    halts: Arc::clone(&halts),
                })
                .named("worker"),
            ),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    let root = tree.root_id();
    let worker = tree.node_id("root/worker").unwrap();
    events.lock().unwrap().clear();

    tree.halt_node(worker).unwrap();
    assert_eq!(tree.state(worker), NodeState::Idle);
    assert_eq!(tree.state(root), NodeState::Running);
    assert_eq!(halts.load(Ordering::SeqCst), 1);
    assert_eq!(
        *events.lock().unwrap(),
        vec![(worker, NodeState::Running, NodeState::Idle)]
    );

    tree.halt_node(worker).unwrap();
    assert_eq!(halts.load(Ordering::SeqCst), 1);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(tree.state(worker), NodeState::Running);
}

#[test]
fn halt_node_halts_control_subtree_and_rejects_unknown_id() {
    let halts = Arc::new(AtomicUsize::new(0));
    let mut tree = TreeBuilder::new()
        .build(
            seq().named("root").child(
                seq().named("mid").child(
                    node(RunningNode {
                        halts: Arc::clone(&halts),
                    })
                    .named("worker"),
                ),
            ),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    let root = tree.root_id();
    let mid = tree.node_id("root/mid").unwrap();
    let worker = tree.node_id("root/mid/worker").unwrap();

    tree.halt_node(mid).unwrap();
    assert_eq!(tree.state(mid), NodeState::Idle);
    assert_eq!(tree.state(worker), NodeState::Idle);
    assert_eq!(tree.state(root), NodeState::Running);
    assert_eq!(halts.load(Ordering::SeqCst), 1);

    let err = tree.halt_node(NodeId::new(99)).unwrap_err();
    assert!(err.to_string().contains("99"), "{err}");
}
