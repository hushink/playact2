use playact2_monitor::*;

#[test]
fn audit_protocol_messages_roundtrip_and_schema_covers_them() {
    let client = ClientEnvelope {
        protocol_version: PROTOCOL_VERSION,
        message: ClientMessage::GetAuditRecording,
    };
    let value = serde_json::to_value(&client).unwrap();
    assert_eq!(value["message"]["type"], "get_audit_recording");
    assert_eq!(
        serde_json::from_value::<ClientEnvelope>(value).unwrap(),
        client
    );

    let toggle = ClientEnvelope {
        protocol_version: PROTOCOL_VERSION,
        message: ClientMessage::SetEventTimestamps { enabled: true },
    };
    let value = serde_json::to_value(&toggle).unwrap();
    assert_eq!(value["message"]["type"], "set_event_timestamps");
    assert_eq!(
        serde_json::from_value::<ClientEnvelope>(value).unwrap(),
        toggle
    );

    let recording = AuditRecording {
        initial_tree: None,
        initial_blackboard: None,
        events: vec![RecordedMonitorEvent {
            elapsed_us: 100,
            tick_duration_us: Some(50),
            event: MonitorEvent::TreeTickStarted { sequence: 1 },
        }],
        commands: vec![ControlAuditRecord {
            elapsed_us: 10,
            action: ControlAuditAction::Pause,
        }],
    };
    for (message, tag) in [
        (
            ServerMessage::AuditRecording {
                recording: recording.clone(),
            },
            "audit_recording",
        ),
        (ServerMessage::Heartbeat { elapsed_ms: 25 }, "heartbeat"),
        (
            ServerMessage::TimestampedEvent {
                record: RecordedMonitorEvent {
                    elapsed_us: 5,
                    tick_duration_us: None,
                    event: MonitorEvent::TreeTickStarted { sequence: 2 },
                },
            },
            "timestamped_event",
        ),
        (
            ServerMessage::EventTimestamps { enabled: true },
            "event_timestamps",
        ),
    ] {
        let envelope = ServerEnvelope {
            protocol_version: PROTOCOL_VERSION,
            message,
        };
        let value = serde_json::to_value(&envelope).unwrap();
        assert_eq!(value["message"]["type"], tag);
        let back: ServerEnvelope = serde_json::from_value(value).unwrap();
        assert_eq!(back, envelope);
    }

    let schema = serde_json::to_string(&protocol_schema()).unwrap();
    for needle in [
        "get_audit_recording",
        "set_event_timestamps",
        "audit_recording",
        "timestamped_event",
        "heartbeat",
        "elapsed_us",
        "tick_duration_us",
    ] {
        assert!(schema.contains(needle), "schema missing {needle}");
    }
    assert!(CAPABILITIES.contains(&"audit_recording"));
    assert!(CAPABILITIES.contains(&"event_timestamps"));
    assert!(CAPABILITIES.contains(&"heartbeat"));
}
