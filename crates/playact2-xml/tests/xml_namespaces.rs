use playact2::*;
use playact2_xml::XmlLoader;

#[test]
fn default_namespace_document_loads() {
    let xml = r#"
<root xmlns="urn:playact2:bt" PLAYACT_format="1" main_tree_to_execute="Main">
  <BehaviorTree ID="Main">
    <AlwaysSuccess name="leaf" />
  </BehaviorTree>
  <TreeNodesModel>
    <Action ID="AlwaysSuccess">
      <input_port name="unused" description="ignored metadata" />
    </Action>
  </TreeNodesModel>
</root>
"#;
    let def = XmlLoader::new().load(xml).unwrap();
    assert_eq!(def.id, "Main");
    assert_eq!(def.root.instance_name.as_deref(), Some("leaf"));
    assert!(def.root.ports.is_empty());
    assert_eq!(def.models.len(), 1);
    assert_eq!(def.models[0].id, "AlwaysSuccess");

    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    let mut tree = factory.instantiate_tree(&def).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}

#[test]
fn prefixed_elements_and_attributes_load() {
    let xml = r#"
<bt:root xmlns:bt="urn:playact2:bt" bt:PLAYACT_format="1" bt:main_tree_to_execute="Main">
  <bt:BehaviorTree bt:ID="Main">
    <bt:AlwaysSuccess bt:name="leaf" />
  </bt:BehaviorTree>
  <bt:TreeNodesModel>
    <bt:Action bt:ID="AlwaysSuccess">
      <bt:input_port bt:name="unused" bt:description="ignored metadata" />
    </bt:Action>
  </bt:TreeNodesModel>
</bt:root>
"#;
    let def = XmlLoader::new().load(xml).unwrap();
    assert_eq!(def.id, "Main");
    assert_eq!(def.root.instance_name.as_deref(), Some("leaf"));
    assert!(def.root.ports.is_empty());
    assert_eq!(def.models.len(), 1);
    assert_eq!(def.models[0].id, "AlwaysSuccess");
    assert_eq!(def.models[0].ports[0].name, "unused");

    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    let mut tree = factory.instantiate_tree(&def).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}
