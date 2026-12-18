use playact2::{Factory, NodeDef, NodeKind, NodeState, TreeBuilder, TreeDefinition};

fn factory() -> Factory {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    factory
}

#[test]
fn factory_resolves_registered_subtree_refs_with_subtree_wrapper() {
    let mut factory = factory();
    let sub = TreeDefinition::new(
        "Sub",
        NodeDef::new("Sequence").with_child(NodeDef::new("AlwaysSuccess")),
    );
    factory.register_tree_definition(sub.clone()).unwrap();
    assert!(factory.tree_definition("Sub").is_some());
    assert!(factory.tree_definition("Missing").is_none());

    let main = TreeDefinition::new(
        "Main",
        NodeDef::new("Sequence").with_child(NodeDef::subtree_ref("Sub").with_instance_name("call")),
    );
    let tree = factory.instantiate_tree(&main).unwrap();
    assert_eq!(tree.node_count(), 4);
    let snapshot = tree.tree_snapshot();
    let wrapper = snapshot
        .nodes
        .iter()
        .find(|node| node.name == "call")
        .expect("SubTree wrapper node");
    assert_eq!(wrapper.kind, NodeKind::Decorator);
    assert_eq!(wrapper.full_path, "Sequence/call");
    assert!(
        tree.node_id("Sequence/call/Sequence/AlwaysSuccess")
            .is_some()
    );
}

#[test]
fn nested_and_shared_subtrees_execute() {
    let mut factory = factory();
    factory
        .register_tree_definition(TreeDefinition::new("Leaf", NodeDef::new("AlwaysSuccess")))
        .unwrap();
    factory
        .register_tree_definition(TreeDefinition::new(
            "Mid",
            NodeDef::new("Sequence")
                .with_child(NodeDef::subtree_ref("Leaf").with_instance_name("leaf")),
        ))
        .unwrap();
    let main = TreeDefinition::new(
        "Main",
        NodeDef::new("Sequence")
            .with_child(NodeDef::subtree_ref("Mid").with_instance_name("mid"))
            .with_child(NodeDef::subtree_ref("Leaf").with_instance_name("leaf2")),
    );
    let mut tree = factory.instantiate_tree(&main).unwrap();
    // Sequence(Main) + SubTree(mid) + Sequence(Mid) + SubTree(leaf) + AlwaysSuccess
    // + SubTree(leaf2) + AlwaysSuccess
    assert_eq!(tree.node_count(), 7);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert!(
        tree.node_id("Sequence/mid/Sequence/leaf/AlwaysSuccess")
            .is_some()
    );
    assert!(tree.node_id("Sequence/leaf2/AlwaysSuccess").is_some());
}

#[test]
fn subtree_ref_errors_for_unknown_duplicate_ports_and_cycles() {
    let mut factory = factory();
    let err = factory
        .instantiate_tree(&TreeDefinition::new(
            "Main",
            NodeDef::subtree_ref("Missing"),
        ))
        .unwrap_err();
    assert!(err.to_string().contains("Missing"), "{err}");
    assert!(err.to_string().contains("subtree"), "{err}");

    let sub = TreeDefinition::new("Sub", NodeDef::new("AlwaysSuccess"));
    factory.register_tree_definition(sub.clone()).unwrap();
    let err = factory.register_tree_definition(sub).unwrap_err();
    assert!(err.to_string().contains("already"), "{err}");

    let err = factory
        .instantiate_tree(&TreeDefinition::new(
            "Main",
            NodeDef::subtree_ref("Sub").with_port("target", "{x}"),
        ))
        .unwrap_err();
    assert!(err.to_string().contains("port"), "{err}");

    factory
        .register_tree_definition(TreeDefinition::new("A", NodeDef::subtree_ref("B")))
        .unwrap();
    factory
        .register_tree_definition(TreeDefinition::new("B", NodeDef::subtree_ref("A")))
        .unwrap();
    let err = factory
        .instantiate_tree(&TreeDefinition::new("Main", NodeDef::subtree_ref("A")))
        .unwrap_err();
    assert!(err.to_string().contains("recursive"), "{err}");
    assert!(
        err.to_string().contains('A') && err.to_string().contains('B'),
        "{err}"
    );

    factory
        .register_tree_definition(TreeDefinition::new("Self", NodeDef::subtree_ref("Self")))
        .unwrap();
    let err = factory
        .instantiate_tree(&TreeDefinition::new("Main", NodeDef::subtree_ref("Self")))
        .unwrap_err();
    assert!(err.to_string().contains("recursive"), "{err}");
}

#[test]
fn root_subtree_ref_and_builder_condition_compatibility() {
    let mut factory = factory();
    factory
        .register_tree_definition(TreeDefinition::new(
            "Root",
            NodeDef::new("Sequence")
                .with_child(NodeDef::new("AlwaysSuccess"))
                .with_child(NodeDef::new("AlwaysSuccess")),
        ))
        .unwrap();
    let mut tree = factory
        .instantiate_tree(&TreeDefinition::new("Main", NodeDef::subtree_ref("Root")))
        .unwrap();
    assert_eq!(tree.node_count(), 4);
    assert!(tree.node_id("Root/Sequence/AlwaysSuccess").is_some());
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);

    // Building a SubTreeRef directly through build_definition also works.
    let builder = factory
        .build_definition(&NodeDef::subtree_ref("Root"))
        .unwrap();
    let mut tree = TreeBuilder::new().build(builder).unwrap();
    assert_eq!(tree.node_count(), 4);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}
