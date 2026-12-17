use std::sync::Arc;
use std::time::Duration;

use playact2::*;
use playact2_monitor::*;
use serde_json::json;

struct SlowNode {
    clock: ManualClock,
    duration: Duration,
}

impl Node for SlowNode {
    fn tick(&mut self, _ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        self.clock.advance(self.duration);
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
fn audit_recording_captures_metadata_timestamps_commands_and_replays() {
    let clock = ManualClock::new();
    let monitor = Monitor::with_clock(Arc::new(clock.clone()));
    let mut tree = TreeBuilder::new()
        .with_clock(Box::new(clock.clone()))
        .with_observer(Box::new(monitor.observer()))
        .build(
            seq()
                .named("root")
                .child(
                    node(SlowNode {
                        clock: clock.clone(),
                        duration: Duration::from_millis(4),
                    })
                    .named("slow"),
                )
                .child(always_success().named("done")),
        )
        .unwrap();
    tree.blackboard_mut()
        .set(&Key::<i32>::new("initial"), 7)
        .unwrap();
    monitor.set_tree_snapshot(tree.tree_snapshot());
    monitor.set_blackboard_snapshot(tree.blackboard_snapshot());

    monitor.start_recording();
    monitor.pause();
    monitor.resume();
    clock.advance(Duration::from_millis(3));
    tree.tick_once().unwrap();
    monitor.queue_blackboard_edit(Some("r1".into()), "initial", json!(9), Some("i32".into()));
    monitor.apply_pending_commands(&mut tree);
    monitor.stop_recording();

    let recording = monitor.audit_recording();
    let initial_tree = recording.initial_tree.as_ref().expect("initial tree");
    assert_eq!(initial_tree.nodes.len(), 3);
    let initial_bb = recording
        .initial_blackboard
        .as_ref()
        .expect("initial blackboard");
    assert!(
        initial_bb
            .entries
            .iter()
            .any(|entry| entry.key == "initial" && entry.value.value == Some(json!(7)))
    );

    assert_eq!(recording.events.len(), monitor.recorded_events().len());
    let first = &recording.events[0];
    assert_eq!(first.elapsed_us, 3_000);
    assert!(matches!(
        first.event,
        MonitorEvent::TreeTickStarted { sequence: 1 }
    ));
    let finished = recording
        .events
        .iter()
        .find(|record| matches!(record.event, MonitorEvent::TreeTickFinished { .. }))
        .expect("tick finished record");
    assert_eq!(finished.elapsed_us, 7_000);
    assert_eq!(finished.tick_duration_us, Some(4_000));

    let commands = monitor.recorded_commands();
    assert!(
        commands
            .iter()
            .any(|command| matches!(command.action, ControlAuditAction::Pause))
    );
    assert!(
        commands
            .iter()
            .any(|command| matches!(command.action, ControlAuditAction::Resume))
    );
    assert!(commands.iter().any(|command| matches!(
        command.action,
        ControlAuditAction::SetBlackboard { ref key, .. } if key == "initial"
    )));
    assert!(
        commands
            .iter()
            .any(|command| matches!(command.action, ControlAuditAction::StopRecording))
    );

    let json = recording.to_json().unwrap();
    let loaded = AuditRecording::from_json(&json).unwrap();
    assert_eq!(loaded, recording);

    let mut replay = monitor.replay_audit_recording();
    let state = replay.finish();
    assert_eq!(state.tree.as_ref().map(|tree| tree.nodes.len()), Some(3));
    assert_eq!(state.root_state, Some(MonitorNodeState::Success));
    assert_eq!(state.tick_sequence, 1);
    assert_eq!(state.elapsed_us, 7_000);
    assert_eq!(state.tick_duration_us, Some(4_000));
    assert_eq!(
        state
            .blackboard
            .get("initial")
            .and_then(|value| value.value.as_ref()),
        Some(&json!(9))
    );
    assert_eq!(state.events_applied, recording.events.len());
    assert_eq!(state.commands, recording.commands);
}

#[test]
fn audit_replay_restores_initial_tree_and_blackboard_without_events() {
    let monitor = Monitor::new();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(seq().named("root").child(always_success().named("child")))
        .unwrap();
    tree.blackboard_mut()
        .set(&Key::<String>::new("existing"), "yes".into())
        .unwrap();
    monitor.set_tree_snapshot(tree.tree_snapshot());
    monitor.set_blackboard_snapshot(tree.blackboard_snapshot());
    monitor.start_recording();

    let recording = monitor.audit_recording();
    assert!(recording.events.is_empty());
    let mut replay = AuditReplay::new(recording.clone());
    let state = replay.finish();
    assert_eq!(state.tree, recording.initial_tree);
    assert_eq!(state.nodes.get(&0), Some(&MonitorNodeState::Idle));
    assert_eq!(state.nodes.get(&1), Some(&MonitorNodeState::Idle));
    assert_eq!(
        state
            .blackboard
            .get("existing")
            .and_then(|value| value.value.as_ref()),
        Some(&json!("yes"))
    );
    assert_eq!(state.events_applied, 0);

    let path = std::env::temp_dir().join(format!(
        "playact2-audit-recording-{}.json",
        std::process::id()
    ));
    recording.to_json_file(&path).unwrap();
    let loaded = AuditRecording::from_json_file(&path).unwrap();
    assert_eq!(loaded, recording);
    let _ = std::fs::remove_file(&path);
}
