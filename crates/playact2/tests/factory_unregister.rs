use playact2::*;

#[test]
fn unregister_removes_node_registration_and_allows_reregistration() {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    assert!(factory.contains("AlwaysSuccess"));
    assert!(factory.manifest("AlwaysSuccess").is_some());
    assert!(
        factory
            .node_models()
            .iter()
            .any(|model| model.id == "AlwaysSuccess")
    );

    assert!(factory.unregister("AlwaysSuccess"));
    assert!(!factory.unregister("AlwaysSuccess"));
    assert!(!factory.contains("AlwaysSuccess"));
    assert!(factory.manifest("AlwaysSuccess").is_none());
    assert!(
        !factory
            .node_models()
            .iter()
            .any(|model| model.id == "AlwaysSuccess")
    );
    let err = match factory.build("AlwaysSuccess") {
        Ok(_) => panic!("expected unknown node error"),
        Err(err) => err,
    };
    assert!(err.to_string().contains("AlwaysSuccess"), "{err}");
    let def = TreeDefinition::new("Main", NodeDef::new("AlwaysSuccess"));
    assert!(factory.instantiate_tree(&def).is_err());

    factory.register::<AlwaysSuccess>().unwrap();
    assert!(factory.contains("AlwaysSuccess"));
    let tree = factory.instantiate_tree(&def).unwrap();
    assert_eq!(tree.node_count(), 1);
}

#[test]
fn unregister_tree_definition_removes_subtree_resolution() {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    factory
        .register_tree_definition(TreeDefinition::new("Sub", NodeDef::new("AlwaysSuccess")))
        .unwrap();
    assert!(factory.tree_definition("Sub").is_some());
    let def = TreeDefinition::new("Main", NodeDef::subtree_ref("Sub"));
    assert!(factory.instantiate_tree(&def).is_ok());

    assert!(factory.unregister_tree_definition("Sub"));
    assert!(!factory.unregister_tree_definition("Sub"));
    assert!(factory.tree_definition("Sub").is_none());
    let err = factory.instantiate_tree(&def).unwrap_err();
    assert!(err.to_string().contains("Sub"), "{err}");

    factory
        .register_tree_definition(TreeDefinition::new("Sub", NodeDef::new("AlwaysFailure")))
        .unwrap();
    assert!(factory.instantiate_tree(&def).is_ok());
}
