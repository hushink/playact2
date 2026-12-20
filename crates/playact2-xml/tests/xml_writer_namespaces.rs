use playact2::{NodeDef, NodeModel, NodeModelKind, TreeDefinition, TreeLoader};
use playact2_xml::{XmlLoader, XmlWriter};

#[test]
fn writer_default_namespace_round_trips_through_loader() {
    let def = TreeDefinition::new(
        "Main",
        NodeDef::new("Sequence").with_child(NodeDef::new("AlwaysSuccess")),
    );
    let xml = XmlWriter::new()
        .with_default_namespace("urn:playact2:test")
        .write(&def)
        .unwrap();
    assert!(
        xml.contains(
            "<root PLAYACT_format=\"1\" xmlns=\"urn:playact2:test\" main_tree_to_execute=\"Main\">"
        ),
        "{xml}"
    );
    let loaded = XmlLoader::new().load(&xml).unwrap();
    assert_eq!(loaded, def);
}

#[test]
fn writer_node_models_supports_default_namespace() {
    let models = NodeModel::new(NodeModelKind::Action, "AlwaysSuccess");
    let xml = XmlWriter::new()
        .with_default_namespace("urn:playact2:models")
        .write_node_models(&[models])
        .unwrap();
    assert!(
        xml.contains("<root PLAYACT_format=\"1\" xmlns=\"urn:playact2:models\">"),
        "{xml}"
    );
}
