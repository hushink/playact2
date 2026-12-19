use std::fs;
use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use playact2::{
    Blackboard, Key, Node, NodeContext, NodeError, NodeKind, NodeState, ObserverEvent, Status,
    TreeBuilder, ValueView, always_success,
};
use playact2_monitor::*;
use serde_json::json;

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_replay_path(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "playact2_monitor_round2_{}_{}_{}",
        std::process::id(),
        tag,
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir.join("recording.json")
}

#[test]
fn value_type_and_breakpoint_condition_keys_are_bounded() {
    let monitor = Monitor::new();
    let huge = "x".repeat(2048);
    assert!(
        !monitor.queue_blackboard_edit(None, "k", json!(1), Some(huge.clone())),
        "oversized value_type must be rejected"
    );
    assert!(monitor.queue_blackboard_edit(None, "k", json!(1), Some("i32".into())));
    assert!(
        !monitor.add_breakpoint(
            "bp",
            BreakpointCondition::BlackboardChanged { key: Some(huge) }
        ),
        "oversized breakpoint key must be rejected"
    );
    assert!(monitor.add_breakpoint(
        "bp",
        BreakpointCondition::BlackboardChanged {
            key: Some("k".into()),
        }
    ));
}

#[test]
fn recording_byte_limit_blocks_events_and_commands() {
    let monitor = Monitor::new();
    monitor.set_recording_byte_limit(Some(0));
    monitor.start_recording();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(always_success())
        .unwrap();
    tree.tick_once().unwrap();
    monitor.pause();
    assert!(monitor.recorded_events().is_empty());
    assert!(monitor.recorded_commands().is_empty());

    monitor.set_recording_byte_limit(None);
    monitor.start_recording();
    tree.tick_once().unwrap();
    monitor.pause();
    assert!(!monitor.recorded_events().is_empty());
    assert!(!monitor.recorded_commands().is_empty());
}

#[test]
fn recording_command_limit_is_enforced() {
    let monitor = Monitor::new();
    monitor.set_recording_command_limit(Some(1));
    monitor.start_recording();
    monitor.pause();
    monitor.resume();
    monitor.step();
    assert_eq!(monitor.recorded_commands().len(), 1);
}

struct RecordingReentrantCodec {
    monitor: Monitor,
}

impl MonitorValueCodec for RecordingReentrantCodec {
    fn type_name(&self) -> &str {
        "recording-reentrant"
    }

    fn encode(&self, _view: &ValueView) -> Option<serde_json::Value> {
        let _ = self.monitor.recorded_commands();
        let _ = self.monitor.recorded_events();
        None
    }

    fn set_blackboard(
        &self,
        _tree: &mut playact2::Tree,
        _key: &str,
        _value: &serde_json::Value,
    ) -> Result<(), String> {
        Err("unused".into())
    }

    fn set_in_blackboard(
        &self,
        _blackboard: &mut playact2::BlackboardMut<'_>,
        _key: &str,
        _value: &serde_json::Value,
    ) -> Result<ObserverEvent, String> {
        Err("unused".into())
    }
}

#[test]
fn start_recording_with_reentrant_codec_does_not_deadlock() {
    let monitor = Monitor::new();
    monitor.register_value_codec(RecordingReentrantCodec {
        monitor: monitor.clone(),
    });
    let mut bb = Blackboard::new();
    bb.set(&Key::<i32>::new("x"), 1).unwrap();
    monitor.set_blackboard_snapshot(bb.snapshot());
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        monitor.start_recording();
        let _ = tx.send(());
    });
    rx.recv_timeout(Duration::from_secs(2))
        .expect("start_recording invoked a re-entrant codec while holding a lock");
}

#[test]
fn shutdown_prevents_pending_commands_from_being_applied() {
    let monitor = Monitor::new();
    let mut tree = TreeBuilder::new().build(always_success()).unwrap();
    assert!(monitor.queue_blackboard_edit(None, "x", json!(1), Some("i32".into())));
    monitor.request_shutdown();
    assert!(!monitor.before_tick(&mut tree));
    assert!(
        tree.blackboard()
            .get(&Key::<i32>::new("x"))
            .unwrap()
            .is_none(),
        "queued commands must not run after shutdown is requested"
    );
}

struct FailingHaltNode;

impl Node for FailingHaltNode {
    fn tick(&mut self, _ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        Ok(Status::Running)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Err(NodeError::new("halt failed"))
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

#[test]
fn failed_halt_reconciles_unattached_monitor_state() {
    let monitor = Monitor::new();
    let mut tree = TreeBuilder::new()
        .build(playact2::node(FailingHaltNode).named("root"))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    monitor.set_tree_snapshot(tree.tree_snapshot());
    monitor.set_blackboard_snapshot(tree.blackboard_snapshot());
    let mut events = monitor.subscribe();
    assert!(monitor.queue_halt(Some("h1".into()), None));
    monitor.apply_pending_commands(&mut tree);

    let mut changes = Vec::new();
    while let Ok(event) = events.try_recv() {
        if let ObserverEvent::NodeStateChanged(change) = event {
            changes.push((change.node.raw(), change.old, change.new));
        }
    }
    assert_eq!(
        changes,
        vec![(0, NodeState::Running, NodeState::Idle)],
        "halt failure must still reconcile node state"
    );
    assert_eq!(
        monitor.tree_snapshot().unwrap().nodes[0].state,
        MonitorNodeState::Idle
    );
}

#[test]
fn audit_replay_tree_reflects_applied_node_states() {
    let monitor = Monitor::new();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(always_success())
        .unwrap();
    monitor.set_tree_snapshot(tree.tree_snapshot());
    monitor.start_recording();
    tree.tick_once().unwrap();
    monitor.stop_recording();

    let mut replay = monitor.replay_audit_recording();
    let state = replay.finish();
    assert_eq!(state.nodes.get(&0), Some(&MonitorNodeState::Success));
    let tree_snapshot = state.tree.as_ref().unwrap();
    let root = tree_snapshot
        .nodes
        .iter()
        .find(|node| node.id == 0)
        .unwrap();
    assert_eq!(root.state, MonitorNodeState::Success);
}

#[test]
fn replay_json_files_are_bounded_and_overwrite_atomically() {
    let path = temp_replay_path("atomic");
    let replay = Replay::new(vec![MonitorEvent::TreeTickStarted { sequence: 1 }]);
    replay.to_json_file(&path).unwrap();
    let replay2 = Replay::new(vec![MonitorEvent::TreeTickFinished {
        sequence: 2,
        root_state: MonitorNodeState::Success,
    }]);
    replay2.to_json_file(&path).unwrap();
    let loaded = Replay::from_json_file(&path).unwrap();
    assert_eq!(loaded.event_count(), 1);
    let entries: Vec<_> = fs::read_dir(path.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(entries.len(), 1, "temporary files must not be left behind");

    let huge_path = temp_replay_path("huge");
    {
        let file = fs::File::create(&huge_path).unwrap();
        let mut writer = std::io::BufWriter::new(file);
        writer.write_all(b"[").unwrap();
        let chunk = vec![b' '; 1024 * 1024];
        for _ in 0..64 {
            writer.write_all(&chunk).unwrap();
        }
        writer.write_all(b"]").unwrap();
        writer.flush().unwrap();
    }
    let err = match Replay::from_json_file(&huge_path) {
        Ok(_) => panic!("oversized replay file must be rejected"),
        Err(err) => err,
    };
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);

    let _ = fs::remove_dir_all(path.parent().unwrap());
    let _ = fs::remove_dir_all(huge_path.parent().unwrap());
}
