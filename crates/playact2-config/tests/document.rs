use playact2::{Factory, NodeDef, NodeState, TreeDefinition, TreeLoader};
use playact2_config::{
    ConfigFormat, ConfigLoader, ConfigWriter, TreeDocument, load_tree_document_file,
    write_tree_document_file,
};

fn sample_document() -> TreeDocument {
    let main = TreeDefinition::new(
        "Main",
        NodeDef::new("Sequence").with_child(NodeDef::subtree_ref("Sub").with_instance_name("call")),
    );
    let sub = TreeDefinition::new(
        "Sub",
        NodeDef::new("Sequence").with_child(NodeDef::new("AlwaysSuccess")),
    );
    TreeDocument::new(main).with_subtree(sub)
}

#[test]
fn loads_document_with_subtrees_and_instantiates_via_factory() {
    let json = r#"{
      "id": "Main",
      "root": {
        "type": "Sequence",
        "children": [
          { "subtree": "Sub", "name": "call" }
        ]
      },
      "subtrees": [
        {
          "id": "Sub",
          "root": {
            "type": "Sequence",
            "children": [ { "type": "AlwaysSuccess" } ]
          }
        }
      ]
    }"#;
    let loader = ConfigLoader::new(ConfigFormat::Json);
    let document = loader.load_document(json).unwrap();
    assert_eq!(document.main.id, "Main");
    assert_eq!(document.subtrees.len(), 1);
    assert_eq!(document.subtrees[0].id, "Sub");

    // The tree-definition loading interface does not silently drop subtrees.
    let err = loader.load(json).unwrap_err();
    assert!(err.to_string().contains("subtrees"), "{err}");
    assert!(err.to_string().contains("load_document"), "{err}");

    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    document.register_subtrees(&mut factory).unwrap();
    assert!(factory.tree_definition("Sub").is_some());
    let mut tree = factory.instantiate_tree(&document.main).unwrap();
    assert_eq!(tree.node_count(), 4);
    assert!(
        tree.node_id("Sequence/call/Sequence/AlwaysSuccess")
            .is_some()
    );
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}

#[test]
fn rejects_duplicate_nested_and_empty_tree_ids() {
    let loader = ConfigLoader::new(ConfigFormat::Json);
    for (text, needle) in [
        (
            r#"{"id":"Main","root":{"type":"AlwaysSuccess"},"subtrees":[{"id":"Main","root":{"type":"AlwaysSuccess"}}]}"#,
            "duplicate",
        ),
        (
            r#"{"id":"Main","root":{"type":"AlwaysSuccess"},"subtrees":[{"id":"Sub","root":{"type":"AlwaysSuccess"}},{"id":"Sub","root":{"type":"AlwaysSuccess"}}]}"#,
            "duplicate",
        ),
        (
            r#"{"id":"Main","root":{"type":"AlwaysSuccess"},"subtrees":[{"id":"Sub","root":{"type":"AlwaysSuccess"},"subtrees":[{"id":"Leaf","root":{"type":"AlwaysSuccess"}}]}]}"#,
            "nested",
        ),
        (r#"{"id":"","root":{"type":"AlwaysSuccess"}}"#, "id"),
        (
            r#"{"id":"Main","root":{"type":"AlwaysSuccess"},"subtrees":[{"id":"","root":{"type":"AlwaysSuccess"}}]}"#,
            "id",
        ),
    ] {
        let err = loader.load_document(text).unwrap_err();
        assert!(err.to_string().contains(needle), "{text} => {err}");
    }
}

#[test]
fn write_document_roundtrips_in_all_formats_and_files() {
    let doc = sample_document();
    for format in [
        ConfigFormat::Json,
        ConfigFormat::Yaml,
        ConfigFormat::Toml,
        ConfigFormat::Ron,
    ] {
        let writer = ConfigWriter::new(format);
        let text = writer.write_document(&doc).unwrap_or_else(|err| {
            panic!("{format:?} write_document failed: {err}");
        });
        let loaded = ConfigLoader::new(format)
            .load_document(&text)
            .unwrap_or_else(|err| panic!("{format:?} reload failed: {err}\n{text}"));
        assert_eq!(loaded, doc, "{format:?}\n{text}");
    }

    let dir = std::env::temp_dir().join(format!("playact2-config-doc-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("trees.yaml");
    write_tree_document_file(&doc, &path).unwrap();
    let loaded = load_tree_document_file(&path).unwrap();
    assert_eq!(loaded, doc);
    std::fs::remove_dir_all(&dir).unwrap();
}
