use playact2::*;

#[test]
fn async_sequence_and_fallback_are_registered_aliases() {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    for name in ["AsyncSequence", "AsyncFallback"] {
        assert!(factory.contains(name), "missing {name}");
        assert_eq!(factory.manifest(name).unwrap().kind, NodeKind::Control);
    }

    let sequence_def = TreeDefinition::new(
        "Main",
        NodeDef::new("AsyncSequence").with_child(NodeDef::new("AlwaysSuccess")),
    );
    let mut tree = factory.instantiate_tree(&sequence_def).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);

    let fallback_def = TreeDefinition::new(
        "Main",
        NodeDef::new("AsyncFallback")
            .with_child(NodeDef::new("AlwaysFailure"))
            .with_child(NodeDef::new("AlwaysSuccess")),
    );
    let mut tree = factory.instantiate_tree(&fallback_def).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}
