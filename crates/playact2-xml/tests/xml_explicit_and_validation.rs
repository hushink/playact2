use playact2::*;
use playact2_xml::{XmlLoader, XmlWriter};

fn load(xml: &str) -> TreeDefinition {
    XmlLoader::new().load(xml).unwrap()
}

#[test]
fn explicit_node_syntax_uses_id_as_registration_name() {
    let xml = r#"
<root PLAYACT_format="1" main_tree_to_execute="Main">
  <BehaviorTree ID="Main">
    <Control ID="Sequence" name="root">
      <Action ID="AlwaysSuccess" name="a" />
      <Condition ID="IsReady" />
      <Decorator ID="Inverter">
        <Action ID="AlwaysFailure" />
      </Decorator>
    </Control>
  </BehaviorTree>
</root>
"#;
    let def = load(xml);
    assert_eq!(
        def.root.kind,
        NodeDefKind::Node {
            registration_name: "Sequence".into()
        }
    );
    assert_eq!(def.root.instance_name.as_deref(), Some("root"));
    assert!(def.root.ports.is_empty());
    assert_eq!(def.root.children.len(), 3);

    let first = &def.root.children[0];
    assert_eq!(
        first.kind,
        NodeDefKind::Node {
            registration_name: "AlwaysSuccess".into()
        }
    );
    assert_eq!(first.instance_name.as_deref(), Some("a"));

    let condition = &def.root.children[1];
    assert_eq!(
        condition.kind,
        NodeDefKind::Node {
            registration_name: "IsReady".into()
        }
    );
    assert_eq!(condition.instance_name, None);

    let decorator = &def.root.children[2];
    assert_eq!(
        decorator.kind,
        NodeDefKind::Node {
            registration_name: "Inverter".into()
        }
    );
    assert_eq!(decorator.children.len(), 1);
    assert_eq!(
        decorator.children[0].kind,
        NodeDefKind::Node {
            registration_name: "AlwaysFailure".into()
        }
    );
}

#[test]
fn explicit_node_syntax_requires_non_empty_id_and_keeps_ports() {
    let missing =
        r#"<root PLAYACT_format="1"><BehaviorTree ID="Main"><Action /></BehaviorTree></root>"#;
    let err = XmlLoader::new().load(missing).unwrap_err();
    assert!(err.to_string().contains("ID"), "{err}");

    let empty = r#"<root PLAYACT_format="1"><BehaviorTree ID="Main"><Action ID="" /></BehaviorTree></root>"#;
    assert!(XmlLoader::new().load(empty).is_err());

    let xml = r#"
<root PLAYACT_format="1">
  <BehaviorTree ID="Main">
    <Action ID="MoveTo" name="move" target="{goal}" />
  </BehaviorTree>
</root>
"#;
    let def = load(xml);
    assert_eq!(
        def.root.kind,
        NodeDefKind::Node {
            registration_name: "MoveTo".into()
        }
    );
    assert_eq!(def.root.instance_name.as_deref(), Some("move"));
    assert!(
        def.root
            .ports
            .iter()
            .any(|port| port.port == "target" && port.value == "{goal}")
    );
    assert!(!def.root.ports.iter().any(|port| port.port == "ID"));
}

#[test]
fn compact_node_id_is_rejected_by_loader_and_writer() {
    let xml = r#"<root PLAYACT_format="1"><BehaviorTree ID="Main"><AlwaysSuccess ID="x"/></BehaviorTree></root>"#;
    let err = XmlLoader::new().load(xml).unwrap_err();
    assert!(err.to_string().contains("ID"), "{err}");

    let def = TreeDefinition::new("Main", NodeDef::new("AlwaysSuccess").with_port("ID", "x"));
    let err = XmlWriter::new().write(&def).unwrap_err();
    assert!(err.to_string().contains("ID"), "{err}");
}

#[test]
fn strict_name_validation_in_loader_rejects_invalid_names() {
    let strict = XmlLoader::new().with_name_validation();

    for xml in [
        r#"<root PLAYACT_format="1"><BehaviorTree ID="Root"><AlwaysSuccess/></BehaviorTree></root>"#,
        r#"<root PLAYACT_format="1"><BehaviorTree ID="root"><AlwaysSuccess/></BehaviorTree></root>"#,
        r#"<root PLAYACT_format="1"><BehaviorTree ID="Main Tree"><AlwaysSuccess/></BehaviorTree></root>"#,
        r#"<root PLAYACT_format="1"><BehaviorTree ID="Main.Tree"><AlwaysSuccess/></BehaviorTree></root>"#,
        r#"<root PLAYACT_format="1"><BehaviorTree ID="Main"><Root/></BehaviorTree></root>"#,
        r#"<root PLAYACT_format="1"><BehaviorTree ID="Main"><Bad.Node/></BehaviorTree></root>"#,
        r#"<root PLAYACT_format="1"><BehaviorTree ID="Main"><Action ID="Bad.Node"/></BehaviorTree></root>"#,
        r#"<root PLAYACT_format="1"><BehaviorTree ID="Main"><AlwaysSuccess goal.pose="1"/></BehaviorTree></root>"#,
        r#"<root PLAYACT_format="1"><BehaviorTree ID="Main"><AlwaysSuccess/></BehaviorTree><TreeNodesModel><Action ID="Bad.Model"/></TreeNodesModel></root>"#,
        r#"<root PLAYACT_format="1"><BehaviorTree ID="Main"><AlwaysSuccess/></BehaviorTree><TreeNodesModel><Action ID="Custom"><input_port name="port.name"/></Action></TreeNodesModel></root>"#,
        r#"<root PLAYACT_format="1"><BehaviorTree ID="Main"><AlwaysSuccess/></BehaviorTree><TreeNodesModel><Action ID="Custom"><input_port name="1bad"/></Action></TreeNodesModel></root>"#,
        r#"<root PLAYACT_format="1"><BehaviorTree ID="Main"><AlwaysSuccess/></BehaviorTree><TreeNodesModel><Action ID="Custom"><input_port name="name"/></Action></TreeNodesModel></root>"#,
    ] {
        assert!(strict.load(xml).is_err(), "should reject: {xml}");
    }

    let unicode = r#"
<root PLAYACT_format="1">
  <BehaviorTree ID="检查树">
    <Action ID="检查门状态" name="节点 1" 检查="1" />
  </BehaviorTree>
  <TreeNodesModel>
    <Action ID="检查门状态">
      <input_port name="检查" />
    </Action>
  </TreeNodesModel>
</root>
"#;
    let def = strict.load(unicode).unwrap();
    assert_eq!(def.id, "检查树");
    assert_eq!(
        def.root.kind,
        NodeDefKind::Node {
            registration_name: "检查门状态".into()
        }
    );
    assert_eq!(def.root.instance_name.as_deref(), Some("节点 1"));
    assert_eq!(def.root.ports.len(), 1);
    assert_eq!(def.models[0].ports[0].name, "检查");
}

#[test]
fn default_loader_keeps_permissive_name_behavior() {
    let xml = r#"<root PLAYACT_format="1"><BehaviorTree ID="Main.Tree"><AlwaysSuccess/></BehaviorTree></root>"#;
    let def = XmlLoader::new().load(xml).unwrap();
    assert_eq!(def.id, "Main.Tree");
}

#[test]
fn strict_name_validation_in_writer_roundtrips_unicode_and_rejects_invalid_names() {
    let def = TreeDefinition::new(
        "检查树",
        NodeDef::new("检查门状态")
            .with_instance_name("节点 1")
            .with_port("检查", "1"),
    )
    .with_model(
        NodeModel::new(NodeModelKind::Action, "检查门状态")
            .with_port(PortModel::new(PortModelDirection::Input, "检查")),
    );
    let xml = XmlWriter::new().with_name_validation().write(&def).unwrap();
    let loaded = XmlLoader::new().with_name_validation().load(&xml).unwrap();
    assert_eq!(loaded, def);

    let cases = [
        TreeDefinition::new("Main.Tree", NodeDef::new("AlwaysSuccess")),
        TreeDefinition::new("Root", NodeDef::new("AlwaysSuccess")),
        TreeDefinition::new("Main", NodeDef::new("Bad Node")),
        TreeDefinition::new(
            "Main",
            NodeDef::new("AlwaysSuccess").with_port("port.name", "1"),
        ),
        TreeDefinition::new("Main", NodeDef::new("AlwaysSuccess").with_port("name", "1")),
        TreeDefinition::new("Main", NodeDef::new("AlwaysSuccess"))
            .with_model(NodeModel::new(NodeModelKind::Action, "Bad.Model")),
        TreeDefinition::new("Main", NodeDef::new("AlwaysSuccess")).with_model(
            NodeModel::new(NodeModelKind::Action, "Custom")
                .with_port(PortModel::new(PortModelDirection::Input, "1bad")),
        ),
        TreeDefinition::new("Main", NodeDef::new("AlwaysSuccess")).with_model(
            NodeModel::new(NodeModelKind::Action, "Custom")
                .with_port(PortModel::new(PortModelDirection::Input, "port.name")),
        ),
    ];
    for def in &cases {
        assert!(
            XmlWriter::new().with_name_validation().write(def).is_err(),
            "should reject: {def:?}"
        );
    }
}
