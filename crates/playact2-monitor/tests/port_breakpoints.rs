use std::time::Duration;

use playact2::*;
use playact2_monitor::*;
use serde_json::json;

#[test]
fn port_value_breakpoint_protocol_round_trip_and_schema() {
    assert!(CAPABILITIES.contains(&"port_value_breakpoints"));
    let schema = protocol_schema().to_string();
    for expected in ["port_value", "port_value_breakpoint_hit"] {
        assert!(schema.contains(expected), "schema missing {expected}");
    }
    let condition = BreakpointCondition::PortValue {
        node: Some(2),
        port: "speed".into(),
        type_name: Some("u32".into()),
        value: Some(json!(42)),
    };
    let json = serde_json::to_value(&condition).unwrap();
    assert_eq!(json["kind"], "port_value");
    let back: BreakpointCondition = serde_json::from_value(json).unwrap();
    assert_eq!(back, condition);

    let hit = PortValueBreakpointHitInfo {
        id: "bp1".into(),
        node: 2,
        port: "speed".into(),
        tick_seq: 4,
        message: "hit".into(),
    };
    let message = ServerMessage::PortValueBreakpointHit {
        id: hit.id.clone(),
        node: hit.node,
        port: hit.port.clone(),
        tick_seq: hit.tick_seq,
        message: hit.message.clone(),
    };
    let envelope = ServerEnvelope {
        protocol_version: PROTOCOL_VERSION,
        message,
    };
    let json = serde_json::to_value(&envelope).unwrap();
    assert_eq!(json["message"]["type"], "port_value_breakpoint_hit");
    let back: ServerEnvelope = serde_json::from_value(json).unwrap();
    assert_eq!(back.message, envelope.message);
}

#[test]
fn matching_port_value_breakpoint_pauses_and_emits_hit() {
    let monitor = Monitor::new();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(sleep(0).named("wait"))
        .unwrap();
    let mut control = monitor.subscribe_control();
    assert!(monitor.add_breakpoint(
        "bp-port",
        BreakpointCondition::PortValue {
            node: Some(0),
            port: "msec".into(),
            type_name: Some(std::any::type_name::<u64>().into()),
            value: Some(json!(0)),
        }
    ));
    while control.try_recv().is_ok() {}

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    let mut hit = None;
    let mut paused = false;
    while let Ok(notification) = control.try_recv() {
        match notification {
            ControlNotification::PortValueBreakpointHit(info) => hit = Some(info),
            ControlNotification::State(state) => paused = state.paused,
            _ => {}
        }
    }
    let hit = hit.expect("port value breakpoint hit");
    assert_eq!(hit.id, "bp-port");
    assert_eq!(hit.node, 0);
    assert_eq!(hit.port, "msec");
    assert_eq!(hit.tick_seq, 1);
    assert!(paused);
    assert!(monitor.control_state().paused);
}

#[test]
fn non_matching_port_value_breakpoint_does_not_pause() {
    let monitor = Monitor::new();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(sleep(0).named("wait"))
        .unwrap();
    let mut control = monitor.subscribe_control();
    assert!(monitor.add_breakpoint(
        "bp-miss",
        BreakpointCondition::PortValue {
            node: Some(0),
            port: "msec".into(),
            type_name: None,
            value: Some(json!(99)),
        }
    ));
    while control.try_recv().is_ok() {}
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert!(!monitor.control_state().paused);
    let mut saw_hit = false;
    let mut saw_state = false;
    while let Ok(notification) = control.try_recv() {
        match notification {
            ControlNotification::PortValueBreakpointHit(_) => saw_hit = true,
            ControlNotification::State(_) => saw_state = true,
            _ => {}
        }
    }
    assert!(!saw_hit);
    assert!(!saw_state);
    let _ = Duration::from_secs(0);
}
