use std::net::SocketAddr;

use playact2::{
    Blackboard, BlackboardChange, Key, NodeErrorEvent, NodeId, NodeKind, NodeSnapshot, NodeState,
    NodeStateChange, ObserverEvent, TreeSnapshot, ValueView,
};
use playact2_monitor::*;

#[test]
fn client_envelope_round_trip_and_json_shape() {
    let env = ClientEnvelope {
        protocol_version: PROTOCOL_VERSION,
        message: ClientMessage::Hello {
            token: Some("secret".into()),
        },
    };
    let json = serde_json::to_value(&env).unwrap();
    assert_eq!(json["protocol_version"], 1);
    assert_eq!(json["message"]["type"], "hello");
    assert_eq!(json["message"]["token"], "secret");
    let back: ClientEnvelope = serde_json::from_value(json).unwrap();
    assert_eq!(back, env);

    for (message, tag) in [
        (ClientMessage::GetTree, "get_tree"),
        (ClientMessage::GetBlackboard, "get_blackboard"),
    ] {
        let env = ClientEnvelope {
            protocol_version: PROTOCOL_VERSION,
            message: message.clone(),
        };
        let json = serde_json::to_value(&env).unwrap();
        assert_eq!(json["message"]["type"], tag);
        assert_eq!(serde_json::from_value::<ClientEnvelope>(json).unwrap(), env);
    }
}

#[test]
fn server_messages_round_trip_and_json_shape() {
    let messages = vec![
        ServerMessage::Welcome {
            server_version: "0.0.1".into(),
            capabilities: vec!["tree_snapshot".into()],
        },
        ServerMessage::TreeSnapshot {
            tree: MonitorTreeSnapshot {
                root: 0,
                nodes: vec![MonitorNodeSnapshot {
                    id: 0,
                    name: "root".into(),
                    full_path: "root".into(),
                    kind: MonitorNodeKind::Control,
                    state: MonitorNodeState::Running,
                    children: vec![1],
                }],
            },
        },
        ServerMessage::BlackboardSnapshot {
            blackboard: MonitorBlackboardSnapshot {
                entries: vec![MonitorBlackboardEntry {
                    key: "count".into(),
                    value: MonitorValue {
                        type_name: "u32".into(),
                        value: Some(serde_json::json!(7)),
                    },
                }],
            },
        },
        ServerMessage::Event {
            event: MonitorEvent::NodeStateChanged {
                node: 0,
                old: MonitorNodeState::Idle,
                new: MonitorNodeState::Running,
                tick_seq: 1,
            },
        },
        ServerMessage::Error {
            code: "unauthorized".into(),
            message: "bad token".into(),
        },
    ];

    for message in &messages {
        let env = ServerEnvelope {
            protocol_version: PROTOCOL_VERSION,
            message: message.clone(),
        };
        let json = serde_json::to_value(&env).unwrap();
        assert_eq!(json["protocol_version"], 1);
        let back: ServerEnvelope = serde_json::from_value(json).unwrap();
        assert_eq!(&back.message, message);
    }

    let welcome = serde_json::to_value(ServerEnvelope {
        protocol_version: PROTOCOL_VERSION,
        message: ServerMessage::Welcome {
            server_version: "0.0.1".into(),
            capabilities: vec![],
        },
    })
    .unwrap();
    assert_eq!(welcome["message"]["type"], "welcome");

    let event = serde_json::to_value(ServerEnvelope {
        protocol_version: PROTOCOL_VERSION,
        message: ServerMessage::Event {
            event: MonitorEvent::BlackboardChanged {
                key: "x".into(),
                change: MonitorBlackboardChange::Written {
                    value: MonitorValue {
                        type_name: "u32".into(),
                        value: Some(serde_json::json!(5)),
                    },
                },
            },
        },
    })
    .unwrap();
    assert_eq!(event["message"]["type"], "event");
    assert_eq!(event["message"]["event"]["type"], "blackboard_changed");
    assert_eq!(event["message"]["event"]["change"]["kind"], "written");
}

#[test]
fn monitor_event_variants_round_trip() {
    let events = vec![
        MonitorEvent::NodeStateChanged {
            node: 1,
            old: MonitorNodeState::Idle,
            new: MonitorNodeState::Failure,
            tick_seq: 4,
        },
        MonitorEvent::TreeTickStarted { sequence: 4 },
        MonitorEvent::TreeTickFinished {
            sequence: 4,
            root_state: MonitorNodeState::Failure,
        },
        MonitorEvent::BlackboardChanged {
            key: "k".into(),
            change: MonitorBlackboardChange::Removed,
        },
        MonitorEvent::NodeError {
            node: 2,
            message: "boom".into(),
        },
    ];
    for event in events {
        let json = serde_json::to_string(&event).unwrap();
        let back: MonitorEvent = serde_json::from_str(&json).unwrap();
        assert_eq!(back, event);
    }
}

#[test]
fn core_tree_and_blackboard_snapshots_convert_to_wire_types() {
    let core_tree = TreeSnapshot {
        root: NodeId::new(0),
        nodes: vec![NodeSnapshot {
            id: NodeId::new(0),
            name: "root".into(),
            full_path: "root".into(),
            kind: NodeKind::Control,
            state: NodeState::Success,
            children: vec![NodeId::new(1)],
        }],
    };
    let wire: MonitorTreeSnapshot = core_tree.into();
    assert_eq!(wire.root, 0);
    assert_eq!(wire.nodes[0].kind, MonitorNodeKind::Control);
    assert_eq!(wire.nodes[0].state, MonitorNodeState::Success);
    assert_eq!(wire.nodes[0].children, vec![1]);

    let mut blackboard = Blackboard::new();
    blackboard.set(&Key::<u32>::new("count"), 7).unwrap();
    blackboard
        .set(&Key::<String>::new("label"), "hi".to_string())
        .unwrap();
    blackboard.set(&Key::<f64>::new("ratio"), 1.5).unwrap();
    blackboard.set(&Key::<bool>::new("flag"), true).unwrap();
    let wire_bb: MonitorBlackboardSnapshot = blackboard.snapshot().into();
    let keys: Vec<&str> = wire_bb.entries.iter().map(|e| e.key.as_str()).collect();
    assert_eq!(keys, vec!["count", "flag", "label", "ratio"]);
    let count = wire_bb.entries.iter().find(|e| e.key == "count").unwrap();
    assert_eq!(count.value.value, Some(serde_json::json!(7)));
    assert!(count.value.type_name.contains("u32"));
    let label = wire_bb.entries.iter().find(|e| e.key == "label").unwrap();
    assert_eq!(label.value.value, Some(serde_json::json!("hi")));
    let ratio = wire_bb.entries.iter().find(|e| e.key == "ratio").unwrap();
    assert_eq!(ratio.value.value, Some(serde_json::json!(1.5)));
    let flag = wire_bb.entries.iter().find(|e| e.key == "flag").unwrap();
    assert_eq!(flag.value.value, Some(serde_json::json!(true)));

    #[derive(Clone)]
    struct Custom(u8);
    let mut bb2 = Blackboard::new();
    bb2.set(&Key::<Custom>::new("custom"), Custom(1)).unwrap();
    let wire_custom: MonitorBlackboardSnapshot = bb2.snapshot().into();
    assert_eq!(wire_custom.entries[0].value.value, None);
    assert!(wire_custom.entries[0].value.type_name.contains("Custom"));
}

#[test]
fn core_observer_events_convert_to_wire_events() {
    assert_eq!(
        MonitorEvent::from(ObserverEvent::NodeStateChanged(NodeStateChange {
            node: NodeId::new(2),
            old: NodeState::Idle,
            new: NodeState::Running,
            tick_seq: 5,
        })),
        MonitorEvent::NodeStateChanged {
            node: 2,
            old: MonitorNodeState::Idle,
            new: MonitorNodeState::Running,
            tick_seq: 5,
        }
    );
    assert_eq!(
        MonitorEvent::from(ObserverEvent::TreeTickStarted { sequence: 3 }),
        MonitorEvent::TreeTickStarted { sequence: 3 }
    );
    assert_eq!(
        MonitorEvent::from(ObserverEvent::TreeTickFinished {
            sequence: 3,
            root_state: NodeState::Success,
        }),
        MonitorEvent::TreeTickFinished {
            sequence: 3,
            root_state: MonitorNodeState::Success,
        }
    );
    assert_eq!(
        MonitorEvent::from(ObserverEvent::NodeError(NodeErrorEvent {
            node: NodeId::new(1),
            message: "boom".into(),
        })),
        MonitorEvent::NodeError {
            node: 1,
            message: "boom".into(),
        }
    );
    assert_eq!(
        MonitorEvent::from(ObserverEvent::BlackboardChanged(BlackboardChange::written(
            "x",
            ValueView::new(5u32),
        ))),
        MonitorEvent::BlackboardChanged {
            key: "x".into(),
            change: MonitorBlackboardChange::Written {
                value: MonitorValue {
                    type_name: std::any::type_name::<u32>().into(),
                    value: Some(serde_json::json!(5)),
                },
            },
        }
    );
    assert_eq!(
        MonitorEvent::from(ObserverEvent::BlackboardChanged(BlackboardChange::removed(
            "x"
        ))),
        MonitorEvent::BlackboardChanged {
            key: "x".into(),
            change: MonitorBlackboardChange::Removed,
        }
    );
}

#[test]
fn protocol_schema_covers_messages() {
    let schema = protocol_schema();
    assert_eq!(schema["protocol_version"], 1);
    assert!(schema.get("capabilities").is_some());
    assert!(schema.get("client").is_some());
    assert!(schema.get("server").is_some());
    let text = schema.to_string();
    assert!(
        text.contains("json-schema.org"),
        "missing $schema in {text}"
    );
    for needle in [
        "protocol_version",
        "hello",
        "get_tree",
        "get_blackboard",
        "pause",
        "add_breakpoint",
        "set_blackboard",
        "get_recording",
        "welcome",
        "control_state",
        "breakpoint_hit",
        "command_result",
        "recording",
        "tree_snapshot",
        "blackboard_snapshot",
        "node_state_changed",
        "blackboard_changed",
    ] {
        assert!(text.contains(needle), "schema missing {needle}");
    }
}

#[test]
fn server_config_requires_token_for_non_loopback() {
    let non_loopback = SocketAddr::from(([0, 0, 0, 0], 1667));
    let err = MonitorServerConfig::new(non_loopback, None).unwrap_err();
    assert!(matches!(err, MonitorError::TokenRequired { .. }));

    assert!(MonitorServerConfig::new(non_loopback, Some(String::new())).is_err());
    assert!(MonitorServerConfig::new(non_loopback, Some("secret".into())).is_ok());
    assert!(MonitorServerConfig::new(SocketAddr::from(([127, 0, 0, 1], 1667)), None).is_ok());
    assert_eq!(
        MonitorServerConfig::loopback(1667).bind_addr(),
        SocketAddr::from(([127, 0, 0, 1], 1667))
    );
}
