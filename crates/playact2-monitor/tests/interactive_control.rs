use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use playact2::*;
use playact2_monitor::*;
use serde_json::json;

fn wait_until(mut predicate: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if predicate() {
            return;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("condition not met before deadline");
}

fn drain_control(
    rx: &mut tokio::sync::broadcast::Receiver<ControlNotification>,
) -> Vec<ControlNotification> {
    std::iter::from_fn(|| rx.try_recv().ok()).collect()
}

#[test]
fn pause_step_resume_gate_controls_ticks() {
    let monitor = Monitor::new();
    monitor.pause();

    let ticks = Arc::new(AtomicUsize::new(0));
    let ticks_thread = Arc::clone(&ticks);
    let monitor_thread = monitor.clone();
    let handle = std::thread::spawn(move || {
        let mut tree = TreeBuilder::new().build(always_success()).unwrap();
        while monitor_thread.before_tick(&mut tree) {
            let _ = tree.tick_once();
            ticks_thread.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(1));
        }
    });

    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(ticks.load(Ordering::SeqCst), 0);
    assert!(monitor.control_state().paused);

    monitor.step();
    wait_until(|| ticks.load(Ordering::SeqCst) == 1);
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(ticks.load(Ordering::SeqCst), 1);

    monitor.step();
    wait_until(|| ticks.load(Ordering::SeqCst) == 2);
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(ticks.load(Ordering::SeqCst), 2);

    monitor.resume();
    assert!(!monitor.control_state().paused);
    wait_until(|| ticks.load(Ordering::SeqCst) >= 3);

    monitor.pause();
    std::thread::sleep(Duration::from_millis(20));
    let settled = ticks.load(Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(ticks.load(Ordering::SeqCst), settled);

    monitor.request_shutdown();
    handle.join().unwrap();
}

#[test]
fn stop_clears_pending_steps_and_unblocks() {
    let monitor = Monitor::new();
    monitor.pause();
    monitor.step();
    monitor.step();
    assert_eq!(monitor.control_state().pending_steps, 2);
    monitor.resume();
    assert_eq!(monitor.control_state().pending_steps, 0);
    assert!(!monitor.control_state().paused);
}

#[test]
fn breakpoint_on_node_state_pauses_and_notifies() {
    let monitor = Monitor::new();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(always_success())
        .unwrap();
    let mut control_rx = monitor.subscribe_control();
    monitor.add_breakpoint(
        "bp",
        BreakpointCondition::NodeState {
            node: 0,
            state: MonitorNodeState::Success,
        },
    );
    assert_eq!(monitor.control_state().breakpoints.len(), 1);
    assert!(!monitor.control_state().paused);

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert!(monitor.control_state().paused);
    let notifications = drain_control(&mut control_rx);
    assert!(notifications.iter().any(|n| matches!(
        n,
        ControlNotification::BreakpointHit(hit)
            if hit.id == "bp" && hit.node == 0 && hit.message.contains("Success")
    )));
    assert!(notifications.iter().any(|n| matches!(
        n,
        ControlNotification::State(state) if state.paused && state.breakpoints.len() == 1
    )));

    // A non-matching breakpoint does not pause
    let monitor2 = Monitor::new();
    let mut tree2 = TreeBuilder::new()
        .with_observer(Box::new(monitor2.observer()))
        .build(always_success())
        .unwrap();
    monitor2.add_breakpoint(
        "miss",
        BreakpointCondition::NodeState {
            node: 0,
            state: MonitorNodeState::Failure,
        },
    );
    tree2.tick_once().unwrap();
    assert!(!monitor2.control_state().paused);
    assert!(monitor2.remove_breakpoint("miss"));
    assert!(!monitor2.remove_breakpoint("miss"));
}

#[test]
fn breakpoint_on_node_error_pauses_and_notifies() {
    struct FailNode;
    impl Node for FailNode {
        fn tick(&mut self, _ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
            Err(NodeError::new("boom"))
        }
        fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
            Ok(())
        }
        fn kind(&self) -> NodeKind {
            NodeKind::Action
        }
    }

    let monitor = Monitor::new();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(node(FailNode))
        .unwrap();
    let mut control_rx = monitor.subscribe_control();
    monitor.add_breakpoint("err", BreakpointCondition::NodeError { node: Some(0) });
    let err = tree.tick_once().unwrap_err();
    assert!(matches!(err, Error::Node(_)));
    assert!(monitor.control_state().paused);
    let notifications = drain_control(&mut control_rx);
    assert!(notifications.iter().any(|n| matches!(
        n,
        ControlNotification::BreakpointHit(hit)
            if hit.id == "err" && hit.node == 0 && hit.message.contains("boom")
    )));
}

#[test]
fn blackboard_edits_typed_inference_and_errors() {
    let monitor = Monitor::new();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(always_success())
        .unwrap();
    tree.blackboard_mut()
        .set(&Key::<u32>::new("count"), 1)
        .unwrap();
    monitor.set_blackboard_snapshot(tree.blackboard_snapshot());
    let mut control_rx = monitor.subscribe_control();
    let mut event_rx = monitor.subscribe();

    // Existing key: infer from the existing type
    monitor.queue_blackboard_edit(Some("r1".into()), "count", json!(7), None);
    monitor.apply_pending_commands(&mut tree);
    assert_eq!(
        tree.blackboard().get(&Key::<u32>::new("count")).unwrap(),
        Some(7)
    );
    assert_eq!(
        monitor.blackboard_snapshot().entries[0].value.value,
        Some(json!(7))
    );
    let notes = drain_control(&mut control_rx);
    assert!(
        notes.contains(&ControlNotification::CommandResult(CommandResultInfo {
            request_id: Some("r1".into()),
            key: "count".into(),
            ok: true,
            error: None,
        }))
    );
    let events: Vec<ObserverEvent> = std::iter::from_fn(|| event_rx.try_recv().ok()).collect();
    assert!(events.iter().any(|e| matches!(
        e,
        ObserverEvent::BlackboardChanged(change)
            if change.key == "count"
                && matches!(&change.kind, BlackboardChangeKind::Written(view) if view.downcast_ref::<u32>() == Some(&7))
    )));

    // New key: specify the type explicitly
    monitor.queue_blackboard_edit(None, "label", json!("hi"), Some("string".into()));
    monitor.apply_pending_commands(&mut tree);
    assert_eq!(
        tree.blackboard()
            .get(&Key::<String>::new("label"))
            .unwrap()
            .as_deref(),
        Some("hi")
    );

    // New key without a type -> error
    monitor.queue_blackboard_edit(Some("r2".into()), "missing", json!(1), None);
    monitor.apply_pending_commands(&mut tree);
    let notes = drain_control(&mut control_rx);
    assert!(notes.iter().any(|n| matches!(
        n,
        ControlNotification::CommandResult(result)
            if result.request_id.as_deref() == Some("r2") && !result.ok
                && result.error.as_deref().is_some_and(|e| e.contains("value_type"))
    )));

    // Existing u32 but string specified -> type mismatch error
    monitor.queue_blackboard_edit(
        Some("r3".into()),
        "count",
        json!("nope"),
        Some("string".into()),
    );
    monitor.apply_pending_commands(&mut tree);
    let notes = drain_control(&mut control_rx);
    assert!(notes.iter().any(|n| matches!(
        n,
        ControlNotification::CommandResult(result)
            if result.request_id.as_deref() == Some("r3") && !result.ok
    )));
    assert_eq!(
        tree.blackboard().get(&Key::<u32>::new("count")).unwrap(),
        Some(7)
    );

    // JSON value cannot be deserialized to the type -> error
    monitor.queue_blackboard_edit(Some("r4".into()), "count", json!("nope"), None);
    monitor.apply_pending_commands(&mut tree);
    let notes = drain_control(&mut control_rx);
    assert!(notes.iter().any(|n| matches!(
        n,
        ControlNotification::CommandResult(result)
            if result.request_id.as_deref() == Some("r4") && !result.ok
                && result.error.as_deref().is_some_and(|e| e.contains("invalid value"))
    )));
    assert_eq!(
        tree.blackboard().get(&Key::<u32>::new("count")).unwrap(),
        Some(7)
    );
}

#[test]
fn recording_captures_events_until_stopped() {
    let monitor = Monitor::new();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(always_success())
        .unwrap();
    assert!(monitor.recorded_events().is_empty());

    monitor.start_recording();
    assert!(monitor.control_state().recording);
    tree.tick_once().unwrap();
    let recorded = monitor.recorded_events();
    assert_eq!(recorded.len(), 3);
    assert_eq!(recorded[0], MonitorEvent::TreeTickStarted { sequence: 1 });
    assert!(recorded.iter().any(|e| matches!(
        e,
        MonitorEvent::NodeStateChanged {
            node: 0,
            old: MonitorNodeState::Idle,
            new: MonitorNodeState::Success,
            tick_seq: 1,
        }
    )));
    assert!(recorded.iter().any(|e| matches!(
        e,
        MonitorEvent::TreeTickFinished {
            sequence: 1,
            root_state: MonitorNodeState::Success,
        }
    )));

    monitor.stop_recording();
    assert!(!monitor.control_state().recording);
    tree.tick_once().unwrap();
    assert_eq!(monitor.recorded_events().len(), 3);

    monitor.start_recording();
    assert!(monitor.recorded_events().is_empty());
}
