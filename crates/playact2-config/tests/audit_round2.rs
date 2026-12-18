use playact2::{NodeDef, PortValueDef, TreeDefinition};
use playact2_config::{ConfigFormat, ConfigLoader, ConfigWriter};

#[test]
fn yaml_non_string_port_values_and_keys_are_rejected() {
    let value = "id: Main\nroot:\n  type: AlwaysSuccess\n  ports:\n    x: 1\n";
    assert!(
        ConfigLoader::new(ConfigFormat::Yaml)
            .load_document(value)
            .is_err(),
        "numeric YAML port value must be rejected"
    );
    let key = "id: Main\nroot:\n  type: AlwaysSuccess\n  ports:\n    1: x\n";
    assert!(
        ConfigLoader::new(ConfigFormat::Yaml)
            .load_document(key)
            .is_err(),
        "numeric YAML port key must be rejected"
    );
}

#[test]
fn config_input_and_nesting_depth_are_bounded() {
    let huge = format!(
        "{{\"id\":\"Main\",\"root\":{{\"type\":\"AlwaysSuccess\"}}}} {}",
        " ".repeat(16 * 1024 * 1024 + 1)
    );
    let err = ConfigLoader::new(ConfigFormat::Json)
        .load_document(&huge)
        .expect_err("oversized config input must be rejected");
    assert!(
        err.to_string().contains("size") || err.to_string().contains("limit"),
        "{err}"
    );

    let mut node = NodeDef::new("AlwaysSuccess");
    for _ in 0..300 {
        let mut parent = NodeDef::new("Sequence");
        parent.children.push(node);
        node = parent;
    }
    let def = TreeDefinition::new("Main", node);
    let err = ConfigWriter::new(ConfigFormat::Json)
        .write(&def)
        .expect_err("overly deep node tree must be rejected");
    assert!(
        err.to_string().contains("depth") || err.to_string().contains("limit"),
        "{err}"
    );
}

#[test]
fn writer_rejects_empty_type_and_duplicate_ports() {
    let bad_type = TreeDefinition::new("Main", NodeDef::new(""));
    assert!(
        ConfigWriter::new(ConfigFormat::Json)
            .write(&bad_type)
            .is_err()
    );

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
    let dup = TreeDefinition::new("Main", root);
    assert!(ConfigWriter::new(ConfigFormat::Json).write(&dup).is_err());

    let bad_port = TreeDefinition::new(
        "Main",
        NodeDef::new("AlwaysSuccess").with_port("name", "value"),
    );
    assert!(
        ConfigWriter::new(ConfigFormat::Json)
            .write(&bad_port)
            .is_err()
    );
}

#[test]
fn writer_rejects_orphan_model_metadata() {
    let def = TreeDefinition::new("Main", NodeDef::new("AlwaysSuccess"))
        .with_metadata("Missing", vec![("k".into(), "v".into())]);
    let err = ConfigWriter::new(ConfigFormat::Json)
        .write(&def)
        .expect_err("metadata referencing an unknown model must be rejected");
    assert!(err.to_string().contains("Missing"), "{err}");
}
