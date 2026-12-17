use playact2::{
    NodeDef, NodeModel, NodeModelKind, PortModel, PortModelDirection, TreeDefinition, TreeLoader,
};
use playact2_config::{ConfigFormat, ConfigLoader, ConfigWriter, TreeDocument};

fn sample_def() -> TreeDefinition {
    TreeDefinition::new("Main", NodeDef::new("AlwaysSuccess")).with_models(vec![
        NodeModel::new(NodeModelKind::Action, "MoveTo")
            .with_description("moves a robot")
            .with_port(
                PortModel::new(PortModelDirection::Input, "target")
                    .with_type("u32")
                    .with_default("3")
                    .with_description("goal"),
            )
            .with_port(PortModel::new(PortModelDirection::Output, "result"))
            .with_port(PortModel::new(PortModelDirection::InOut, "shared").with_default("")),
        NodeModel::new(NodeModelKind::Condition, "IsReady"),
        NodeModel::new(NodeModelKind::Control, "Ctrl"),
        NodeModel::new(NodeModelKind::Decorator, "Dec"),
        NodeModel::new(NodeModelKind::SubTree, "Sub"),
    ])
}

#[test]
fn loads_models_from_json() {
    let json = r#"{
      "id": "Main",
      "root": { "type": "AlwaysSuccess" },
      "models": [
        {
          "kind": "action",
          "id": "MoveTo",
          "description": "moves a robot",
          "ports": [
            {
              "direction": "input",
              "name": "target",
              "type": "u32",
              "default": "3",
              "description": "goal"
            },
            { "direction": "output", "name": "result" },
            { "direction": "inout", "name": "shared", "default": "" }
          ]
        },
        { "kind": "condition", "id": "IsReady" },
        { "kind": "control", "id": "Ctrl" },
        { "kind": "decorator", "id": "Dec" },
        { "kind": "subtree", "id": "Sub" }
      ]
    }"#;
    let def = ConfigLoader::new(ConfigFormat::Json).load(json).unwrap();
    assert_eq!(def.models, sample_def().models);
}

#[test]
fn four_formats_roundtrip_models_for_tree_and_document() {
    let def = sample_def();
    for format in [
        ConfigFormat::Json,
        ConfigFormat::Yaml,
        ConfigFormat::Toml,
        ConfigFormat::Ron,
    ] {
        let writer = ConfigWriter::new(format);
        let loader = ConfigLoader::new(format);
        let text = writer.write(&def).unwrap();
        let back = loader.load(&text).unwrap();
        assert_eq!(back, def, "{format:?} tree roundtrip failed: {text}");

        let sub = TreeDefinition::new("Sub", NodeDef::subtree_ref("Child"))
            .with_model(NodeModel::new(NodeModelKind::SubTree, "Child"));
        let document = TreeDocument::new(def.clone()).with_subtree(sub);
        let text = writer.write_document(&document).unwrap();
        let back = loader.load_document(&text).unwrap();
        assert_eq!(
            back, document,
            "{format:?} document roundtrip failed: {text}"
        );
    }
}

#[test]
fn rejects_invalid_model_configs() {
    let loader = ConfigLoader::new(ConfigFormat::Json);
    for (models, needle) in [
        (r#"{"kind":"action","id":""}"#, "id"),
        (
            r#"{"kind":"action","id":"A"},{"kind":"condition","id":"A"}"#,
            "duplicate",
        ),
        (
            r#"{"kind":"action","id":"A","ports":[{"direction":"input","name":""}]}"#,
            "name",
        ),
        (
            r#"{"kind":"action","id":"A","ports":[{"direction":"input","name":"x"},{"direction":"output","name":"x"}]}"#,
            "duplicate",
        ),
        (r#"{"kind":"bogus","id":"A"}"#, "parse error"),
        (r#"{"kind":"action","id":"A","bogus":1}"#, "unknown field"),
        (
            r#"{"kind":"action","id":"A","ports":[{"direction":"sideways","name":"x"}]}"#,
            "parse error",
        ),
    ] {
        let json =
            format!(r#"{{"id":"Main","root":{{"type":"AlwaysSuccess"}},"models":[{models}]}}"#);
        let err = match loader.load(&json) {
            Ok(_) => panic!("expected error containing {needle:?} for {json}"),
            Err(err) => err.to_string(),
        };
        assert!(err.contains(needle), "{err:?} missing {needle:?}");
    }
}
