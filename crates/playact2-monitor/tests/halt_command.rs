use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use playact2::*;
use playact2_monitor::*;
use serde_json::json;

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

fn drain_control(
    rx: &mut tokio::sync::broadcast::Receiver<ControlNotification>,
) -> Vec<ControlNotification> {
    std::iter::from_fn(|| rx.try_recv().ok()).collect()
}

#[test]
fn queued_halt_tree_resets_running_tree_and_reports_result() {
    let monitor = Monitor::new();
    let halts = Arc::new(AtomicUsize::new(0));
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(
            node(RunningNode {
                halts: Arc::clone(&halts),
            })
            .named("root"),
        )
        .unwrap();
    monitor.set_tree_snapshot(tree.tree_snapshot());
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    let mut rx = monitor.subscribe_control();

    monitor.queue_halt(Some("h1".into()), None);
    monitor.apply_pending_commands(&mut tree);
    assert_eq!(tree.state(tree.root_id()), NodeState::Idle);
    assert_eq!(halts.load(Ordering::SeqCst), 1);
    assert_eq!(
        monitor.tree_snapshot().unwrap().nodes[0].state,
        MonitorNodeState::Idle
    );
    let notes = drain_control(&mut rx);
    assert!(notes.iter().any(|note| matches!(
        note,
        ControlNotification::CommandResult(result)
            if result.request_id.as_deref() == Some("h1") && result.key == "*" && result.ok
    )));
}

#[test]
fn queued_halt_node_resets_selected_node_and_rejects_unknown_id() {
    let monitor = Monitor::new();
    let halts = Arc::new(AtomicUsize::new(0));
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(
            seq().named("root").child(
                node(RunningNode {
                    halts: Arc::clone(&halts),
                })
                .named("worker"),
            ),
        )
        .unwrap();
    monitor.set_tree_snapshot(tree.tree_snapshot());
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    let root = tree.root_id();
    let worker = tree.node_id("root/worker").unwrap();
    let mut rx = monitor.subscribe_control();

    monitor.queue_halt(Some("h2".into()), Some(worker.raw()));
    monitor.apply_pending_commands(&mut tree);
    assert_eq!(tree.state(worker), NodeState::Idle);
    assert_eq!(tree.state(root), NodeState::Running);
    assert_eq!(halts.load(Ordering::SeqCst), 1);
    let snapshot = monitor.tree_snapshot().unwrap();
    assert_eq!(
        snapshot
            .nodes
            .iter()
            .find(|node| node.id == worker.raw())
            .unwrap()
            .state,
        MonitorNodeState::Idle
    );
    assert_eq!(
        snapshot
            .nodes
            .iter()
            .find(|node| node.id == root.raw())
            .unwrap()
            .state,
        MonitorNodeState::Running
    );
    let notes = drain_control(&mut rx);
    assert!(notes.iter().any(|note| matches!(
        note,
        ControlNotification::CommandResult(result)
            if result.request_id.as_deref() == Some("h2")
                && result.key == worker.raw().to_string()
                && result.ok
    )));

    monitor.queue_halt(Some("h3".into()), Some(99));
    monitor.apply_pending_commands(&mut tree);
    let notes = drain_control(&mut rx);
    assert!(notes.iter().any(|note| matches!(
        note,
        ControlNotification::CommandResult(result)
            if result.request_id.as_deref() == Some("h3")
                && !result.ok
                && result.error.as_deref().is_some_and(|err| err.contains("99"))
    )));
}

#[test]
fn halt_message_wire_format_and_schema() {
    let halt = ClientMessageV2::Halt {
        request_id: None,
        node: None,
    };
    assert_eq!(
        serde_json::to_value(&halt).unwrap(),
        json!({"type": "halt"})
    );
    let node_halt = ClientMessageV2::Halt {
        request_id: Some("r1".into()),
        node: Some(3),
    };
    let value = serde_json::to_value(&node_halt).unwrap();
    assert_eq!(
        value,
        json!({"type": "halt", "request_id": "r1", "node": 3})
    );
    let back: ClientMessageV2 = serde_json::from_value(value).unwrap();
    assert_eq!(back, node_halt);
    let schema = protocol_schema_v2().to_string();
    assert!(schema.contains("halt"), "{schema}");
}
