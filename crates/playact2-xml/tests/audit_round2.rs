use playact2::{
    LoaderError, ModelMetadata, NodeDef, NodeDefKind, NodeModel, NodeModelKind, PortValueDef,
    TreeDefinition, TreeLoader,
};
use playact2_xml::{XmlLoader, write_xml};

#[test]
fn top_level_xml_size_is_bounded() {
    let xml = format!(
        r#"<root PLAYACT_format="1"><BehaviorTree ID="Main"><AlwaysSuccess/></BehaviorTree>{}</root>"#,
        " ".repeat(16 * 1024 * 1024 + 1)
    );
    let err = XmlLoader::new()
        .load(&xml)
        .expect_err("oversized XML input must be rejected");
    assert!(
        err.to_string().contains("size") || err.to_string().contains("limit"),
        "{err}"
    );
}

#[test]
fn xml_namespace_metadata_attrs_are_ignored_and_duplicate_locals_rejected() {
    let xml = r#"<root PLAYACT_format="1">
  <BehaviorTree ID="Main"><AlwaysSuccess/></BehaviorTree>
  <TreeNodesModel>
    <Action ID="Move">
      <MetadataFields><Metadata name="nav" xml:lang="en" /></MetadataFields>
    </Action>
  </TreeNodesModel>
</root>"#;
    let def = XmlLoader::new().load(xml).unwrap();
    assert_eq!(
        def.model_metadata,
        vec![ModelMetadata {
            model_id: "Move".into(),
            fields: vec![("name".into(), "nav".into())],
        }]
    );

    let dup = r#"<root PLAYACT_format="1">
  <BehaviorTree ID="Main"><AlwaysSuccess/></BehaviorTree>
  <TreeNodesModel>
    <Action ID="Move">
      <MetadataFields><Metadata xmlns:x="urn:x" name="a" x:name="b" /></MetadataFields>
    </Action>
  </TreeNodesModel>
</root>"#;
    assert!(XmlLoader::new().load(dup).is_err());
}

#[test]
fn model_description_is_trimmed_consistently() {
    let xml = r#"<root PLAYACT_format="1">
  <BehaviorTree ID="Main"><AlwaysSuccess/></BehaviorTree>
  <TreeNodesModel>
    <Action ID="Move" description="  moves a robot  " />
  </TreeNodesModel>
</root>"#;
    let def = XmlLoader::new().load(xml).unwrap();
    assert_eq!(def.models[0].description.as_deref(), Some("moves a robot"));
    assert_eq!(
        XmlLoader::new().load(&write_xml(&def).unwrap()).unwrap(),
        def
    );
}

#[test]
fn port_description_attributes_are_trimmed_consistently() {
    let xml = r#"<root PLAYACT_format="1">
  <BehaviorTree ID="Main"><AlwaysSuccess/></BehaviorTree>
  <TreeNodesModel>
    <Action ID="Move">
      <input_port name="x" description="  target  " />
      <output_port name="y" description="   " />
    </Action>
  </TreeNodesModel>
</root>"#;
    let def = XmlLoader::new().load(xml).unwrap();
    assert_eq!(
        def.models[0].ports[0].description.as_deref(),
        Some("target")
    );
    assert_eq!(def.models[0].ports[1].description, None);
    assert_eq!(
        XmlLoader::new().load(&write_xml(&def).unwrap()).unwrap(),
        def
    );
}

#[test]
fn writer_rejects_duplicate_ports_and_autoremap_outside_subtree() {
    let mut root = NodeDef::new("AlwaysSuccess");
    root.ports = vec![
        PortValueDef {
            port: "x".into(),
            value: "1".into(),
        },
        PortValueDef {
            port: "x".into(),
            value: "2".into(),
        },
    ];
    let def = TreeDefinition::new("Main", root);
    assert!(write_xml(&def).is_err(), "duplicate ports must be rejected");

    let mut regular = NodeDef::new("AlwaysSuccess");
    regular.ports = vec![PortValueDef {
        port: "_autoremap".into(),
        value: "true".into(),
    }];
    let def = TreeDefinition::new("Main", regular);
    assert!(
        write_xml(&def).is_err(),
        "_autoremap is only valid on SubTree"
    );

    let mut subtree = NodeDef::new("SubTree");
    subtree.ports = vec![
        PortValueDef {
            port: "ID".into(),
            value: "Child".into(),
        },
        PortValueDef {
            port: "_autoremap".into(),
            value: "true".into(),
        },
    ];
    subtree.children.push(NodeDef::new("AlwaysSuccess"));
    let def = TreeDefinition::new("Main", subtree);
    assert!(write_xml(&def).is_ok(), "SubTree may keep _autoremap");

    let model = NodeModel::new(NodeModelKind::Action, "Dup")
        .with_port(playact2::PortModel::new(
            playact2::PortModelDirection::Input,
            "x",
        ))
        .with_port(playact2::PortModel::new(
            playact2::PortModelDirection::Input,
            "x",
        ));
    let def = TreeDefinition::new("Main", NodeDef::new("AlwaysSuccess")).with_models(vec![model]);
    assert!(
        write_xml(&def).is_err(),
        "duplicate model ports must be rejected"
    );
}

#[test]
fn writer_rejects_invalid_model_metadata_names() {
    use playact2::NodeModelKind;
    let model = NodeModel::new(NodeModelKind::Action, "Move");
    let def = TreeDefinition::new("Main", NodeDef::new("AlwaysSuccess"))
        .with_models(vec![model])
        .with_metadata("Move", vec![("xmlns".into(), "urn:x".into())]);
    assert!(
        write_xml(&def).is_err(),
        "xmlns metadata field must be rejected"
    );
}

#[test]
fn anonymous_tree_ids_avoid_explicit_ids_in_same_document() {
    let xml = r#"<root PLAYACT_format="1" main_tree_to_execute="BehaviorTree_0">
  <BehaviorTree><AlwaysSuccess/></BehaviorTree>
  <BehaviorTree ID="BehaviorTree_0"><AlwaysFailure/></BehaviorTree>
</root>"#;
    let def = XmlLoader::new()
        .with_anonymous_trees()
        .load(xml)
        .expect("anonymous ID must not collide with an explicit ID");
    assert_eq!(def.id, "BehaviorTree_0");
    assert_eq!(
        def.root.kind,
        NodeDefKind::Node {
            registration_name: "AlwaysFailure".into()
        }
    );
}

#[allow(dead_code)]
fn _unused(_: LoaderError, _: NodeModelKind) {}
