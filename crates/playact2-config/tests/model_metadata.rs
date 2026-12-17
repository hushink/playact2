use playact2::{ModelMetadata, NodeDef, NodeModel, NodeModelKind, TreeDefinition, TreeLoader};
use playact2_config::{ConfigFormat, ConfigLoader, ConfigWriter, TreeDocument};

fn sample_def() -> TreeDefinition {
    TreeDefinition::new("Main", NodeDef::new("AlwaysSuccess"))
        .with_model(NodeModel::new(NodeModelKind::Action, "MoveTo"))
        .with_metadata(
            "MoveTo",
            vec![
                ("category".into(), "nav".into()),
                ("icon".into(), "move".into()),
            ],
        )
}

#[test]
fn loads_and_roundtrips_model_metadata_in_all_formats() {
    let json = r#"{
      "id": "Main",
      "root": { "type": "AlwaysSuccess" },
      "models": [
        {
          "kind": "action",
          "id": "MoveTo",
          "metadata": { "category": "nav", "icon": "move" }
        }
      ]
    }"#;
    let def = ConfigLoader::new(ConfigFormat::Json).load(json).unwrap();
    assert_eq!(
        def.model_metadata,
        vec![ModelMetadata {
            model_id: "MoveTo".into(),
            fields: vec![
                ("category".into(), "nav".into()),
                ("icon".into(), "move".into()),
            ],
        }]
    );
    assert_eq!(def, sample_def());

    for format in [
        ConfigFormat::Json,
        ConfigFormat::Yaml,
        ConfigFormat::Toml,
        ConfigFormat::Ron,
    ] {
        let writer = ConfigWriter::new(format);
        let loader = ConfigLoader::new(format);
        let text = writer.write(&def).unwrap();
        assert_eq!(loader.load(&text).unwrap(), def, "{format:?}: {text}");

        let doc = TreeDocument::new(def.clone()).with_subtree(
            TreeDefinition::new("Sub", NodeDef::new("AlwaysSuccess"))
                .with_model(NodeModel::new(NodeModelKind::Condition, "Ready"))
                .with_metadata("Ready", vec![("tag".into(), "sub".into())]),
        );
        let text = writer.write_document(&doc).unwrap();
        assert_eq!(
            loader.load_document(&text).unwrap(),
            doc,
            "{format:?} document: {text}"
        );
    }
}

#[test]
fn rejects_duplicate_metadata_keys_and_non_string_values() {
    let loader = ConfigLoader::new(ConfigFormat::Json);
    let json = r#"{
      "id": "Main",
      "root": { "type": "AlwaysSuccess" },
      "models": [
        { "kind": "action", "id": "A", "metadata": { "k": 1 } }
      ]
    }"#;
    let err = loader.load(json).unwrap_err().to_string();
    assert!(err.contains("parse error"), "{err}");

    let def = TreeDefinition::new("Main", NodeDef::new("AlwaysSuccess"))
        .with_model(NodeModel::new(NodeModelKind::Action, "A"))
        .with_metadata(
            "A",
            vec![("k".into(), "1".into()), ("k".into(), "2".into())],
        );
    let err = ConfigWriter::new(ConfigFormat::Json)
        .write(&def)
        .unwrap_err()
        .to_string();
    assert!(err.contains("duplicate metadata key"), "{err}");
}
