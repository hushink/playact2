use std::collections::BTreeMap;

use playact2::{AlwaysSuccess, NodeState, SetBlackboard, TreeBuilder, node, seq};
use playact2_monitor::{
    Monitor, MonitorBlackboardChange, MonitorEvent, MonitorNodeState, MonitorValue, Replay,
    ReplayNodeError, ReplayState,
};
use serde_json::json;

fn int_value(value: i64) -> MonitorValue {
    MonitorValue {
        type_name: "i64".into(),
        value: Some(json!(value)),
    }
}

fn sample_events() -> Vec<MonitorEvent> {
    vec![
        MonitorEvent::TreeTickStarted { sequence: 1 },
        MonitorEvent::NodeStateChanged {
            node: 0,
            old: MonitorNodeState::Idle,
            new: MonitorNodeState::Running,
            tick_seq: 1,
        },
        MonitorEvent::NodeStateChanged {
            node: 1,
            old: MonitorNodeState::Idle,
            new: MonitorNodeState::Running,
            tick_seq: 1,
        },
        MonitorEvent::BlackboardChanged {
            key: "x".into(),
            change: MonitorBlackboardChange::Written {
                value: int_value(1),
            },
        },
        MonitorEvent::NodeStateChanged {
            node: 1,
            old: MonitorNodeState::Running,
            new: MonitorNodeState::Success,
            tick_seq: 1,
        },
        MonitorEvent::BlackboardChanged {
            key: "y".into(),
            change: MonitorBlackboardChange::Written {
                value: MonitorValue {
                    type_name: "alloc::string::String".into(),
                    value: Some(json!("hi")),
                },
            },
        },
        MonitorEvent::BlackboardChanged {
            key: "x".into(),
            change: MonitorBlackboardChange::Removed,
        },
        MonitorEvent::NodeError {
            node: 1,
            message: "boom".into(),
        },
        MonitorEvent::TreeTickFinished {
            sequence: 1,
            root_state: MonitorNodeState::Success,
        },
    ]
}

#[test]
fn replay_applies_events_step_by_step_and_reconstructs_state() {
    let events = sample_events();
    let mut replay = Replay::new(events.clone());
    assert_eq!(replay.event_count(), events.len());
    assert_eq!(replay.events(), events.as_slice());
    assert_eq!(replay.cursor(), 0);
    assert_eq!(replay.state(), &ReplayState::default());
    assert_eq!(replay.current_event(), None);
    assert_eq!(replay.next_event(), Some(&events[0]));
    assert!(!replay.is_finished());

    assert_eq!(replay.step(), Some(&events[0]));
    assert_eq!(replay.cursor(), 1);
    assert_eq!(replay.state().tick_sequence, 1);
    assert_eq!(replay.state().root_state, None);
    assert_eq!(replay.state().events_applied, 1);
    assert_eq!(replay.current_event(), Some(&events[0]));
    assert_eq!(replay.next_event(), Some(&events[1]));

    for _ in 1..=3 {
        assert!(replay.step().is_some());
    }
    let state = replay.state();
    assert_eq!(state.nodes.get(&0), Some(&MonitorNodeState::Running));
    assert_eq!(state.nodes.get(&1), Some(&MonitorNodeState::Running));
    assert_eq!(state.blackboard.get("x"), Some(&int_value(1)));
    assert!(state.blackboard.get("y").is_none());
    assert!(state.errors.is_empty());

    assert!(replay.step().is_some());
    assert!(replay.step().is_some());
    assert_eq!(
        replay.state().nodes.get(&1),
        Some(&MonitorNodeState::Success)
    );
    assert_eq!(
        replay.state().blackboard.get("y").map(|v| &v.type_name),
        Some(&"alloc::string::String".to_string())
    );
    assert!(replay.state().blackboard.contains_key("x"));

    assert!(replay.step().is_some());
    assert!(!replay.state().blackboard.contains_key("x"));

    assert!(replay.step().is_some());
    assert_eq!(
        replay.state().errors,
        vec![ReplayNodeError {
            node: 1,
            message: "boom".into()
        }]
    );

    assert_eq!(replay.step(), Some(&events[8]));
    assert_eq!(replay.state().root_state, Some(MonitorNodeState::Success));
    assert_eq!(replay.state().tick_sequence, 1);
    assert_eq!(replay.state().events_applied, events.len());
    assert!(replay.is_finished());
    assert_eq!(replay.next_event(), None);
    assert_eq!(replay.step(), None);
    assert_eq!(replay.state().events_applied, events.len());

    let full = ReplayState::from_events(&events);
    assert_eq!(replay.state(), &full);
    assert_eq!(full, replay.state().clone());
}

#[test]
fn replay_seek_rewind_and_finish_keep_prefix_states_consistent() {
    let events = sample_events();
    let mut replay = Replay::from_slice(&events);

    assert!(replay.seek(4));
    assert_eq!(replay.cursor(), 4);
    assert_eq!(replay.state(), &ReplayState::from_events(&events[..4]));
    assert_eq!(replay.state().blackboard.get("x"), Some(&int_value(1)));

    let state_before = replay.state().clone();
    assert!(!replay.seek(events.len() + 1));
    assert_eq!(replay.cursor(), 4);
    assert_eq!(replay.state(), &state_before);

    assert!(replay.seek(0));
    assert_eq!(replay.state(), &ReplayState::default());
    assert_eq!(replay.cursor(), 0);

    replay.finish();
    assert_eq!(replay.cursor(), events.len());
    assert_eq!(replay.state(), &ReplayState::from_events(&events));
    assert!(replay.is_finished());

    replay.rewind();
    assert_eq!(replay.cursor(), 0);
    assert_eq!(replay.state(), &ReplayState::default());
    assert!(!replay.is_finished());
    assert_eq!(
        replay.state().nodes,
        BTreeMap::<u32, MonitorNodeState>::new()
    );
}

#[test]
fn monitor_recording_replays_to_live_tree_final_state() {
    let monitor = Monitor::new();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(
            seq()
                .child(node(AlwaysSuccess::new()))
                .child(node(SetBlackboard::new("result", "value"))),
        )
        .unwrap();
    monitor.set_tree_snapshot(tree.tree_snapshot());
    monitor.set_blackboard_snapshot(tree.blackboard_snapshot());

    monitor.start_recording();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    monitor.stop_recording();

    let events = monitor.recorded_events();
    assert!(events.len() >= 3, "recorded: {events:?}");
    let mut replay = monitor.replay_recording();
    assert_eq!(replay.event_count(), events.len());
    replay.finish();

    let state = replay.state();
    assert_eq!(state.root_state, Some(MonitorNodeState::Success));
    assert_eq!(
        state.blackboard.get("result"),
        Some(&MonitorValue::from_value_view(
            tree.blackboard().get_view("result").unwrap()
        ))
    );
    let snapshot = tree.tree_snapshot();
    for node_snapshot in &snapshot.nodes {
        assert_eq!(
            state.nodes.get(&node_snapshot.id.raw()),
            Some(&MonitorNodeState::from(node_snapshot.state)),
            "node {}",
            node_snapshot.full_path
        );
    }
    assert!(state.errors.is_empty());
    assert_eq!(state.events_applied, events.len());
}
