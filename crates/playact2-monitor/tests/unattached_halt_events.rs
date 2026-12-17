use playact2::*;
use playact2_monitor::*;

struct RunningNode;

impl Node for RunningNode {
    fn tick(&mut self, _ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        Ok(Status::Running)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

#[test]
fn unattached_monitor_broadcasts_state_events_for_halt() {
    let monitor = Monitor::new();
    let mut tree = TreeBuilder::new()
        .build(node(RunningNode).named("root"))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    monitor.set_tree_snapshot(tree.tree_snapshot());
    monitor.set_blackboard_snapshot(tree.blackboard_snapshot());

    let mut events = monitor.subscribe();
    monitor.queue_halt(Some("h1".into()), None);
    monitor.apply_pending_commands(&mut tree);

    let mut state_changes = Vec::new();
    while let Ok(event) = events.try_recv() {
        if let ObserverEvent::NodeStateChanged(change) = event {
            state_changes.push((change.node.raw(), change.old, change.new));
        }
    }
    assert_eq!(
        state_changes,
        vec![(0, NodeState::Running, NodeState::Idle)]
    );
    let snapshot = monitor.tree_snapshot().unwrap();
    assert_eq!(snapshot.nodes[0].state, MonitorNodeState::Idle);
}
