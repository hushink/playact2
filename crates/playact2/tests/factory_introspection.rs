use playact2::*;

#[test]
fn registered_names_are_sorted_and_track_registration_changes() {
    let mut factory = Factory::new();
    assert!(factory.registered_names().is_empty());
    factory.register_builtins().unwrap();

    let names = factory.registered_names();
    assert!(names.windows(2).all(|pair| pair[0] <= pair[1]));
    assert!(names.contains(&"AlwaysSuccess"));
    assert!(names.contains(&"AsyncSequence"));

    assert!(factory.unregister("AlwaysSuccess"));
    assert!(!factory.registered_names().contains(&"AlwaysSuccess"));
    factory.register::<AlwaysSuccess>().unwrap();
    assert!(factory.registered_names().contains(&"AlwaysSuccess"));
}

#[test]
fn tree_definition_ids_are_sorted_and_track_registration_changes() {
    let mut factory = Factory::new();
    assert!(factory.tree_definition_ids().is_empty());
    factory
        .register_tree_definition(TreeDefinition::new("Z", NodeDef::new("AlwaysSuccess")))
        .unwrap();
    factory
        .register_tree_definition(TreeDefinition::new("A", NodeDef::new("AlwaysFailure")))
        .unwrap();
    assert_eq!(factory.tree_definition_ids(), vec!["A", "Z"]);
    assert!(factory.unregister_tree_definition("Z"));
    assert_eq!(factory.tree_definition_ids(), vec!["A"]);
}
