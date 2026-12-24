use playact2::*;

#[derive(Debug, Default)]
struct CustomLeaf;

impl Node for CustomLeaf {
    fn tick(&mut self, _ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        Ok(Status::Success)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

#[test]
fn tree_builder_named_sets_tree_id_and_records_definition_metadata() {
    let tree = TreeBuilder::new()
        .named("Main")
        .build(
            seq()
                .named("root")
                .child(sleep(50).named("wait"))
                .child(always_success().named("ok")),
        )
        .unwrap();

    assert_eq!(tree.tree_id(), Some("Main"));
    let def = tree.to_tree_definition(false).unwrap();
    assert_eq!(def.id, "Main");
    assert_eq!(def.root.instance_name.as_deref(), Some("root"));
    assert!(matches!(
        &def.root.kind,
        NodeDefKind::Node { registration_name } if registration_name == "Sequence"
    ));
    assert_eq!(def.root.children.len(), 2);

    let sleep = &def.root.children[0];
    assert_eq!(sleep.instance_name.as_deref(), Some("wait"));
    assert!(matches!(
        &sleep.kind,
        NodeDefKind::Node { registration_name } if registration_name == "Sleep"
    ));
    assert!(
        sleep
            .ports
            .iter()
            .any(|port| port.port == "msec" && port.value == "50")
    );

    let ok = &def.root.children[1];
    assert_eq!(ok.instance_name.as_deref(), Some("ok"));
    assert!(matches!(
        &ok.kind,
        NodeDefKind::Node { registration_name } if registration_name == "AlwaysSuccess"
    ));
}

#[test]
fn node_builder_explicit_definition_metadata_is_recorded() {
    let tree = TreeBuilder::new()
        .named("Main")
        .build(
            node(CustomLeaf::default())
                .named("leaf")
                .with_definition_name("CustomLeafRegistered")
                .with_port("target", "{goal}"),
        )
        .unwrap();

    let def = tree.to_tree_definition(false).unwrap();
    assert_eq!(def.root.instance_name.as_deref(), Some("leaf"));
    assert!(matches!(
        &def.root.kind,
        NodeDefKind::Node { registration_name } if registration_name == "CustomLeafRegistered"
    ));
    assert_eq!(def.root.ports.len(), 1);
    assert_eq!(def.root.ports[0].port, "target");
    assert_eq!(def.root.ports[0].value, "{goal}");
}

#[test]
fn node_builder_uses_type_name_as_default_registration_metadata() {
    let tree = TreeBuilder::new()
        .named("Main")
        .build(node(CustomLeaf::default()).named("leaf"))
        .unwrap();

    let def = tree.to_tree_definition(false).unwrap();
    assert!(matches!(
        &def.root.kind,
        NodeDefKind::Node { registration_name } if registration_name == "CustomLeaf"
    ));
}

#[test]
fn tree_builder_without_named_has_no_tree_id() {
    let tree = TreeBuilder::new()
        .build(always_success().named("root"))
        .unwrap();
    assert_eq!(tree.tree_id(), None);
}
