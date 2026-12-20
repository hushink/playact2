use playact2::{
    NodeDef, NodeDefKind, NodeModel, NodeModelKind, PortModelDirection, TreeDefinition, TreeLoader,
};
use playact2_xml::{XmlLoader, write_xml};

fn load(xml: &str) -> TreeDefinition {
    XmlLoader::new()
        .load(xml)
        .unwrap_or_else(|err| panic!("load failed: {err}"))
}

fn find_node<'a>(node: &'a NodeDef, registration_name: &str) -> Option<&'a NodeDef> {
    if matches!(&node.kind, NodeDefKind::Node { registration_name: name } if name == registration_name)
    {
        return Some(node);
    }
    node.children
        .iter()
        .find_map(|child| find_node(child, registration_name))
}

fn port<'a>(node: &'a NodeDef, name: &str) -> Option<&'a str> {
    node.ports
        .iter()
        .find(|port| port.port == name)
        .map(|port| port.value.as_str())
}

#[test]
fn subtree_model_defaults_fill_missing_remaps_and_explicit_wins() {
    let xml = r#"<root PLAYACT_format="1" main_tree_to_execute="Main">
  <TreeNodesModel>
    <SubTree ID="Child">
      <input_port name="in_value" default="42" />
      <input_port name="in_name" />
      <input_port name="empty_note" default="" />
      <output_port name="out_result" default="{output}" />
      <output_port name="out_state" />
      <inout_port name="shared" default="init" />
    </SubTree>
  </TreeNodesModel>
  <BehaviorTree ID="Main">
    <Sequence>
      <SubTree ID="Child" name="first" in_name="{my_name}" out_state="{my_state}" />
      <SubTree ID="Child" name="second" in_value="7" in_name="literal" empty_note="x" out_result="{r}" out_state="s" shared="v" />
    </Sequence>
  </BehaviorTree>
  <BehaviorTree ID="Child">
    <MoveTo target="{in_value}" extra="{in_name}" empty="{empty_note}" out="{out_result}" state="{out_state}" shared="{shared}" />
  </BehaviorTree>
</root>"#;
    let def = load(xml);
    let subtrees = &def.root.children;
    assert_eq!(subtrees.len(), 2);
    let first = find_node(&subtrees[0], "MoveTo").unwrap();
    assert_eq!(port(first, "target"), Some("42"));
    assert_eq!(port(first, "extra"), Some("{my_name}"));
    assert_eq!(port(first, "empty"), Some(""));
    assert_eq!(port(first, "out"), Some("{output}"));
    assert_eq!(port(first, "state"), Some("{my_state}"));
    assert_eq!(port(first, "shared"), Some("init"));

    let second = find_node(&subtrees[1], "MoveTo").unwrap();
    assert_eq!(port(second, "target"), Some("7"));
    assert_eq!(port(second, "extra"), Some("literal"));
    assert_eq!(port(second, "empty"), Some("x"));
    assert_eq!(port(second, "out"), Some("{r}"));
    assert_eq!(port(second, "state"), Some("s"));
    assert_eq!(port(second, "shared"), Some("v"));
}

#[test]
fn subtree_autoremap_keeps_identity_mapping_and_skips_defaults() {
    let xml = r#"<root PLAYACT_format="1" main_tree_to_execute="Main">
  <TreeNodesModel>
    <SubTree ID="Child">
      <input_port name="in_value" default="42" />
      <output_port name="out" />
    </SubTree>
  </TreeNodesModel>
  <BehaviorTree ID="Main">
    <Sequence>
      <SubTree ID="Child" name="auto" _autoremap="true" />
      <SubTree ID="Child" name="strict" _autoremap="false" />
    </Sequence>
  </BehaviorTree>
  <BehaviorTree ID="Child">
    <MoveTo target="{in_value}" out="{out}" />
  </BehaviorTree>
</root>"#;
    let def = load(xml);
    let auto = &def.root.children[0];
    assert_eq!(
        auto.ports
            .iter()
            .map(|p| p.port.as_str())
            .collect::<Vec<_>>(),
        vec!["ID"]
    );
    let auto_node = find_node(auto, "MoveTo").unwrap();
    assert_eq!(port(auto_node, "target"), Some("{in_value}"));
    assert_eq!(port(auto_node, "out"), Some("{out}"));

    let strict_node = find_node(&def.root.children[1], "MoveTo").unwrap();
    assert_eq!(port(strict_node, "target"), Some("42"));
    assert_eq!(port(strict_node, "out"), Some("{out}"));
}

#[test]
fn empty_model_default_is_preserved_and_written() {
    let xml = r#"<root PLAYACT_format="1" main_tree_to_execute="Main">
  <TreeNodesModel>
    <SubTree ID="Child">
      <input_port name="note" default="" />
    </SubTree>
  </TreeNodesModel>
  <BehaviorTree ID="Main">
    <SubTree ID="Child" />
  </BehaviorTree>
  <BehaviorTree ID="Child">
    <AlwaysSuccess />
  </BehaviorTree>
</root>"#;
    let def = load(xml);
    assert_eq!(
        def.models,
        vec![NodeModel::new(NodeModelKind::SubTree, "Child").with_port(
            playact2::PortModel::new(PortModelDirection::Input, "note").with_default("")
        )]
    );
    let written = write_xml(&def).unwrap();
    assert!(
        written.contains(r#"<input_port name="note" default="" />"#),
        "{written}"
    );
    assert_eq!(load(&written), def);
}
