use playact2::*;
use playact2_xml::XmlLoader;

fn factory() -> Factory {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    factory
}

#[test]
fn reserved_non_condition_attributes_are_accepted_and_ignored() {
    let xml = r#"<root PLAYACT_format="1" main_tree_to_execute="Main">
  <BehaviorTree ID="Main" _description="this is my tree">
    <Sequence _description="seq desc">
      <AlwaysSuccess name="first" _description="this is my action" _fullpath="/Sequence/first" _uid="7" />
      <SubTree ID="Sub" name="second" _description="this is a subtree" />
    </Sequence>
  </BehaviorTree>
  <BehaviorTree ID="Sub" _description="this is a subtree">
    <AlwaysSuccess name="third" />
  </BehaviorTree>
</root>"#;
    let def = XmlLoader::new().load(xml).unwrap();
    let root = &def.root;
    assert_eq!(root.instance_name, None);
    assert!(
        root.ports.is_empty(),
        "reserved attrs must not become ports: {:?}",
        root.ports
    );
    assert_eq!(root.children.len(), 2);
    assert!(
        root.children[0].ports.is_empty(),
        "{:?}",
        root.children[0].ports
    );
    assert_eq!(root.children[1].ports.len(), 1);
    assert_eq!(root.children[1].ports[0].port, "ID");
    assert_eq!(root.children[1].ports[0].value, "Sub");
    assert_eq!(root.children[1].children.len(), 1);

    let mut tree = factory().instantiate_tree(&def).unwrap();
    assert_eq!(tree.node_count(), 4);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert!(tree.node_id("Sequence/first").is_some());
    assert!(tree.node_id("Sequence/second/third").is_some());
}

#[test]
fn condition_attributes_remain_rejected_by_default_but_descriptions_do_not() {
    let condition_xml = r#"<root PLAYACT_format="1" main_tree_to_execute="M">
  <BehaviorTree ID="M">
    <Sequence><AlwaysSuccess _failureIf="x" _description="ok"/></Sequence>
  </BehaviorTree>
</root>"#;
    let err = XmlLoader::new().load(condition_xml).unwrap_err();
    assert!(err.to_string().contains("not supported"), "{err}");

    let def = XmlLoader::new()
        .with_script_conditions()
        .load(condition_xml)
        .unwrap();
    let leaf = &def.root.children[0];
    assert_eq!(
        leaf.ports
            .iter()
            .map(|port| port.port.as_str())
            .collect::<Vec<_>>(),
        vec!["_failureIf"]
    );
}
