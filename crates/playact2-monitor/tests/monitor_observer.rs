use playact2::*;
use playact2_monitor::*;

struct WriterNode {
    value: Input<u32>,
    out: Output<u32>,
}

impl Node for WriterNode {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let value = self.value.get(ctx)?;
        self.out.set(ctx, value + 1)?;
        Ok(Status::Success)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

#[test]
fn monitor_mirrors_tree_and_blackboard_and_broadcasts_events() {
    let monitor = Monitor::new();
    assert!(monitor.tree_snapshot().is_none());
    assert!(monitor.blackboard_snapshot().entries.is_empty());

    let mut rx = monitor.subscribe();

    let writer = WriterNode {
        value: Input::new(Key::new("value")),
        out: Output::new(Key::new("out")),
    };
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(node(writer).named("writer"))
        .unwrap();
    tree.blackboard_mut()
        .set(&Key::<u32>::new("value"), 1)
        .unwrap();
    tree.blackboard_mut()
        .set(&Key::<String>::new("temp"), "to-remove".to_string())
        .unwrap();

    monitor.set_tree_snapshot(tree.tree_snapshot());
    monitor.set_blackboard_snapshot(tree.blackboard_snapshot());

    let tree_before = monitor.tree_snapshot().unwrap();
    assert_eq!(tree_before.nodes[0].state, MonitorNodeState::Idle);
    assert!(
        monitor
            .blackboard_snapshot()
            .entries
            .iter()
            .any(|e| e.key == "value")
    );

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);

    let tree_after = monitor.tree_snapshot().unwrap();
    assert_eq!(tree_after.nodes[0].state, MonitorNodeState::Success);
    let bb = monitor.blackboard_snapshot();
    let out = bb.entries.iter().find(|e| e.key == "out").unwrap();
    assert_eq!(out.value.value, Some(serde_json::json!(2)));

    // Simulate a blackboard removal event (core port writes only produce Written events)
    let mut extra_observer = monitor.observer();
    extra_observer.on_event(&ObserverEvent::BlackboardChanged(
        BlackboardChange::removed("temp"),
    ));
    assert!(
        monitor
            .blackboard_snapshot()
            .entries
            .iter()
            .all(|e| e.key != "temp")
    );

    // The broadcast channel receives events
    let mut events = Vec::new();
    while let Ok(event) = rx.try_recv() {
        events.push(MonitorEvent::from(event));
    }
    assert!(events.contains(&MonitorEvent::TreeTickStarted { sequence: 1 }));
    assert!(events.contains(&MonitorEvent::NodeStateChanged {
        node: 0,
        old: MonitorNodeState::Idle,
        new: MonitorNodeState::Success,
        tick_seq: 1,
    }));
    assert!(events.contains(&MonitorEvent::TreeTickFinished {
        sequence: 1,
        root_state: MonitorNodeState::Success,
    }));
    assert!(events.iter().any(|e| matches!(
        e,
        MonitorEvent::BlackboardChanged {
            key,
            change: MonitorBlackboardChange::Written { value }
        } if key == "out" && value.value == Some(serde_json::json!(2))
    )));
    assert!(events.iter().any(|e| matches!(
        e,
        MonitorEvent::BlackboardChanged {
            key,
            change: MonitorBlackboardChange::Removed
        } if key == "temp"
    )));
}

#[test]
fn monitor_observer_updates_tree_states_only_after_snapshot_is_set() {
    let monitor = Monitor::new();
    let mut observer = monitor.observer();
    // Without a snapshot set, events do not panic and produce no state
    observer.on_event(&ObserverEvent::NodeStateChanged(NodeStateChange {
        node: NodeId::new(0),
        old: NodeState::Idle,
        new: NodeState::Running,
        tick_seq: 1,
    }));
    assert!(monitor.tree_snapshot().is_none());

    monitor.set_tree_snapshot(TreeSnapshot {
        root: NodeId::new(0),
        nodes: vec![NodeSnapshot {
            id: NodeId::new(0),
            name: "root".into(),
            full_path: "root".into(),
            kind: NodeKind::Action,
            state: NodeState::Idle,
            children: vec![],
        }],
    });
    observer.on_event(&ObserverEvent::NodeStateChanged(NodeStateChange {
        node: NodeId::new(0),
        old: NodeState::Idle,
        new: NodeState::Running,
        tick_seq: 2,
    }));
    assert_eq!(
        monitor.tree_snapshot().unwrap().nodes[0].state,
        MonitorNodeState::Running
    );
}
