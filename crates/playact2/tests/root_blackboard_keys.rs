use playact2::*;

#[test]
fn port_pointer_strips_root_prefix() {
    assert_eq!(resolve_port_pointer("{@value}", "p"), Some("value"));
    assert_eq!(
        resolve_port_pointer("{@nested_key}", "p"),
        Some("nested_key")
    );
    assert_eq!(resolve_port_pointer("{=}", "p"), Some("p"));
    assert_eq!(resolve_port_pointer("plain", "p"), None);
    // A bare "@" is not a root key reference.
    assert_eq!(resolve_port_pointer("{@}", "p"), Some("@"));
}

#[test]
fn blackboard_resolves_root_prefix_on_every_api() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<u32>::new("@count"), 1).unwrap();
    assert_eq!(bb.get(&Key::<u32>::new("count")).unwrap(), Some(1));
    assert_eq!(bb.get(&Key::<u32>::new("@count")).unwrap(), Some(1));
    assert!(bb.contains("@count"));
    assert!(bb.contains("count"));
    assert_eq!(bb.sequence_id("@count"), bb.sequence_id("count"));
    assert!(
        bb.get_stamped(&Key::<u32>::new("@count"))
            .unwrap()
            .is_some()
    );

    bb.set(&Key::<u32>::new("count"), 2).unwrap();
    assert_eq!(bb.get(&Key::<u32>::new("@count")).unwrap(), Some(2));
    assert_eq!(bb.keys(), vec!["count".to_string()]);

    assert!(bb.copy_entry("@count", "@copy").unwrap());
    assert_eq!(bb.get(&Key::<u32>::new("copy")).unwrap(), Some(2));
    assert_eq!(bb.remove(&Key::<u32>::new("@copy")).unwrap(), Some(2));
    assert!(!bb.contains("copy"));

    assert!(bb.unset("@count"));
    assert!(!bb.contains("count"));
}

#[test]
fn builtin_nodes_resolve_root_prefix_keys() {
    let mut tree = TreeBuilder::new()
        .build(node(SetBlackboard::new("@target", "42")))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard()
            .get(&Key::<String>::new("target"))
            .unwrap(),
        Some("42".to_string())
    );
    assert_eq!(
        tree.blackboard()
            .get(&Key::<String>::new("@target"))
            .unwrap(),
        Some("42".to_string())
    );

    let mut tree = TreeBuilder::new()
        .build(node(UnsetBlackboard::new("@target")))
        .unwrap();
    tree.blackboard_mut()
        .set(&Key::<String>::new("target"), "x".to_string())
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert!(!tree.blackboard().contains("target"));
}

#[test]
fn factory_resolves_root_prefix_port_pointer_in_builtin_ports() {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    let node = factory
        .build_with_ports(
            "SetBlackboard",
            &[
                PortValueDef {
                    port: "value".into(),
                    value: "{@source}".into(),
                },
                PortValueDef {
                    port: "output_key".into(),
                    value: "copy".into(),
                },
            ],
        )
        .unwrap();
    let mut tree = TreeBuilder::new()
        .build(NodeBuilder::from_boxed(node, "set".into()))
        .unwrap();
    tree.blackboard_mut()
        .set(&Key::<String>::new("source"), "from root".to_string())
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard().get(&Key::<String>::new("copy")).unwrap(),
        Some("from root".to_string())
    );
}
