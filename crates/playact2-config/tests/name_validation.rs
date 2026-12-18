use playact2::{NodeDef, NodeModel, NodeModelKind, PortModel, PortModelDirection, TreeDefinition};
use playact2_config::{ConfigFormat, ConfigLoader, ConfigWriter};

#[test]
fn strict_config_loader_rejects_invalid_names() {
    let loader = ConfigLoader::new(ConfigFormat::Json).with_name_validation();
    for json in [
        r#"{"id":"Root","root":{"type":"AlwaysSuccess"}}"#,
        r#"{"id":"Main.Tree","root":{"type":"AlwaysSuccess"}}"#,
        r#"{"id":"Main","root":{"type":"Bad.Node"}}"#,
        r#"{"id":"Main","root":{"type":"AlwaysSuccess","name":"bad\u0007name"}}"#,
        r#"{"id":"Main","root":{"type":"AlwaysSuccess","ports":{"port.name":"1"}}}"#,
        r#"{"id":"Main","root":{"type":"AlwaysSuccess"},"models":[{"kind":"action","id":"Bad.Model"}]}"#,
        r#"{"id":"Main","root":{"type":"AlwaysSuccess"},"models":[{"kind":"action","id":"Custom","ports":[{"direction":"input","name":"1bad"}]}]}"#,
    ] {
        assert!(loader.load_text(json).is_err(), "should reject: {json}");
    }

    let unicode = r#"{
      "id": "检查树",
      "root": { "type": "检查门状态", "name": "节点 1", "ports": { "检查": "1" } },
      "models": [{ "kind": "action", "id": "检查门状态", "ports": [{ "direction": "input", "name": "检查" }] }]
    }"#;
    let def = loader.load_text(unicode).unwrap();
    assert_eq!(def.id, "检查树");
    assert_eq!(
        def.root.kind,
        playact2::NodeDefKind::Node {
            registration_name: "检查门状态".into()
        }
    );
    assert_eq!(def.models[0].ports[0].name, "检查");
}

#[test]
fn default_config_loader_stays_permissive() {
    let def = ConfigLoader::new(ConfigFormat::Json)
        .load_text(r#"{"id":"Main.Tree","root":{"type":"AlwaysSuccess"}}"#)
        .unwrap();
    assert_eq!(def.id, "Main.Tree");
}

#[test]
fn strict_config_writer_roundtrips_unicode_and_rejects_invalid_names() {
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
    let writer = ConfigWriter::new(ConfigFormat::Json).with_name_validation();
    let text = writer.write(&def).unwrap();
    let loaded = ConfigLoader::new(ConfigFormat::Json)
        .with_name_validation()
        .load_text(&text)
        .unwrap();
    assert_eq!(loaded, def);

    let bad = TreeDefinition::new(
        "Main",
        NodeDef::new("AlwaysSuccess").with_port("port.name", "1"),
    );
    assert!(writer.write(&bad).is_err());
    let bad = TreeDefinition::new("Main.Tree", NodeDef::new("AlwaysSuccess"));
    assert!(writer.write(&bad).is_err());
}
