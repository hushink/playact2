use playact2::*;
use playact2_monitor::*;
use serde_json::json;

#[test]
fn multi_monitor_keeps_per_tree_state_isolated() {
    let multi = MultiMonitor::new();
    let alpha = multi.add_tree("alpha");
    let beta = multi.add_tree("beta");
    let alpha_again = multi.add_tree("alpha");
    assert_eq!(
        multi.tree_names(),
        vec!["alpha".to_string(), "beta".to_string()]
    );
    assert!(multi.monitor("alpha").is_some());
    assert!(multi.monitor("missing").is_none());
    assert!(multi.observer("missing").is_none());

    // add_tree on an existing name returns the same monitor.
    alpha_again.set_blackboard_snapshot({
        let mut bb = Blackboard::new();
        bb.set(&Key::<u32>::new("value"), 1).unwrap();
        bb.snapshot()
    });
    let snapshot = alpha.blackboard_snapshot();
    assert_eq!(snapshot.entries[0].value.value.as_ref(), Some(&json!(1)));
    let _ = beta;

    let mut tree_a = TreeBuilder::new()
        .with_observer(Box::new(multi.observer("alpha").unwrap()))
        .build(
            seq()
                .named("a_root")
                .child(always_success().named("a_leaf")),
        )
        .unwrap();
    let mut tree_b = TreeBuilder::new()
        .with_observer(Box::new(multi.observer("beta").unwrap()))
        .build(always_success().named("b_root"))
        .unwrap();

    assert_eq!(
        alpha
            .tree_snapshot()
            .unwrap()
            .nodes
            .iter()
            .map(|node| node.name.as_str())
            .collect::<Vec<_>>(),
        vec!["a_root", "a_leaf"]
    );
    assert_eq!(
        beta.tree_snapshot()
            .unwrap()
            .nodes
            .iter()
            .map(|node| node.name.as_str())
            .collect::<Vec<_>>(),
        vec!["b_root"]
    );

    tree_a
        .set_blackboard(&Key::<u32>::new("progress"), 10)
        .unwrap();
    tree_b
        .set_blackboard(&Key::<u32>::new("progress"), 20)
        .unwrap();
    let progress = |monitor: &Monitor| {
        monitor
            .blackboard_snapshot()
            .entries
            .into_iter()
            .find(|entry| entry.key == "progress")
            .and_then(|entry| entry.value.value)
            .and_then(|value| value.as_u64())
    };
    assert_eq!(progress(&alpha), Some(10));
    assert_eq!(progress(&beta), Some(20));

    assert_eq!(tree_a.tick_once().unwrap(), NodeState::Success);
    assert_eq!(tree_b.tick_once().unwrap(), NodeState::Success);
}

#[test]
fn multi_monitor_insert_replace_and_remove() {
    let multi = MultiMonitor::new();
    assert!(multi.insert_tree("gamma", Monitor::new()).is_none());
    assert!(multi.monitor("gamma").is_some());
    assert!(multi.insert_tree("gamma", Monitor::new()).is_some());
    assert!(multi.remove_tree("gamma").is_some());
    assert!(multi.monitor("gamma").is_none());
    assert!(multi.tree_names().is_empty());
}

#[test]
fn multi_tree_protocol_messages_round_trip() {
    let cases = [
        (ClientMessage::ListTrees, "list_trees"),
        (
            ClientMessage::SelectTree {
                tree: "npc-1".into(),
            },
            "select_tree",
        ),
    ];
    for (message, tag) in cases {
        let envelope = ClientEnvelope {
            protocol_version: PROTOCOL_VERSION,
            message,
        };
        let json = serde_json::to_value(&envelope).unwrap();
        assert_eq!(json["message"]["type"], tag);
        let back: ClientEnvelope = serde_json::from_value(json).unwrap();
        assert_eq!(back, envelope);
    }
    let select = ClientEnvelope {
        protocol_version: PROTOCOL_VERSION,
        message: ClientMessage::SelectTree {
            tree: "npc-1".into(),
        },
    };
    let select_json = serde_json::to_value(&select).unwrap();
    assert_eq!(select_json["message"]["tree"], "npc-1");

    let server_messages = [
        (
            ServerMessage::TreeList {
                trees: vec!["a".into(), "b".into()],
            },
            "tree_list",
        ),
        (
            ServerMessage::TreeSelected { tree: "a".into() },
            "tree_selected",
        ),
    ];
    for (message, tag) in server_messages {
        let envelope = ServerEnvelope {
            protocol_version: PROTOCOL_VERSION,
            message: message.clone(),
        };
        let json = serde_json::to_value(&envelope).unwrap();
        assert_eq!(json["message"]["type"], tag);
        let back: ServerEnvelope = serde_json::from_value(json).unwrap();
        assert_eq!(back.message, message);
    }

    let schema = protocol_schema().to_string();
    for needle in ["list_trees", "select_tree", "tree_list", "tree_selected"] {
        assert!(schema.contains(needle), "schema missing {needle}");
    }
}
