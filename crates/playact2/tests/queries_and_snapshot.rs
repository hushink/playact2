use playact2::*;

fn sample_tree() -> Tree {
    TreeBuilder::new()
        .build(
            seq()
                .named("root")
                .child(always_success().named("a"))
                .child(inverter().named("inv").child(always_failure().named("f")))
                .child(condition_fn("c", |_ctx| Ok(Status::Success))),
        )
        .unwrap()
}

#[test]
fn nodes_by_kind_and_nodes_where_filter_in_slot_order() {
    let tree = sample_tree();
    let a = tree.node_id("root/a").unwrap();
    let f = tree.node_id("root/inv/f").unwrap();
    let inv = tree.node_id("root/inv").unwrap();
    let c = tree.node_id("root/c").unwrap();

    assert_eq!(tree.nodes_by_kind(NodeKind::Action), vec![a, f]);
    assert_eq!(tree.nodes_by_kind(NodeKind::Condition), vec![c]);
    assert_eq!(tree.nodes_by_kind(NodeKind::Decorator), vec![inv]);

    let mut visited = 0usize;
    let matched = tree.nodes_where(|node| {
        visited += 1;
        node.kind == NodeKind::Decorator || node.name == "f"
    });
    assert_eq!(matched, vec![inv, f]);
    assert_eq!(visited, tree.node_count());

    assert!(
        tree.nodes_where(|node| node.full_path.contains("missing"))
            .is_empty()
    );
}

#[test]
fn blackboard_snapshot_get_as_returns_typed_references() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<u32>::new("count"), 7).unwrap();
    bb.set(&Key::<String>::new("name"), "task".to_string())
        .unwrap();
    let snapshot = bb.snapshot();

    assert_eq!(snapshot.get_as::<u32>("count"), Some(&7));
    assert_eq!(
        snapshot.get_as::<String>("name").map(String::as_str),
        Some("task")
    );
    assert_eq!(snapshot.get_as::<String>("count"), None);
    assert_eq!(snapshot.get_as::<u32>("missing"), None);
}
