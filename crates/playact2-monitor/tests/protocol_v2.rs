use playact2_monitor::*;
use serde_json::json;

#[test]
fn v2_client_messages_roundtrip_and_tags() {
    let messages = vec![
        (
            ClientMessage::Hello {
                token: Some("t".into()),
            },
            "hello",
        ),
        (ClientMessage::GetTree, "get_tree"),
        (ClientMessage::GetBlackboard, "get_blackboard"),
        (ClientMessage::Pause, "pause"),
        (ClientMessage::Resume, "resume"),
        (ClientMessage::Step, "step"),
        (
            ClientMessage::AddBreakpoint {
                id: "bp".into(),
                condition: BreakpointCondition::NodeState {
                    node: 0,
                    state: MonitorNodeState::Success,
                },
            },
            "add_breakpoint",
        ),
        (
            ClientMessage::RemoveBreakpoint { id: "bp".into() },
            "remove_breakpoint",
        ),
        (
            ClientMessage::SetBlackboard {
                request_id: Some("r1".into()),
                key: "speed".into(),
                value: json!(3),
                value_type: Some("u32".into()),
            },
            "set_blackboard",
        ),
        (ClientMessage::StartRecording, "start_recording"),
        (ClientMessage::StopRecording, "stop_recording"),
        (ClientMessage::GetRecording, "get_recording"),
    ];
    for (message, tag) in messages {
        let envelope = ClientEnvelope {
            protocol_version: PROTOCOL_VERSION,
            message,
        };
        let value = serde_json::to_value(&envelope).unwrap();
        assert_eq!(value["protocol_version"], 1);
        assert_eq!(value["message"]["type"], tag);
        let back: ClientEnvelope = serde_json::from_value(value).unwrap();
        assert_eq!(back, envelope);
    }
}

#[test]
fn v2_server_messages_roundtrip_and_tags() {
    let messages = vec![
        (
            ServerMessage::Welcome {
                server_version: "0.0.1".into(),
                capabilities: vec!["interactive".into()],
            },
            "welcome",
        ),
        (
            ServerMessage::ControlState {
                paused: true,
                pending_steps: 1,
                recording: false,
                breakpoints: vec![BreakpointInfo {
                    id: "bp".into(),
                    condition: BreakpointCondition::NodeError { node: None },
                }],
            },
            "control_state",
        ),
        (
            ServerMessage::BreakpointHit {
                id: "bp".into(),
                node: 0,
                message: "hit".into(),
            },
            "breakpoint_hit",
        ),
        (
            ServerMessage::CommandResult {
                request_id: Some("r1".into()),
                key: "k".into(),
                ok: false,
                error: Some("bad".into()),
            },
            "command_result",
        ),
        (
            ServerMessage::Recording {
                events: vec![MonitorEvent::TreeTickStarted { sequence: 1 }],
            },
            "recording",
        ),
        (
            ServerMessage::Error {
                code: "x".into(),
                message: "y".into(),
            },
            "error",
        ),
    ];
    for (message, tag) in messages {
        let envelope = ServerEnvelope {
            protocol_version: PROTOCOL_VERSION,
            message,
        };
        let value = serde_json::to_value(&envelope).unwrap();
        assert_eq!(value["protocol_version"], 1);
        assert_eq!(value["message"]["type"], tag);
        let back: ServerEnvelope = serde_json::from_value(value).unwrap();
        assert_eq!(back, envelope);
    }
}

#[test]
fn breakpoint_condition_roundtrip_and_tags() {
    let state = BreakpointCondition::NodeState {
        node: 3,
        state: MonitorNodeState::Running,
    };
    let value = serde_json::to_value(&state).unwrap();
    assert_eq!(value["kind"], "node_state");
    assert_eq!(value["node"], 3);
    assert_eq!(value["state"], "running");
    assert_eq!(
        serde_json::from_value::<BreakpointCondition>(value).unwrap(),
        state
    );

    let error = BreakpointCondition::NodeError { node: None };
    let value = serde_json::to_value(&error).unwrap();
    assert_eq!(value["kind"], "node_error");
    assert!(value.get("node").is_none());
    assert_eq!(
        serde_json::from_value::<BreakpointCondition>(value).unwrap(),
        error
    );

    let specific = BreakpointCondition::NodeError { node: Some(2) };
    let value = serde_json::to_value(&specific).unwrap();
    assert_eq!(value["node"], 2);
    assert_eq!(
        serde_json::from_value::<BreakpointCondition>(value).unwrap(),
        specific
    );
}

#[test]
fn protocol_schema_covers_interactive_messages() {
    let schema = protocol_schema();
    assert_eq!(schema["protocol_version"], 1);
    assert!(schema.get("client").is_some());
    assert!(schema.get("server").is_some());
    let text = schema.to_string();
    assert!(
        text.contains("json-schema.org"),
        "missing $schema in {text}"
    );
    for needle in [
        "protocol_version",
        "pause",
        "resume",
        "step",
        "add_breakpoint",
        "remove_breakpoint",
        "set_blackboard",
        "start_recording",
        "stop_recording",
        "get_recording",
        "control_state",
        "breakpoint_hit",
        "command_result",
        "recording",
        "interactive",
    ] {
        assert!(text.contains(needle), "schema missing {needle}");
    }
}
