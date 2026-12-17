use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use playact2::{
    Factory, Key, NodeDef, NodeDefKind, NodeState, TreeBuilder, TreeDefinition, TreeLoader,
};
use playact2_config::{ConfigFormat, ConfigLoader, ConfigWriter, load_tree_file, write_tree_file};

fn sample_def() -> TreeDefinition {
    TreeDefinition::new(
        "Main",
        NodeDef::new("Sequence")
            .with_instance_name("root")
            .with_port("foo", "bar")
            .with_port("_failureIf", "x > 1")
            .with_child(NodeDef::new("AlwaysSuccess"))
            .with_child(
                NodeDef::new("SetBlackboard")
                    .with_port("value", "42")
                    .with_port("output_key", "x"),
            ),
    )
}

const JSON_XML: &str = r#"{
  "id": "Main",
  "root": {
    "type": "Sequence",
    "name": "root",
    "ports": { "foo": "bar", "_failureIf": "x > 1" },
    "children": [
      { "type": "AlwaysSuccess" },
      {
        "type": "SetBlackboard",
        "ports": { "value": "42", "output_key": "x" }
      }
    ]
  }
}"#;

const YAML_XML: &str = r#"
id: Main
root:
  type: Sequence
  name: root
  ports:
    foo: bar
    _failureIf: "x > 1"
  children:
    - type: AlwaysSuccess
    - type: SetBlackboard
      ports:
        value: "42"
        output_key: x
"#;

const TOML_XML: &str = r#"
id = "Main"

[root]
type = "Sequence"
name = "root"
ports = { foo = "bar", _failureIf = "x > 1" }

[[root.children]]
type = "AlwaysSuccess"

[[root.children]]
type = "SetBlackboard"
ports = { value = "42", output_key = "x" }
"#;

const RON_XML: &str = r#"(
  id: "Main",
  root: (
    type: "Sequence",
    name: "root",
    ports: {"foo": "bar", "_failureIf": "x > 1"},
    children: [
      (type: "AlwaysSuccess"),
      (type: "SetBlackboard", ports: {"value": "42", "output_key": "x"}),
    ],
  ),
)"#;

#[test]
fn loads_identical_tree_definition_from_json_yaml_toml_and_ron() {
    let expected = sample_def();
    for (format, text) in [
        (ConfigFormat::Json, JSON_XML),
        (ConfigFormat::Yaml, YAML_XML),
        (ConfigFormat::Toml, TOML_XML),
        (ConfigFormat::Ron, RON_XML),
    ] {
        let loader = ConfigLoader::new(format);
        let def = loader.load(text).unwrap_or_else(|err| {
            panic!("{format:?} load failed: {err}");
        });
        assert_eq!(def, expected, "{format:?}");
    }
}

#[test]
fn preserves_port_order_and_parses_subtree_reference_nodes() {
    let json = r#"{
      "id": "M",
      "root": {
        "subtree": "Sub",
        "name": "call",
        "ports": { "zeta": "1", "alpha": "2", "target": "{x}" }
      }
    }"#;
    let def = ConfigLoader::new(ConfigFormat::Json).load(json).unwrap();
    assert_eq!(def.id, "M");
    assert_eq!(
        def.root.kind,
        NodeDefKind::SubTreeRef {
            tree_id: "Sub".into()
        }
    );
    assert_eq!(def.root.instance_name.as_deref(), Some("call"));
    let ports: Vec<(&str, &str)> = def
        .root
        .ports
        .iter()
        .map(|port| (port.port.as_str(), port.value.as_str()))
        .collect();
    assert_eq!(
        ports,
        vec![("zeta", "1"), ("alpha", "2"), ("target", "{x}")]
    );
    assert!(def.root.children.is_empty());
}

#[test]
fn rejects_invalid_nodes_unknown_fields_and_non_string_ports() {
    let loader = ConfigLoader::new(ConfigFormat::Json);
    for (text, needle) in [
        (
            r#"{"id":"M","root":{"type":"AlwaysSuccess","subtree":"Sub"}}"#,
            "type",
        ),
        (r#"{"id":"M","root":{"name":"no_kind"}}"#, "type"),
        (r#"{"id":"M","root":{"subtree":""}}"#, "subtree"),
        (
            r#"{"id":"M","root":{"subtree":"Sub","children":[{"type":"AlwaysSuccess"}]}}"#,
            "children",
        ),
        (
            r#"{"id":"M","root":{"type":"AlwaysSuccess","bogus":1}}"#,
            "bogus",
        ),
        (r#"{"id":"M","root":{"type":""}}"#, "type"),
        (
            r#"{"id":"M","root":{"type":"AlwaysSuccess"},"extra":1}"#,
            "extra",
        ),
    ] {
        let err = loader.load(text).unwrap_err();
        assert!(err.to_string().contains(needle), "{text} => {err}");
    }

    let err = loader
        .load(r#"{"id":"M","root":{"type":"AlwaysSuccess","ports":{"value":42}}}"#)
        .unwrap_err();
    assert!(err.to_string().contains("JSON"), "{err}");

    let err = ConfigLoader::new(ConfigFormat::Yaml)
        .load("id: [unterminated")
        .unwrap_err();
    assert!(err.to_string().contains("YAML"), "{err}");
    let err = ConfigLoader::new(ConfigFormat::Toml)
        .load("id = ")
        .unwrap_err();
    assert!(err.to_string().contains("TOML"), "{err}");
    let err = ConfigLoader::new(ConfigFormat::Ron)
        .load("(id: ")
        .unwrap_err();
    assert!(err.to_string().contains("RON"), "{err}");
}

#[test]
fn writes_and_reloads_roundtrip_in_all_formats() {
    let def = sample_def();
    for format in [
        ConfigFormat::Json,
        ConfigFormat::Yaml,
        ConfigFormat::Toml,
        ConfigFormat::Ron,
    ] {
        let writer = ConfigWriter::new(format);
        let text = writer.write(&def).unwrap_or_else(|err| {
            panic!("{format:?} write failed: {err}");
        });
        let loaded = ConfigLoader::new(format)
            .load(&text)
            .unwrap_or_else(|err| panic!("{format:?} reload failed: {err}\n{text}"));
        assert_eq!(loaded, def, "{format:?}\n{text}");
    }
}

#[test]
fn infers_format_from_file_extension_for_load_and_write() {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let dir: PathBuf = std::env::temp_dir().join(format!(
        "playact2-config-test-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    fs::create_dir_all(&dir).unwrap();
    let def = sample_def();

    for (ext, format) in [
        ("json", ConfigFormat::Json),
        ("yaml", ConfigFormat::Yaml),
        ("yml", ConfigFormat::Yaml),
        ("toml", ConfigFormat::Toml),
        ("ron", ConfigFormat::Ron),
    ] {
        assert_eq!(ConfigFormat::from_extension(ext), Some(format));
        let path = dir.join(format!("tree.{ext}"));
        write_tree_file(&def, &path).unwrap();
        let loaded = load_tree_file(&path).unwrap();
        assert_eq!(loaded, def, "{ext}");
    }
    assert_eq!(ConfigFormat::from_extension("xml"), None);

    let bad_path = dir.join("tree.xml");
    let err = load_tree_file(&bad_path).unwrap_err();
    assert!(
        err.to_string().contains("xml") || err.to_string().contains("extension"),
        "{err}"
    );
    let err = write_tree_file(&def, &bad_path).unwrap_err();
    assert!(
        err.to_string().contains("xml") || err.to_string().contains("extension"),
        "{err}"
    );

    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn config_loaded_definition_executes_with_factory() {
    let json = r#"{
      "id": "Main",
      "root": {
        "type": "Sequence",
        "children": [
          { "type": "AlwaysSuccess" },
          {
            "type": "SetBlackboard",
            "ports": { "value": "hello", "output_key": "msg" }
          }
        ]
      }
    }"#;
    let def = ConfigLoader::new(ConfigFormat::Json).load(json).unwrap();
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    let builder = factory.build_definition(&def.root).unwrap();
    let mut tree = TreeBuilder::new().build(builder).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard().get(&Key::<String>::new("msg")).unwrap(),
        Some("hello".into())
    );
    assert!(
        !ConfigWriter::new(ConfigFormat::Json)
            .write(&def)
            .unwrap()
            .is_empty()
    );
}
