use playact2::{NodeDef, NodeDefKind, TreeDefinition, TreeLoader};
use playact2_xml::XmlLoader;

fn load(xml: &str) -> Result<TreeDefinition, String> {
    XmlLoader::new().load(xml).map_err(|err| err.to_string())
}

fn strict_load(xml: &str) -> Result<TreeDefinition, String> {
    XmlLoader::new()
        .with_strict_subtree_ports()
        .load(xml)
        .map_err(|err| err.to_string())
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

fn model(ports: &str) -> String {
    format!(
        r#"<root PLAYACT_format="1" main_tree_to_execute="Main">
  <TreeNodesModel>
    <SubTree ID="Child">
      {ports}
    </SubTree>
  </TreeNodesModel>
  <BehaviorTree ID="Main">
    <SubTree ID="Child" />
  </BehaviorTree>
  <BehaviorTree ID="Child">
    <MoveTo target="{{in_value}}" out="{{out_value}}" state="{{state}}" />
  </BehaviorTree>
</root>"#
    )
}

#[test]
fn default_loader_does_not_require_model_ports() {
    let def = load(&model(
        r#"<input_port name="in_value" /><output_port name="out_value" /><inout_port name="state" />"#,
    ))
    .expect("default loader keeps the previous lenient behavior");
    let node = find_node(&def.root, "MoveTo").unwrap();
    assert_eq!(port(node, "target"), Some("{in_value}"));
    assert_eq!(port(node, "out"), Some("{out_value}"));
    assert_eq!(port(node, "state"), Some("{state}"));
}

#[test]
fn strict_loader_rejects_missing_mandatory_ports() {
    for (ports, missing) in [
        (r#"<input_port name="in_value" />"#, "in_value"),
        (r#"<output_port name="out_value" />"#, "out_value"),
        (r#"<inout_port name="state" />"#, "state"),
        (
            r#"<input_port name="in_value" default="42" /><output_port name="out_value" />"#,
            "out_value",
        ),
    ] {
        let err = strict_load(&model(ports)).expect_err("expected missing mandatory port error");
        assert!(err.contains("mandatory"), "{err}");
        assert!(err.contains(missing), "{err}");
        assert!(err.contains("Child"), "{err}");
    }
}

#[test]
fn strict_loader_accepts_remaps_defaults_and_autoremap() {
    let explicit = r#"<root PLAYACT_format="1" main_tree_to_execute="Main">
  <TreeNodesModel>
    <SubTree ID="Child">
      <input_port name="in_value" />
      <output_port name="out_value" />
      <inout_port name="state" />
    </SubTree>
  </TreeNodesModel>
  <BehaviorTree ID="Main">
    <SubTree ID="Child" in_value="{a}" out_value="{b}" state="s" />
  </BehaviorTree>
  <BehaviorTree ID="Child">
    <MoveTo target="{in_value}" out="{out_value}" state="{state}" />
  </BehaviorTree>
</root>"#;
    let def = strict_load(explicit).unwrap();
    let node = find_node(&def.root, "MoveTo").unwrap();
    assert_eq!(port(node, "target"), Some("{a}"));
    assert_eq!(port(node, "out"), Some("{b}"));
    assert_eq!(port(node, "state"), Some("s"));

    let defaults = model(
        r#"<input_port name="in_value" default="42" /><output_port name="out_value" default="" /><inout_port name="state" default="idle" />"#,
    );
    let def = strict_load(&defaults).unwrap();
    let node = find_node(&def.root, "MoveTo").unwrap();
    assert_eq!(port(node, "target"), Some("42"));
    assert_eq!(port(node, "out"), Some(""));
    assert_eq!(port(node, "state"), Some("idle"));

    let autoremap = r#"<root PLAYACT_format="1" main_tree_to_execute="Main">
  <TreeNodesModel>
    <SubTree ID="Child">
      <input_port name="in_value" />
      <output_port name="out_value" />
    </SubTree>
  </TreeNodesModel>
  <BehaviorTree ID="Main">
    <SubTree ID="Child" _autoremap="true" />
  </BehaviorTree>
  <BehaviorTree ID="Child">
    <MoveTo target="{in_value}" out="{out_value}" />
  </BehaviorTree>
</root>"#;
    let def = strict_load(autoremap).unwrap();
    let node = find_node(&def.root, "MoveTo").unwrap();
    assert_eq!(port(node, "target"), Some("{in_value}"));
    assert_eq!(port(node, "out"), Some("{out_value}"));
}
