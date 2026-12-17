use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use playact2::*;
use playact2_monitor::*;
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Position {
    x: i32,
    y: i32,
}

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
fn json_codec_encodes_custom_values_in_snapshot_events_and_recording() {
    let type_name = std::any::type_name::<Position>();
    let monitor = Monitor::new();
    monitor.register_json_value_codec::<Position>();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(always_success())
        .unwrap();
    let key = Key::<Position>::new("pos");
    tree.set_blackboard(&key, Position { x: 1, y: 2 }).unwrap();
    monitor.set_blackboard_snapshot(tree.blackboard_snapshot());

    let snapshot = monitor.blackboard_snapshot();
    assert_eq!(snapshot.entries.len(), 1);
    assert_eq!(snapshot.entries[0].value.type_name, type_name);
    assert_eq!(
        snapshot.entries[0].value.value,
        Some(json!({"x": 1, "y": 2}))
    );

    monitor.start_recording();
    let mut events = monitor.subscribe();
    tree.set_blackboard(&key, Position { x: 3, y: 4 }).unwrap();
    let raw = events.try_recv().unwrap();
    let converted = monitor.monitor_event(raw);
    assert_eq!(
        converted,
        MonitorEvent::BlackboardChanged {
            key: "pos".into(),
            change: MonitorBlackboardChange::Written {
                value: MonitorValue {
                    type_name: type_name.into(),
                    value: Some(json!({"x": 3, "y": 4})),
                },
            },
        }
    );
    let recorded = monitor.recorded_events();
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0], converted);
}

#[test]
fn json_codec_supports_online_edit_with_inference_and_explicit_type() {
    let type_name = std::any::type_name::<Position>().to_string();
    let monitor = Monitor::new();
    monitor.register_json_value_codec::<Position>();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(always_success())
        .unwrap();
    let key = Key::<Position>::new("pos");
    tree.set_blackboard(&key, Position { x: 1, y: 2 }).unwrap();
    monitor.set_blackboard_snapshot(tree.blackboard_snapshot());
    let mut rx = monitor.subscribe_control();

    monitor.queue_blackboard_edit(
        Some("inferred".into()),
        "pos",
        json!({"x": 10, "y": 20}),
        None,
    );
    monitor.apply_pending_commands(&mut tree);
    assert_eq!(
        tree.blackboard().get(&key).unwrap(),
        Some(Position { x: 10, y: 20 })
    );

    monitor.queue_blackboard_edit(
        Some("explicit".into()),
        "target",
        json!({"x": 7, "y": -8}),
        Some(type_name.clone()),
    );
    monitor.apply_pending_commands(&mut tree);
    assert_eq!(
        tree.blackboard()
            .get(&Key::<Position>::new("target"))
            .unwrap(),
        Some(Position { x: 7, y: -8 })
    );
    let notes = drain_control(&mut rx);
    assert!(notes.iter().any(|note| matches!(
        note,
        ControlNotification::CommandResult(result)
            if result.request_id.as_deref() == Some("inferred") && result.ok
    )));
    assert!(notes.iter().any(|note| matches!(
        note,
        ControlNotification::CommandResult(result)
            if result.request_id.as_deref() == Some("explicit") && result.ok
    )));
    let snapshot = monitor.blackboard_snapshot();
    assert_eq!(
        snapshot
            .entries
            .iter()
            .find(|entry| entry.key == "target")
            .unwrap()
            .value
            .value,
        Some(json!({"x": 7, "y": -8}))
    );

    monitor.queue_blackboard_edit(
        Some("invalid".into()),
        "pos",
        json!({"x": "bad", "y": 0}),
        None,
    );
    monitor.apply_pending_commands(&mut tree);
    assert_eq!(
        tree.blackboard().get(&key).unwrap(),
        Some(Position { x: 10, y: 20 })
    );
    let notes = drain_control(&mut rx);
    assert!(notes.iter().any(|note| matches!(
        note,
        ControlNotification::CommandResult(result)
            if result.request_id.as_deref() == Some("invalid")
                && !result.ok
                && result.error.as_deref().is_some_and(|e| e.contains(&type_name))
    )));
}

#[test]
fn codec_edit_applies_while_paused_at_node_hook() {
    let monitor = Monitor::new();
    monitor.register_json_value_codec::<Position>();
    monitor.add_breakpoint("bp", BreakpointCondition::NodeBeforeTick { node: 0 });
    let mut rx = monitor.subscribe_control();
    let host_ticks = Arc::new(AtomicUsize::new(0));
    let host_ticks_thread = Arc::clone(&host_ticks);
    let monitor_thread = monitor.clone();
    let handle = std::thread::spawn(move || {
        let mut tree = TreeBuilder::new()
            .with_observer(Box::new(monitor_thread.observer()))
            .build(always_success().named("root"))
            .unwrap();
        tree.set_blackboard(&Key::<Position>::new("pos"), Position { x: 0, y: 0 })
            .unwrap();
        monitor_thread.set_tree_snapshot(tree.tree_snapshot());
        while monitor_thread.before_tick(&mut tree) {
            let _ = tree.tick_once();
            host_ticks_thread.fetch_add(1, Ordering::SeqCst);
        }
    });

    wait_until(|| {
        drain_control(&mut rx)
            .iter()
            .any(|n| matches!(n, ControlNotification::BreakpointHit(hit) if hit.id == "bp"))
    });
    assert_eq!(host_ticks.load(Ordering::SeqCst), 0);

    monitor.queue_blackboard_edit(Some("c1".into()), "pos", json!({"x": 42, "y": -1}), None);
    wait_until(|| {
        drain_control(&mut rx).iter().any(|n| {
            matches!(
                n,
                ControlNotification::CommandResult(result)
                    if result.request_id.as_deref() == Some("c1") && result.ok
            )
        })
    });
    let snapshot = monitor.blackboard_snapshot();
    let pos = snapshot
        .entries
        .iter()
        .find(|entry| entry.key == "pos")
        .expect("custom key visible while paused");
    assert_eq!(pos.value.value, Some(json!({"x": 42, "y": -1})));
    assert_eq!(host_ticks.load(Ordering::SeqCst), 0);
    assert!(monitor.control_state().paused);

    assert!(monitor.remove_breakpoint("bp"));
    monitor.resume();
    wait_until(|| host_ticks.load(Ordering::SeqCst) >= 1);
    monitor.request_shutdown();
    handle.join().unwrap();
}
