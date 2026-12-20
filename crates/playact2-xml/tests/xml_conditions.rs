use playact2::{NodeDef, NodeDefKind, TreeDefinition, TreeLoader};
use playact2_xml::{XmlLoader, write_xml};

#[test]
fn opt_in_loader_parses_condition_attributes_in_canonical_order() {
    let xml = r#"
<root PLAYACT_format="1" main_tree_to_execute="M">
  <BehaviorTree ID="M">
    <AlwaysSuccess name="a" foo="bar"
      _onStart="s" _onlyIf="o" _failureIf="f" _post="p"
      _onSuccess="ok" _onFailure="bad" _while="w"
      _skipIf="sk" _successIf="su" _onHalted="h" />
  </BehaviorTree>
</root>
"#;
    let err = XmlLoader::new().load(xml).unwrap_err();
    assert!(err.to_string().contains("not supported"), "{err}");

    let def = XmlLoader::new().with_script_conditions().load(xml).unwrap();
    assert_eq!(def.id, "M");
    assert_eq!(def.root.instance_name.as_deref(), Some("a"));
    let ports: Vec<(&str, &str)> = def
        .root
        .ports
        .iter()
        .map(|port| (port.port.as_str(), port.value.as_str()))
        .collect();
    assert_eq!(
        ports,
        vec![
            ("foo", "bar"),
            ("_failureIf", "f"),
            ("_successIf", "su"),
            ("_skipIf", "sk"),
            ("_while", "w"),
            ("_onlyIf", "o"),
            ("_onStart", "s"),
            ("_onSuccess", "ok"),
            ("_onFailure", "bad"),
            ("_onHalted", "h"),
            ("_post", "p"),
        ]
    );

    let unknown = r#"<root PLAYACT_format="1" main_tree_to_execute="M"><BehaviorTree ID="M"><AlwaysSuccess _bogus="x"/></BehaviorTree></root>"#;
    let err = XmlLoader::new()
        .with_script_conditions()
        .load(unknown)
        .unwrap_err();
    assert!(err.to_string().contains("not supported"), "{err}");
}

#[test]
fn opt_in_loader_preserves_subtree_condition_attributes_on_wrapper() {
    let xml = r#"
<root PLAYACT_format="1" main_tree_to_execute="Main">
  <BehaviorTree ID="Main">
    <SubTree ID="Sub" name="call" target="{x}" _failureIf="flag == 1" />
  </BehaviorTree>
  <BehaviorTree ID="Sub">
    <AlwaysSuccess value="{target}" />
  </BehaviorTree>
</root>
"#;
    let def = XmlLoader::new().with_script_conditions().load(xml).unwrap();
    assert_eq!(
        def.root.kind,
        NodeDefKind::Node {
            registration_name: "SubTree".into()
        }
    );
    assert_eq!(def.root.instance_name.as_deref(), Some("call"));
    let ports: Vec<(&str, &str)> = def
        .root
        .ports
        .iter()
        .map(|port| (port.port.as_str(), port.value.as_str()))
        .collect();
    assert_eq!(ports, vec![("ID", "Sub"), ("_failureIf", "flag == 1")]);
    assert_eq!(def.root.children.len(), 1);
    let inner_ports: Vec<(&str, &str)> = def.root.children[0]
        .ports
        .iter()
        .map(|port| (port.port.as_str(), port.value.as_str()))
        .collect();
    assert_eq!(inner_ports, vec![("value", "{x}")]);
}

#[test]
fn writer_roundtrips_condition_attributes() {
    let def = TreeDefinition::new(
        "M",
        NodeDef::new("AlwaysSuccess")
            .with_port("foo", "bar")
            .with_port("_failureIf", "x < 1 && y > 2")
            .with_port("_onSuccess", "let done = true"),
    );
    let xml = write_xml(&def).unwrap();
    assert!(
        xml.contains("_failureIf=\"x &lt; 1 &amp;&amp; y &gt; 2\""),
        "{xml}"
    );
    assert!(xml.contains("_onSuccess=\"let done = true\""), "{xml}");
    let loaded = XmlLoader::new()
        .with_script_conditions()
        .load(&xml)
        .unwrap();
    assert_eq!(loaded, def);
}

#[test]
fn writer_preserves_condition_attributes_on_subtree_ref() {
    let subtree = NodeDef::new("SubTree")
        .with_instance_name("call")
        .with_port("ID", "Sub")
        .with_port("_failureIf", "flag == 1")
        .with_child(NodeDef::new("AlwaysSuccess"));
    let def = TreeDefinition::new("Main", subtree);
    let xml = write_xml(&def).unwrap();
    assert!(
        xml.contains("<SubTree ID=\"Sub\" name=\"call\" _failureIf=\"flag == 1\" />"),
        "{xml}"
    );
    let loaded = XmlLoader::new()
        .with_script_conditions()
        .load(&xml)
        .unwrap();
    assert_eq!(loaded, def);
}

#[test]
fn opt_in_xml_conditions_work_end_to_end_with_script_compiler() {
    use std::sync::Arc;

    use playact2::{Blackboard, Factory, Key, NodeState, TreeBuilder};
    use playact2_script::ScriptConditionCompiler;

    let xml = r#"
<root PLAYACT_format="1" main_tree_to_execute="M">
  <BehaviorTree ID="M">
    <AlwaysSuccess _failureIf="x == 1" _onFailure="let res = &quot;failed&quot;" />
  </BehaviorTree>
</root>
"#;
    let def = XmlLoader::new().with_script_conditions().load(xml).unwrap();
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    factory.set_condition_compiler(Arc::new(ScriptConditionCompiler));
    let builder = factory.build_definition(&def.root).unwrap();

    let mut bb = Blackboard::new();
    bb.set(&Key::<i32>::new("x"), 1).unwrap();
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(builder)
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert_eq!(
        tree.blackboard().get(&Key::<String>::new("res")).unwrap(),
        Some("failed".into())
    );
}
