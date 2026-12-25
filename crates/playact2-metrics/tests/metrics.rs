use std::time::{Duration, Instant};

use playact2::{
    BlackboardChange, EventMeta, NodeErrorEvent, NodeId, NodeKind, NodeMetadataSnapshot, NodeState,
    NodeStateChange, Observer, ObserverEvent, TreeBuilder, TreeMetadataSnapshot, ValueView,
    always_success, seq,
};
use playact2_metrics::{MetricsObserver, MetricsSnapshot, NodeErrorKey, NodeTransitionKey};

fn sample_metadata() -> TreeMetadataSnapshot {
    TreeMetadataSnapshot {
        tree_id: Some("Main".to_string()),
        root: NodeId::new(0),
        nodes: vec![
            NodeMetadataSnapshot {
                id: NodeId::new(0),
                name: "root".to_string(),
                full_path: "root".to_string(),
                kind: NodeKind::Control,
                registration_name: Some("Sequence".to_string()),
                ports: Vec::new(),
                children: vec![NodeId::new(1)],
            },
            NodeMetadataSnapshot {
                id: NodeId::new(1),
                name: "leaf".to_string(),
                full_path: "root/leaf".to_string(),
                kind: NodeKind::Action,
                registration_name: Some("Move".to_string()),
                ports: Vec::new(),
                children: Vec::new(),
            },
        ],
    }
}

fn meta(tick_duration: Option<Duration>) -> EventMeta {
    EventMeta {
        timestamp: Instant::now(),
        elapsed: Duration::from_millis(10),
        tick_duration,
    }
}

#[test]
fn observer_records_ticks_durations_root_states_transitions_errors_and_blackboard_changes() {
    let mut observer = MetricsObserver::new();
    let handle = observer.clone();
    observer.on_tree_structure(&sample_metadata());

    let tick_meta = meta(Some(Duration::from_millis(2)));
    observer.on_event_with_meta(&ObserverEvent::TreeTickStarted { sequence: 1 }, &meta(None));
    observer.on_event_with_meta(
        &ObserverEvent::NodeStateChanged(NodeStateChange {
            node: NodeId::new(1),
            old: NodeState::Idle,
            new: NodeState::Running,
            tick_seq: 1,
        }),
        &tick_meta,
    );
    observer.on_event_with_meta(
        &ObserverEvent::NodeStateChanged(NodeStateChange {
            node: NodeId::new(0),
            old: NodeState::Idle,
            new: NodeState::Success,
            tick_seq: 1,
        }),
        &tick_meta,
    );
    observer.on_event_with_meta(
        &ObserverEvent::TreeTickFinished {
            sequence: 1,
            root_state: NodeState::Success,
        },
        &tick_meta,
    );
    observer.on_event(&ObserverEvent::NodeError(NodeErrorEvent {
        node: NodeId::new(1),
        message: "boom".to_string(),
    }));
    observer.on_event(&ObserverEvent::BlackboardChanged(
        BlackboardChange::written("score", ValueView::new(1i32)),
    ));
    observer.on_event(&ObserverEvent::BlackboardChanged(
        BlackboardChange::removed("score"),
    ));

    let snapshot = handle.snapshot();
    assert_eq!(snapshot.ticks_started, 1);
    assert_eq!(snapshot.ticks_finished, 1);
    assert_eq!(snapshot.root_states.get("success"), Some(&1));
    assert_eq!(
        snapshot.node_transitions.get(&NodeTransitionKey {
            node: "root/leaf".to_string(),
            kind: "action".to_string(),
            from: "idle".to_string(),
            to: "running".to_string(),
        }),
        Some(&1)
    );
    assert_eq!(
        snapshot.node_transitions.get(&NodeTransitionKey {
            node: "root".to_string(),
            kind: "control".to_string(),
            from: "idle".to_string(),
            to: "success".to_string(),
        }),
        Some(&1)
    );
    assert_eq!(
        snapshot.node_errors.get(&NodeErrorKey {
            node: "root/leaf".to_string(),
            kind: "action".to_string(),
        }),
        Some(&1)
    );
    assert_eq!(snapshot.blackboard_changes.get("written"), Some(&1));
    assert_eq!(snapshot.blackboard_changes.get("removed"), Some(&1));
    assert_eq!(snapshot.tick_duration.count, 1);
    assert_eq!(snapshot.tick_duration.sum, Duration::from_millis(2));
    assert_eq!(snapshot.tick_duration.max, Duration::from_millis(2));
    assert_eq!(
        snapshot
            .tick_duration
            .buckets
            .iter()
            .find(|(bound, _)| *bound == 0.005)
            .map(|(_, count)| *count),
        Some(1)
    );
}

#[test]
fn attached_observer_records_real_tree_ticks_and_state_transitions() {
    let observer = MetricsObserver::new();
    let handle = observer.clone();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(observer))
        .build(seq().named("root").child(always_success().named("leaf")))
        .unwrap();
    tree.tick_once().unwrap();

    let snapshot = handle.snapshot();
    assert_eq!(snapshot.ticks_started, 1);
    assert_eq!(snapshot.ticks_finished, 1);
    assert_eq!(snapshot.root_states.get("success"), Some(&1));
    assert_eq!(snapshot.tick_duration.count, 1);
    assert!(
        snapshot
            .node_transitions
            .keys()
            .any(|key| { key.node == "root" && key.kind == "control" && key.to == "success" })
    );
    assert!(
        snapshot
            .node_transitions
            .keys()
            .any(|key| { key.node == "root/leaf" && key.kind == "action" && key.to == "success" })
    );
}

#[test]
fn prometheus_rendering_escapes_labels_and_includes_histogram_and_errors() {
    let mut observer = MetricsObserver::new();
    let metadata = TreeMetadataSnapshot {
        tree_id: None,
        root: NodeId::new(0),
        nodes: vec![NodeMetadataSnapshot {
            id: NodeId::new(0),
            name: "root".to_string(),
            full_path: "root/\"quoted\"\\path\nline".to_string(),
            kind: NodeKind::Control,
            registration_name: None,
            ports: Vec::new(),
            children: Vec::new(),
        }],
    };
    observer.on_tree_structure(&metadata);

    let tick_meta = meta(Some(Duration::from_millis(2)));
    observer.on_event_with_meta(&ObserverEvent::TreeTickStarted { sequence: 1 }, &meta(None));
    observer.on_event_with_meta(
        &ObserverEvent::NodeStateChanged(NodeStateChange {
            node: NodeId::new(0),
            old: NodeState::Idle,
            new: NodeState::Running,
            tick_seq: 1,
        }),
        &tick_meta,
    );
    observer.on_event_with_meta(
        &ObserverEvent::TreeTickFinished {
            sequence: 1,
            root_state: NodeState::Success,
        },
        &tick_meta,
    );
    observer.on_event(&ObserverEvent::NodeError(NodeErrorEvent {
        node: NodeId::new(0),
        message: "boom".to_string(),
    }));
    observer.on_event(&ObserverEvent::BlackboardChanged(
        BlackboardChange::written("k", ValueView::new(1i32)),
    ));

    let text = observer.render_prometheus();
    for expected in [
        "# TYPE playact2_ticks_started_total counter",
        "playact2_ticks_started_total 1",
        "# TYPE playact2_ticks_finished_total counter",
        "playact2_ticks_finished_total 1",
        "playact2_root_state_total{state=\"success\"} 1",
        "# TYPE playact2_tick_duration_seconds histogram",
        "playact2_tick_duration_seconds_bucket{le=\"0.005\"} 1",
        "playact2_tick_duration_seconds_bucket{le=\"+Inf\"} 1",
        "playact2_tick_duration_seconds_sum 0.002",
        "playact2_tick_duration_seconds_count 1",
        "playact2_node_state_transitions_total{node=\"root/\\\"quoted\\\"\\\\path\\nline\",kind=\"control\",from=\"idle\",to=\"running\"} 1",
        "playact2_node_errors_total{node=\"root/\\\"quoted\\\"\\\\path\\nline\",kind=\"control\"} 1",
        "playact2_blackboard_changes_total{change=\"written\"} 1",
    ] {
        assert!(text.contains(expected), "missing {expected:?} in:\n{text}");
    }
}

#[test]
fn events_without_structure_metadata_use_node_id_and_reset_clears_everything() {
    let mut observer = MetricsObserver::new();
    observer.on_event(&ObserverEvent::NodeStateChanged(NodeStateChange {
        node: NodeId::new(7),
        old: NodeState::Idle,
        new: NodeState::Failure,
        tick_seq: 1,
    }));

    let snapshot = observer.snapshot();
    assert_eq!(
        snapshot.node_transitions.get(&NodeTransitionKey {
            node: "node-7".to_string(),
            kind: "unknown".to_string(),
            from: "idle".to_string(),
            to: "failure".to_string(),
        }),
        Some(&1)
    );

    observer.reset();
    let snapshot = observer.snapshot();
    assert_eq!(snapshot, MetricsSnapshot::default());
    assert!(
        observer
            .render_prometheus()
            .contains("playact2_ticks_started_total 0")
    );
}
