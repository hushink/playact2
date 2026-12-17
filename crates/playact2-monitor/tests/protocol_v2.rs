use playact2_monitor::*;
use serde_json::json;

#[test]
fn v2_client_messages_roundtrip_and_tags() {
    let messages = vec![
        (
            ClientMessageV2::Hello {
                token: Some("t".into()),
            },
            "hello",
        ),
        (ClientMessageV2::GetTree, "get_tree"),
        (ClientMessageV2::GetBlackboard, "get_blackboard"),
        (ClientMessageV2::Pause, "pause"),
        (ClientMessageV2::Resume, "resume"),
        (ClientMessageV2::Step, "step"),
        (
            ClientMessageV2::AddBreakpoint {
                id: "bp".into(),
                condition: BreakpointCondition::NodeState {
                    node: 0,
                    state: MonitorNodeState::Success,
                },
            },
            "add_breakpoint",
        ),
        (
            ClientMessageV2::RemoveBreakpoint { id: "bp".into() },
            "remove_breakpoint",
        ),
        (
            ClientMessageV2::SetBlackboard {
                request_id: Some("r1".into()),
                key: "speed".into(),
                value: json!(3),
                value_type: Some("u32".into()),
            },
            "set_blackboard",
        ),
        (ClientMessageV2::StartRecording, "start_recording"),
        (ClientMessageV2::StopRecording, "stop_recording"),
        (ClientMessageV2::GetRecording, "get_recording"),
    ];
    for (message, tag) in messages {
        let envelope = ClientEnvelopeV2 {
            protocol_version: PROTOCOL_VERSION_V2,
            message,
        };
        let value = serde_json::to_value(&envelope).unwrap();
        assert_eq!(value["protocol_version"], 2);
        assert_eq!(value["message"]["type"], tag);
        let back: ClientEnvelopeV2 = serde_json::from_value(value).unwrap();
        assert_eq!(back, envelope);
    }
}

#[test]
fn v2_server_messages_roundtrip_and_tags() {
    let messages = vec![
        (
            ServerMessageV2::Welcome {
                server_version: "0.0.1".into(),
                capabilities: vec!["interactive".into()],
            },
            "welcome",
        ),
        (
            ServerMessageV2::ControlState {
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
            ServerMessageV2::BreakpointHit {
                id: "bp".into(),
                node: 0,
                message: "hit".into(),
            },
            "breakpoint_hit",
        ),
        (
            ServerMessageV2::CommandResult {
                request_id: Some("r1".into()),
                key: "k".into(),
                ok: false,
                error: Some("bad".into()),
            },
            "command_result",
        ),
        (
            ServerMessageV2::Recording {
                events: vec![MonitorEvent::TreeTickStarted { sequence: 1 }],
            },
            "recording",
        ),
        (
            ServerMessageV2::Error {
                code: "x".into(),
                message: "y".into(),
            },
            "error",
        ),
    ];
    for (message, tag) in messages {
        let envelope = ServerEnvelopeV2 {
            protocol_version: PROTOCOL_VERSION_V2,
            message,
        };
        let value = serde_json::to_value(&envelope).unwrap();
        assert_eq!(value["protocol_version"], 2);
        assert_eq!(value["message"]["type"], tag);
        let back: ServerEnvelopeV2 = serde_json::from_value(value).unwrap();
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
fn v2_schema_is_versioned_and_covers_interactive_messages() {
    let schema = protocol_schema_v2();
    assert_eq!(schema["protocol_version"], 2);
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
