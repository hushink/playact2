use playact2::*;
use playact2_monitor::*;

fn build_replacement_tree(xml: String) -> Result<Tree, String> {
    let def = match xml.as_str() {
        "two" => TreeDefinition::new(
            "NewTree",
            NodeDef::new("Sequence")
                .with_instance_name("new_root")
                .with_child(
                    NodeDef::new("Sleep")
                        .with_instance_name("wait")
                        .with_port("msec", "0"),
                ),
        ),
        other => return Err(format!("unknown definition '{other}'")),
    };
    let mut factory = Factory::new();
    factory.register_builtins().map_err(|err| err.to_string())?;
    factory
        .instantiate_tree(&def)
        .map_err(|err| err.to_string())
}

#[test]
fn tree_replacement_protocol_round_trip_and_schema() {
    assert!(CAPABILITIES.contains(&"tree_replacement"));
    let schema = protocol_schema().to_string();
    for expected in ["replace_tree_definition", "get_port_values"] {
        assert!(schema.contains(expected), "schema missing {expected}");
    }
    let message = ClientMessage::ReplaceTreeDefinition {
        request_id: Some("r1".into()),
        xml: "<root/>".into(),
        preserve_blackboard: true,
    };
    let json = serde_json::to_value(&message).unwrap();
    assert_eq!(json["type"], "replace_tree_definition");
    assert_eq!(json["request_id"], "r1");
    assert_eq!(json["xml"], "<root/>");
    assert_eq!(json["preserve_blackboard"], true);
    let back: ClientMessage = serde_json::from_value(json).unwrap();
    assert_eq!(back, message);

    let get_ports = ClientMessage::GetPortValues;
    assert_eq!(
        serde_json::to_value(&get_ports).unwrap()["type"],
        "get_port_values"
    );
}

#[test]
fn queued_tree_replacement_updates_tree_and_monitor_state() {
    let monitor = Monitor::new();
    monitor.set_tree_rebuilder(build_replacement_tree);
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(sleep(0).named("old"))
        .unwrap();
    tree.set_blackboard(&Key::<i32>::new("hp"), 7).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert!(!monitor.resolved_ports_snapshot().is_empty());

    let mut control = monitor.subscribe_control();
    while control.try_recv().is_ok() {}
    assert!(monitor.queue_replace_tree(Some("req-1".into()), "two", true));
    monitor.apply_pending_commands(&mut tree);

    let mut result = None;
    while let Ok(notification) = control.try_recv() {
        if let ControlNotification::CommandResult(info) = notification {
            result = Some(info);
        }
    }
    let result = result.expect("command result");
    assert_eq!(result.request_id.as_deref(), Some("req-1"));
    assert_eq!(result.key, "tree");
    assert!(result.ok, "{result:?}");

    assert_eq!(
        tree.blackboard().get(&Key::<i32>::new("hp")).unwrap(),
        Some(7)
    );
    let snapshot = tree.tree_snapshot();
    assert_eq!(snapshot.nodes.len(), 2);
    assert!(snapshot.nodes.iter().any(|node| node.name == "new_root"));
    assert!(monitor.resolved_ports_snapshot().is_empty());
    assert_eq!(
        monitor
            .tree_metadata_snapshot()
            .and_then(|metadata| metadata.tree_id),
        Some("NewTree".to_string())
    );
    assert_eq!(
        monitor
            .tree_snapshot()
            .unwrap()
            .nodes
            .iter()
            .map(|node| node.name.as_str())
            .collect::<Vec<_>>(),
        vec!["new_root", "wait"]
    );
    assert_eq!(monitor.blackboard_snapshot().entries.len(), 1);
}

#[test]
fn tree_replacement_failure_keeps_old_tree() {
    let monitor = Monitor::new();
    monitor.set_tree_rebuilder(build_replacement_tree);
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(always_success().named("old"))
        .unwrap();
    let mut control = monitor.subscribe_control();
    while control.try_recv().is_ok() {}
    assert!(monitor.queue_replace_tree(Some("bad".into()), "missing", false));
    monitor.apply_pending_commands(&mut tree);
    let result = loop {
        match control.try_recv() {
            Ok(ControlNotification::CommandResult(info)) => break info,
            Ok(_) => {}
            Err(_) => panic!("missing command result"),
        }
    };
    assert!(!result.ok);
    assert!(result.error.unwrap_or_default().contains("unknown definition"));
    assert_eq!(tree.tree_snapshot().nodes[0].name, "old");

    let no_rebuilder = Monitor::new();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(no_rebuilder.observer()))
        .build(always_success().named("old"))
        .unwrap();
    let mut control = no_rebuilder.subscribe_control();
    while control.try_recv().is_ok() {}
    assert!(no_rebuilder.queue_replace_tree(None, "two", false));
    no_rebuilder.apply_pending_commands(&mut tree);
    let result = loop {
        match control.try_recv() {
            Ok(ControlNotification::CommandResult(info)) => break info,
            Ok(_) => {}
            Err(_) => panic!("missing command result"),
        }
    };
    assert!(!result.ok);
    assert!(result.error.unwrap_or_default().contains("tree rebuilder"));
}
