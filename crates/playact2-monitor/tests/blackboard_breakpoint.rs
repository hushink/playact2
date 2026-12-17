use playact2::*;
use playact2_monitor::*;
use serde_json::json;

fn drain_control(
    rx: &mut tokio::sync::broadcast::Receiver<ControlNotification>,
) -> Vec<ControlNotification> {
    std::iter::from_fn(|| rx.try_recv().ok()).collect()
}

#[test]
fn breakpoint_on_blackboard_key_pauses_and_notifies() {
    let monitor = Monitor::new();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(always_success())
        .unwrap();
    let mut rx = monitor.subscribe_control();
    monitor.add_breakpoint(
        "bb",
        BreakpointCondition::BlackboardChanged {
            key: Some("count".into()),
        },
    );

    tree.set_blackboard(&Key::<u32>::new("other"), 1).unwrap();
    assert!(!monitor.control_state().paused);
    assert!(
        drain_control(&mut rx)
            .iter()
            .all(|note| !matches!(note, ControlNotification::BlackboardBreakpointHit(_)))
    );

    tree.set_blackboard(&Key::<u32>::new("count"), 5).unwrap();
    assert!(monitor.control_state().paused);
    let notes = drain_control(&mut rx);
    assert!(notes.iter().any(|note| matches!(
        note,
        ControlNotification::BlackboardBreakpointHit(hit)
            if hit.id == "bb" && hit.key == "count" && hit.message.contains("count")
    )));
    assert!(notes.iter().any(|note| matches!(
        note,
        ControlNotification::State(state) if state.paused && state.breakpoints.len() == 1
    )));
}

#[test]
fn breakpoint_on_any_blackboard_key_matches_writes_and_removals() {
    let monitor = Monitor::new();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(always_success())
        .unwrap();
    let mut rx = monitor.subscribe_control();
    monitor.add_breakpoint("any", BreakpointCondition::BlackboardChanged { key: None });

    tree.set_blackboard(&Key::<u32>::new("a"), 1).unwrap();
    assert!(monitor.control_state().paused);
    assert!(drain_control(&mut rx).iter().any(|note| matches!(
        note,
        ControlNotification::BlackboardBreakpointHit(hit) if hit.id == "any" && hit.key == "a"
    )));

    monitor.resume();
    drain_control(&mut rx);
    tree.unset_blackboard("a");
    assert!(monitor.control_state().paused);
    let notes = drain_control(&mut rx);
    assert!(notes.iter().any(|note| matches!(
        note,
        ControlNotification::BlackboardBreakpointHit(hit) if hit.id == "any" && hit.key == "a"
    )));
}

#[test]
fn blackboard_changed_breakpoint_wire_format_and_schema() {
    let key = BreakpointCondition::BlackboardChanged {
        key: Some("k".into()),
    };
    let value = serde_json::to_value(&key).unwrap();
    assert_eq!(value, json!({"kind": "blackboard_changed", "key": "k"}));
    assert_eq!(
        serde_json::from_value::<BreakpointCondition>(value).unwrap(),
        key
    );
    let any = BreakpointCondition::BlackboardChanged { key: None };
    assert_eq!(
        serde_json::to_value(&any).unwrap(),
        json!({"kind": "blackboard_changed"})
    );
    assert_eq!(
        serde_json::from_value::<BreakpointCondition>(serde_json::to_value(&any).unwrap()).unwrap(),
        any
    );

    let message = ServerMessageV2::BlackboardBreakpointHit {
        id: "bp".into(),
        key: "k".into(),
        message: "changed".into(),
    };
    let value = serde_json::to_value(&message).unwrap();
    assert_eq!(value["type"], "blackboard_breakpoint_hit");
    let back: ServerMessageV2 = serde_json::from_value(value).unwrap();
    assert_eq!(back, message);

    let schema = protocol_schema_v2().to_string();
    assert!(
        schema.contains("blackboard_changed") && schema.contains("blackboard_breakpoint_hit"),
        "{schema}"
    );
}
