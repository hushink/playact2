use playact2::*;
use playact2_xml::{XmlLoader, XmlWriter, write_nodes_model_xml, write_tree_xml};

#[derive(BTNode)]
#[node(name = "MoveTo", kind = "action")]
struct MoveTo {
    #[port(input)]
    zeta: Input<u32>,
    #[port(output)]
    alpha: Output<u32>,
}

impl Node for MoveTo {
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

fn factory() -> Factory {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    factory.register_ports::<MoveTo>().unwrap();
    factory
}

#[test]
fn writer_playact_version_and_sorted_ports_are_opt_in() {
    let def = TreeDefinition::new("Main", NodeDef::new("AlwaysSuccess")).with_model(
        NodeModel::new(NodeModelKind::Action, "MoveTo")
            .with_port(PortModel::new(PortModelDirection::Input, "zeta"))
            .with_port(PortModel::new(PortModelDirection::Output, "alpha")),
    );

    let default = XmlWriter::new().write(&def).unwrap();
    assert!(default.contains(r#"<root PLAYACT_format="1""#));
    assert!(!default.contains("PLAYACT_version"));
    assert!(default.find(r#"name="zeta""#).unwrap() < default.find(r#"name="alpha""#).unwrap());

    let parity = XmlWriter::new()
        .with_playact_version("4.11")
        .with_sorted_ports()
        .write(&def)
        .unwrap();
    assert!(
        parity.contains(r#"<root PLAYACT_format="1" PLAYACT_version="4.11""#),
        "{parity}"
    );
    assert!(
        parity.find(r#"name="alpha""#).unwrap() < parity.find(r#"name="zeta""#).unwrap(),
        "{parity}"
    );

    let models = XmlWriter::new()
        .with_playact_version("4.11")
        .with_sorted_ports()
        .write_node_models(&def.models)
        .unwrap();
    assert!(models.contains(r#"<root PLAYACT_format="1" PLAYACT_version="4.11""#));
    assert!(models.find(r#"name="alpha""#).unwrap() < models.find(r#"name="zeta""#).unwrap());
}

#[test]
fn factory_manifest_metadata_is_written_into_tree_nodes_model() {
    let mut factory = factory();
    factory.add_metadata_to_manifest(
        "MoveTo",
        vec![
            ("category".to_string(), "navigation".to_string()),
            ("hint".to_string(), "a&b".to_string()),
        ],
    );
    let metadata = factory.model_metadata();
    assert_eq!(metadata.len(), 1);
    assert_eq!(metadata[0].model_id, "MoveTo");
    assert_eq!(
        metadata[0].fields[0],
        ("category".into(), "navigation".into())
    );

    let xml = write_nodes_model_xml(&factory).unwrap();
    assert!(xml.contains("<MetadataFields>"), "{xml}");
    assert!(
        xml.contains(r#"<Metadata category="navigation" />"#),
        "{xml}"
    );
    assert!(xml.contains(r#"<Metadata hint="a&amp;b" />"#), "{xml}");
    XmlLoader::new().load_models(&xml).unwrap();
}

#[test]
fn write_tree_xml_serializes_runtime_tree_and_metadata() {
    let mut factory = factory();
    factory
        .register_tree_definition(TreeDefinition::new(
            "Sub",
            NodeDef::new("AlwaysSuccess").with_instance_name("sub_ok"),
        ))
        .unwrap();
    let def = TreeDefinition::new(
        "Main",
        NodeDef::new("Sequence")
            .with_instance_name("root")
            .with_child(
                NodeDef::new("MoveTo")
                    .with_instance_name("move")
                    .with_port("zeta", "{goal}")
                    .with_port("alpha", "{done}"),
            )
            .with_child(NodeDef::subtree_ref("Sub").with_instance_name("sub")),
    );
    let tree = factory.instantiate_tree(&def).unwrap();

    let xml = write_tree_xml(&tree, &factory, false, false).unwrap();
    assert!(xml.contains("PLAYACT_version=\""), "{xml}");
    assert!(xml.contains(r#"main_tree_to_execute="Main""#), "{xml}");
    assert!(
        xml.contains(r#"<MoveTo name="move" zeta="{goal}" alpha="{done}""#),
        "{xml}"
    );
    assert!(xml.contains(r#"<SubTree ID="Sub" name="sub""#), "{xml}");
    assert!(xml.contains(r#"<BehaviorTree ID="Sub">"#), "{xml}");
    assert!(!xml.contains("_uid="), "{xml}");
    assert!(!xml.contains(r#"<Action ID="AlwaysSuccess">"#), "{xml}");
    XmlLoader::new().load(&xml).unwrap();

    let with_metadata = write_tree_xml(&tree, &factory, true, true).unwrap();
    assert!(with_metadata.contains("_uid=\""), "{with_metadata}");
    assert!(
        with_metadata.contains(r#"_fullpath="root/sub""#),
        "{with_metadata}"
    );
    assert!(
        with_metadata.contains(r#"<Action ID="AlwaysSuccess">"#),
        "{with_metadata}"
    );
    XmlLoader::new().load(&with_metadata).unwrap();
}

#[test]
fn write_tree_xml_rejects_trees_built_without_factory_metadata() {
    let tree = TreeBuilder::new()
        .build(always_success().named("root"))
        .unwrap();
    let factory = factory();
    let err = write_tree_xml(&tree, &factory, false, false).unwrap_err();
    assert!(err.to_string().contains("registration"), "{err}");
}
