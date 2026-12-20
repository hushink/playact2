use playact2::{
    NodeDef, NodeModel, NodeModelKind, PortModel, PortModelDirection, TreeDefinition, TreeLoader,
};
use playact2_xml::{XmlLoader, XmlWriter, write_xml};

fn load(xml: &str) -> TreeDefinition {
    XmlLoader::new()
        .load(xml)
        .unwrap_or_else(|err| panic!("load failed: {err}"))
}

fn expect_err(xml: &str, needle: &str) {
    match XmlLoader::new().load(xml) {
        Ok(_) => panic!("expected error containing {needle:?}"),
        Err(err) => {
            let message = err.to_string();
            assert!(
                message.contains(needle),
                "error {message:?} missing {needle:?}"
            );
        }
    }
}

#[test]
fn loader_parses_tree_nodes_model_entries() {
    let xml = r#"<root PLAYACT_format="1">
  <BehaviorTree ID="Main"><AlwaysSuccess/></BehaviorTree>
  <TreeNodesModel>
    <Action ID="CustomAct">
      <input_port name="p" type="int" default="3">input desc</input_port>
      <output_port name="q" type="string" description="out desc" />
      <inout_port name="r" default="x" />
      <MetadataFields><Metadata custom="x" /></MetadataFields>
      <description>action model</description>
    </Action>
    <Condition ID="CustomCond" description="cond attr">
      <input_port name="c" type="bool" />
    </Condition>
    <Control ID="CustomCtrl"><input_port name="n" /></Control>
    <Decorator ID="CustomDec" />
    <SubTree ID="MySub">
      <input_port name="sub_in_value" default="42" />
      <output_port name="sub_out_result" default="{out_result}" />
    </SubTree>
  </TreeNodesModel>
</root>"#;
    let def = load(xml);
    assert_eq!(def.id, "Main");
    assert_eq!(
        def.models,
        vec![
            NodeModel::new(NodeModelKind::Action, "CustomAct")
                .with_description("action model")
                .with_port(
                    PortModel::new(PortModelDirection::Input, "p")
                        .with_type("int")
                        .with_default("3")
                        .with_description("input desc")
                )
                .with_port(
                    PortModel::new(PortModelDirection::Output, "q")
                        .with_type("string")
                        .with_description("out desc")
                )
                .with_port(PortModel::new(PortModelDirection::InOut, "r").with_default("x")),
            NodeModel::new(NodeModelKind::Condition, "CustomCond")
                .with_description("cond attr")
                .with_port(PortModel::new(PortModelDirection::Input, "c").with_type("bool")),
            NodeModel::new(NodeModelKind::Control, "CustomCtrl")
                .with_port(PortModel::new(PortModelDirection::Input, "n")),
            NodeModel::new(NodeModelKind::Decorator, "CustomDec"),
            NodeModel::new(NodeModelKind::SubTree, "MySub")
                .with_port(
                    PortModel::new(PortModelDirection::Input, "sub_in_value").with_default("42")
                )
                .with_port(
                    PortModel::new(PortModelDirection::Output, "sub_out_result")
                        .with_default("{out_result}")
                ),
        ]
    );
}

#[test]
fn loader_rejects_invalid_tree_nodes_model() {
    for (model, needle) in [
        (
            r#"<TreeNodesModel><Action><input_port name="x"/></Action></TreeNodesModel>"#,
            "ID",
        ),
        (r#"<TreeNodesModel><Action ID=""/></TreeNodesModel>"#, "ID"),
        (
            r#"<TreeNodesModel><Action ID="A"/><Condition ID="A"/></TreeNodesModel>"#,
            "duplicate",
        ),
        (
            r#"<TreeNodesModel><Action ID="A"><input_port/></Action></TreeNodesModel>"#,
            "name",
        ),
        (
            r#"<TreeNodesModel><Action ID="A"><input_port name=""/></Action></TreeNodesModel>"#,
            "name",
        ),
        (
            r#"<TreeNodesModel><Action ID="A"><input_port name="x"/><inout_port name="x"/></Action></TreeNodesModel>"#,
            "duplicate",
        ),
        (
            r#"<TreeNodesModel><Action ID="A"><input_port name="x"><nested/></input_port></Action></TreeNodesModel>"#,
            "child",
        ),
        (
            r#"<TreeNodesModel><Action ID="A" description="a"><description>b</description></Action></TreeNodesModel>"#,
            "description",
        ),
        (
            r#"<TreeNodesModel><Unknown ID="A"/></TreeNodesModel>"#,
            "unknown",
        ),
        (
            r#"<TreeNodesModel><Action ID="A"><unknown_port name="x"/></Action></TreeNodesModel>"#,
            "unknown",
        ),
        (
            r#"<TreeNodesModel><Action ID="A"/></TreeNodesModel><TreeNodesModel><Action ID="B"/></TreeNodesModel>"#,
            "TreeNodesModel",
        ),
    ] {
        let xml = format!(
            r#"<root PLAYACT_format="1"><BehaviorTree ID="Main"><AlwaysSuccess/></BehaviorTree>{model}</root>"#
        );
        expect_err(&xml, needle);
    }
}

#[test]
fn writer_roundtrips_models_and_escapes_text() {
    let xml = r#"<root PLAYACT_format="1">
  <BehaviorTree ID="Main"><AlwaysSuccess/></BehaviorTree>
  <TreeNodesModel>
    <Action ID="CustomAct">
      <input_port name="p" type="int" default="3">input desc</input_port>
      <output_port name="q" description="out desc" />
      <description>action model</description>
    </Action>
    <Decorator ID="CustomDec" />
  </TreeNodesModel>
</root>"#;
    let def = load(xml);
    let written = XmlWriter::new().write(&def).unwrap();
    assert!(written.contains("<TreeNodesModel>"), "{written}");
    assert!(written.contains("<Action ID=\"CustomAct\">"), "{written}");
    assert!(
        written.contains(r#"<input_port name="p" type="int" default="3">input desc</input_port>"#),
        "{written}"
    );
    assert!(
        written.contains(r#"<output_port name="q">out desc</output_port>"#),
        "{written}"
    );
    assert!(
        written.contains("<description>action model</description>"),
        "{written}"
    );
    assert!(
        written.contains(r#"<Decorator ID="CustomDec" />"#),
        "{written}"
    );
    assert_eq!(load(&written), def);

    let def = TreeDefinition::new("Main", NodeDef::new("AlwaysSuccess")).with_models(vec![
        NodeModel::new(NodeModelKind::Action, "Escape & < > \" '")
            .with_description("desc <&>")
            .with_port(
                PortModel::new(PortModelDirection::Input, "x")
                    .with_type("string")
                    .with_default("a&b")
                    .with_description("port <desc>"),
            ),
    ]);
    let written = write_xml(&def).unwrap();
    assert!(
        written.contains("Escape &amp; &lt; &gt; &quot; &apos;"),
        "{written}"
    );
    assert!(written.contains("desc &lt;&amp;&gt;"), "{written}");
    assert!(
        written.contains("port &lt;desc&gt;</input_port>"),
        "{written}"
    );
    assert_eq!(load(&written), def);
}

#[test]
fn subtree_model_survives_subtree_extraction_roundtrip() {
    let xml = r#"<root PLAYACT_format="1" main_tree_to_execute="Main">
  <TreeNodesModel>
    <SubTree ID="MySub">
      <input_port name="x" default="42" />
      <output_port name="y" />
    </SubTree>
  </TreeNodesModel>
  <BehaviorTree ID="Main">
    <Sequence>
      <SubTree ID="MySub" x="{v}" />
    </Sequence>
  </BehaviorTree>
  <BehaviorTree ID="MySub">
    <AlwaysSuccess />
  </BehaviorTree>
</root>"#;
    let def = load(xml);
    assert_eq!(def.models.len(), 1);
    assert_eq!(def.models[0].kind, NodeModelKind::SubTree);
    assert_eq!(def.models[0].id, "MySub");

    let written = write_xml(&def).unwrap();
    assert!(written.contains("<TreeNodesModel>"), "{written}");
    assert!(written.contains("<SubTree ID=\"MySub\">"), "{written}");
    assert!(
        written.contains("<SubTree ID=\"MySub\" name=\"MySub\" />"),
        "{written}"
    );
    assert_eq!(load(&written), def);
}
