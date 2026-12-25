use std::sync::{Arc, Mutex};
use std::time::Duration;

use playact2::*;
use playact2_monitor::*;

struct LineProbe;

impl Node for LineProbe {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        ctx.script_breakpoint(2, Some(0))?;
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
fn script_breakpoint_protocol_round_trip_and_schema() {
    assert!(CAPABILITIES.contains(&"script_breakpoints"));
    let schema = protocol_schema().to_string();
    for expected in ["script_line", "script_breakpoint_hit"] {
        assert!(schema.contains(expected), "schema missing {expected}");
    }
    let condition = BreakpointCondition::ScriptLine {
        node: Some(0),
        line: 2,
        column: Some(0),
    };
    let json = serde_json::to_value(&condition).unwrap();
    assert_eq!(json["kind"], "script_line");
    let back: BreakpointCondition = serde_json::from_value(json).unwrap();
    assert_eq!(back, condition);

    let message = ServerMessage::ScriptBreakpointHit {
        id: "bp-script".into(),
        node: 0,
        line: 2,
        column: Some(0),
        message: "hit".into(),
    };
    let envelope = ServerEnvelope {
        protocol_version: PROTOCOL_VERSION,
        message: message.clone(),
    };
    let json = serde_json::to_value(&envelope).unwrap();
    assert_eq!(json["message"]["type"], "script_breakpoint_hit");
    let back: ServerEnvelope = serde_json::from_value(json).unwrap();
    assert_eq!(back.message, message);
}

#[test]
fn script_breakpoint_pauses_inside_tick_and_resumes() {
    let monitor = Monitor::new();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(node(LineProbe))
        .unwrap();
    let mut control = monitor.subscribe_control();
    assert!(monitor.add_breakpoint(
        "bp-script",
        BreakpointCondition::ScriptLine {
            node: Some(0),
            line: 2,
            column: Some(0),
        }
    ));
    while control.try_recv().is_ok() {}

    let monitor_for_thread = monitor.clone();
    let waiter = std::thread::spawn(move || {
        loop {
            match control.blocking_recv() {
                Ok(ControlNotification::ScriptBreakpointHit(hit)) => {
                    monitor_for_thread.resume();
                    return hit;
                }
                Ok(_) => {}
                Err(_) => panic!("control channel closed"),
            }
        }
    });

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    let hit = waiter.join().unwrap();
    assert_eq!(hit.id, "bp-script");
    assert_eq!(hit.node, 0);
    assert_eq!(hit.line, 2);
    assert_eq!(hit.column, Some(0));
}

#[test]
fn non_matching_script_breakpoint_does_not_pause() {
    let monitor = Monitor::new();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(node(LineProbe))
        .unwrap();
    let mut control = monitor.subscribe_control();
    assert!(monitor.add_breakpoint(
        "bp-miss",
        BreakpointCondition::ScriptLine {
            node: Some(0),
            line: 99,
            column: None,
        }
    ));
    while control.try_recv().is_ok() {}
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert!(!monitor.control_state().paused);
    let hits = Arc::new(Mutex::new(Vec::new()));
    while let Ok(notification) = control.try_recv() {
        if matches!(notification, ControlNotification::ScriptBreakpointHit(_)) {
            hits.lock().unwrap().push(notification);
        }
    }
    assert!(hits.lock().unwrap().is_empty());
    let _ = Duration::from_secs(0);
}
