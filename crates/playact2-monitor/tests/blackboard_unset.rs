use playact2::*;
use playact2_monitor::*;
use serde_json::json;

fn drain_control(
    rx: &mut tokio::sync::broadcast::Receiver<ControlNotification>,
) -> Vec<ControlNotification> {
    std::iter::from_fn(|| rx.try_recv().ok()).collect()
}

#[test]
fn queued_blackboard_unset_removes_entry_and_reports_result() {
    let monitor = Monitor::new();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(always_success())
        .unwrap();
    tree.blackboard_mut()
        .set(&Key::<u32>::new("temp"), 9)
        .unwrap();
    monitor.set_tree_snapshot(tree.tree_snapshot());
    monitor.set_blackboard_snapshot(tree.blackboard_snapshot());
    let mut rx = monitor.subscribe_control();

    monitor.queue_blackboard_unset(Some("d1".into()), "temp");
    monitor.apply_pending_commands(&mut tree);
    assert!(!tree.blackboard().contains("temp"));
    assert!(monitor.blackboard_snapshot().entries.is_empty());
    let notes = drain_control(&mut rx);
    assert!(
        notes.contains(&ControlNotification::CommandResult(CommandResultInfo {
            request_id: Some("d1".into()),
            key: "temp".into(),
            ok: true,
            error: None,
        }))
    );

    monitor.queue_blackboard_unset(Some("d2".into()), "temp");
    monitor.apply_pending_commands(&mut tree);
    let notes = drain_control(&mut rx);
    assert!(notes.iter().any(|n| matches!(
        n,
        ControlNotification::CommandResult(result)
            if result.request_id.as_deref() == Some("d2")
                && !result.ok
                && result.error.as_deref().is_some_and(|e| e.contains("does not exist"))
    )));
}

#[test]
fn unset_blackboard_message_wire_format_and_schema() {
    let envelope = ClientEnvelopeV2 {
        protocol_version: PROTOCOL_VERSION_V2,
        message: ClientMessageV2::UnsetBlackboard {
            request_id: Some("r1".into()),
            key: "temp".into(),
        },
    };
    let value = serde_json::to_value(&envelope).unwrap();
    assert_eq!(value["protocol_version"], 2);
    assert_eq!(value["message"]["type"], "unset_blackboard");
    assert_eq!(value["message"]["request_id"], "r1");
    assert_eq!(value["message"]["key"], "temp");
    let back: ClientEnvelopeV2 = serde_json::from_value(value).unwrap();
    assert_eq!(back, envelope);
    assert_eq!(
        serde_json::to_value(ClientMessageV2::UnsetBlackboard {
            request_id: None,
            key: "k".into(),
        })
        .unwrap(),
        json!({"type": "unset_blackboard", "key": "k"})
    );
    let schema = protocol_schema_v2().to_string();
    assert!(schema.contains("unset_blackboard"), "{schema}");
}
