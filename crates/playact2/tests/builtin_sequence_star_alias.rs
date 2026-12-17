use playact2::*;

#[test]
fn sequence_star_alias_is_registered_with_sequence_with_memory_manifest() {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    assert!(factory.contains("SequenceStar"));
    let alias = factory.manifest("SequenceStar").unwrap();
    let original = factory.manifest("SequenceWithMemory").unwrap();
    assert_eq!(alias.name, "SequenceStar");
    assert_eq!(alias.kind, original.kind);
    assert_eq!(alias.ports.len(), original.ports.len());

    assert!(factory.build_with_ports("SequenceStar", &[]).is_ok());
    let def = TreeDefinition::new(
        "Main",
        NodeDef::new("SequenceStar")
            .with_child(NodeDef::new("AlwaysSuccess"))
            .with_child(NodeDef::new("AlwaysSuccess")),
    );
    let mut tree = factory.instantiate_tree(&def).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}
