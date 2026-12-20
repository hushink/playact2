use playact2::{
    ModelMetadata, NodeDef, NodeModel, NodeModelKind, PortModel, PortModelDirection,
    TreeDefinition, TreeLoader,
};
use playact2_xml::{XmlLoader, write_xml};

fn load(xml: &str) -> TreeDefinition {
    XmlLoader::new()
        .load(xml)
        .unwrap_or_else(|err| panic!("load failed: {err}"))
}

#[test]
fn loader_parses_metadata_fields_into_tree_definition() {
    let xml = r#"<root PLAYACT_format="1">
  <BehaviorTree ID="Main"><AlwaysSuccess/></BehaviorTree>
  <TreeNodesModel>
    <Action ID="MoveTo">
      <input_port name="target" type="u32" />
      <MetadataFields>
        <Metadata category="nav" icon="move" />
        <Metadata tags="robot" />
      </MetadataFields>
    </Action>
    <Condition ID="IsReady" />
  </TreeNodesModel>
</root>"#;
    let def = load(xml);
    assert_eq!(
        def.models,
        vec![
            NodeModel::new(NodeModelKind::Action, "MoveTo")
                .with_port(PortModel::new(PortModelDirection::Input, "target").with_type("u32")),
            NodeModel::new(NodeModelKind::Condition, "IsReady"),
        ]
    );
    assert_eq!(
        def.model_metadata,
        vec![ModelMetadata {
            model_id: "MoveTo".into(),
            fields: vec![
                ("category".into(), "nav".into()),
                ("icon".into(), "move".into()),
                ("tags".into(), "robot".into()),
            ],
        }]
    );
}

#[test]
fn writer_roundtrips_metadata_fields_and_escapes() {
    let xml = r#"<root PLAYACT_format="1">
  <BehaviorTree ID="Main"><AlwaysSuccess/></BehaviorTree>
  <TreeNodesModel>
    <Action ID="MoveTo">
      <MetadataFields><Metadata category="nav" /></MetadataFields>
    </Action>
  </TreeNodesModel>
</root>"#;
    let def = load(xml);
    let written = write_xml(&def).unwrap();
    assert!(written.contains("<MetadataFields>"), "{written}");
    assert!(
        written.contains(r#"<Metadata category="nav" />"#),
        "{written}"
    );
    assert_eq!(load(&written), def);

    let def = TreeDefinition::new("Main", NodeDef::new("AlwaysSuccess"))
        .with_models(vec![NodeModel::new(NodeModelKind::Action, "Escaped")])
        .with_metadata("Escaped", vec![("note".into(), "a&b <c>".into())]);
    let written = write_xml(&def).unwrap();
    assert!(written.contains("note=\"a&amp;b &lt;c&gt;\""), "{written}");
    assert_eq!(load(&written), def);

    let bad = TreeDefinition::new("Main", NodeDef::new("AlwaysSuccess"))
        .with_models(vec![NodeModel::new(NodeModelKind::Action, "Bad")])
        .with_metadata("Bad", vec![("bad name".into(), "x".into())]);
    assert!(write_xml(&bad).is_err());
}

#[test]
fn invalid_metadata_fields_are_rejected() {
    for (model, needle) in [
        (
            r#"<Action ID="A"><MetadataFields><Other x="1" /></MetadataFields></Action>"#,
            "unknown",
        ),
        (
            r#"<Action ID="A"><MetadataFields><Metadata x="1"><nested /></Metadata></MetadataFields></Action>"#,
            "child",
        ),
    ] {
        let xml = format!(
            r#"<root PLAYACT_format="1"><BehaviorTree ID="M"><AlwaysSuccess/></BehaviorTree><TreeNodesModel>{model}</TreeNodesModel></root>"#
        );
        let err = match XmlLoader::new().load(&xml) {
            Ok(_) => panic!("expected error containing {needle:?}"),
            Err(err) => err.to_string(),
        };
        assert!(err.contains(needle), "{err:?} missing {needle:?}");
    }
}
