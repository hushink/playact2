use playact2::*;
use playact2_script::{ScriptFactoryExt, ScriptNode};
use playact2_xml::XmlLoader;

#[derive(BTNode)]
#[node(name = "RequireOut", kind = "condition")]
struct RequireOut {
    #[port(input)]
    value: Input<i64>,
}

impl Node for RequireOut {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        if self.value.get(ctx)? == 5 {
            Ok(Status::Success)
        } else {
            Ok(Status::Failure)
        }
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Condition
    }
}

fn factory() -> Factory {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    factory.register_script_nodes(None).unwrap();
    factory.register_ports::<RequireOut>().unwrap();
    factory
}

fn port_map<'a>(node: &'a NodeDef, port: &str) -> Option<&'a str> {
    node.ports
        .iter()
        .find(|p| p.port == port)
        .map(|p| p.value.as_str())
}

#[test]
fn runtime_subtree_remapping_rewrites_script_node_ports() {
    let mut factory = factory();
    factory.set_runtime_subtree_remapping(true);
    factory
        .register_tree_definition(TreeDefinition::new(
            "Setter",
            NodeDef::new("Script")
                .with_instance_name("set")
                .with_port("code", "let result = 5"),
        ))
        .unwrap();
    let main = TreeDefinition::new(
        "Main",
        NodeDef::new("Sequence")
            .with_instance_name("root")
            .with_child(NodeDef::subtree_ref("Setter").with_port("result", "{out}"))
            .with_child(NodeDef::new("RequireOut").with_port("value", "{out}")),
    );
    let mut tree = factory.instantiate_tree(&main).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard().get(&Key::<i64>::new("out")).unwrap(),
        Some(5)
    );
    assert_eq!(
        tree.blackboard().get(&Key::<i64>::new("result")).unwrap(),
        None
    );
}

#[test]
fn runtime_subtree_remapping_rewrites_condition_scripts() {
    let mut factory = factory();
    factory.set_runtime_subtree_remapping(true);
    factory.set_script_condition_compiler(None);
    factory
        .register_tree_definition(TreeDefinition::new(
            "Check",
            NodeDef::new("AlwaysSuccess").with_port("_failureIf", "result == 1"),
        ))
        .unwrap();
    let make = |flag_key: &str| {
        TreeDefinition::new(
            "Main",
            NodeDef::subtree_ref("Check").with_port("result", flag_key),
        )
    };
    let mut failing = factory.instantiate_tree(&make("{flag}")).unwrap();
    failing
        .blackboard_mut()
        .set(&Key::<i64>::new("flag"), 1)
        .unwrap();
    assert_eq!(failing.tick_once().unwrap(), NodeState::Failure);
    assert_eq!(
        failing
            .blackboard()
            .get(&Key::<i64>::new("result"))
            .unwrap(),
        None
    );

    let mut passing = factory.instantiate_tree(&make("{flag}")).unwrap();
    passing
        .blackboard_mut()
        .set(&Key::<i64>::new("flag"), 0)
        .unwrap();
    assert_eq!(passing.tick_once().unwrap(), NodeState::Success);
}

#[test]
fn xml_subtree_expansion_rewrites_script_node_and_condition_keys() {
    let xml = r#"
<root PLAYACT_format="1" main_tree_to_execute="Main">
  <BehaviorTree ID="Main">
    <Sequence>
      <SubTree ID="Setter" result="{out}" flag="{input_flag}" />
      <SubTree ID="Cond" flag="{input_flag}" />
      <RequireOut value="{out}" />
    </Sequence>
  </BehaviorTree>
  <BehaviorTree ID="Setter">
    <Script code="let result = flag + 1" />
  </BehaviorTree>
  <BehaviorTree ID="Cond">
    <ScriptCondition code="flag == 4" />
  </BehaviorTree>
</root>
"#;
    let def = XmlLoader::new().with_script_conditions().load(xml).unwrap();
    let setter = &def.root.children[0].children[0];
    assert_eq!(port_map(setter, "code"), Some("let out = input_flag + 1"));
    let cond = &def.root.children[1].children[0];
    assert_eq!(port_map(cond, "code"), Some("input_flag == 4"));

    let mut tree = factory().instantiate_tree(&def).unwrap();
    tree.blackboard_mut()
        .set(&Key::<i64>::new("input_flag"), 4)
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard().get(&Key::<i64>::new("out")).unwrap(),
        Some(5)
    );
    assert_eq!(
        tree.blackboard().get(&Key::<i64>::new("result")).unwrap(),
        None
    );
}

#[test]
fn xml_condition_attributes_and_nested_subtrees_compose_remapping() {
    let xml = r#"
<root PLAYACT_format="1" main_tree_to_execute="Main">
  <BehaviorTree ID="Main">
    <SubTree ID="Outer" out="{out}" flag="{input_flag}" />
  </BehaviorTree>
  <BehaviorTree ID="Outer">
    <Sequence>
      <SubTree ID="Inner" result="{out}" />
      <AlwaysSuccess _skipIf="flag == 5" />
    </Sequence>
  </BehaviorTree>
  <BehaviorTree ID="Inner">
    <Script code="let result = 7" />
  </BehaviorTree>
</root>
"#;
    let def = XmlLoader::new().with_script_conditions().load(xml).unwrap();
    let outer_root = &def.root.children[0];
    let inner_script = &outer_root.children[0].children[0];
    assert_eq!(port_map(inner_script, "code"), Some("let out = 7"));
    let skip_node = &outer_root.children[1];
    assert_eq!(port_map(skip_node, "_skipIf"), Some("input_flag == 5"));

    let mut factory = factory();
    factory.set_script_condition_compiler(None);
    let mut tree = factory.instantiate_tree(&def).unwrap();
    tree.blackboard_mut()
        .set(&Key::<i64>::new("input_flag"), 0)
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard().get(&Key::<i64>::new("out")).unwrap(),
        Some(7)
    );
}

#[test]
fn xml_literal_remapping_leaves_script_keys_unchanged() {
    let xml = r#"
<root PLAYACT_format="1" main_tree_to_execute="Main">
  <BehaviorTree ID="Main">
    <SubTree ID="Lit" result="5" />
  </BehaviorTree>
  <BehaviorTree ID="Lit">
    <Script code="let result = 1" />
  </BehaviorTree>
</root>
"#;
    let def = XmlLoader::new().load(xml).unwrap();
    let script = &def.root.children[0];
    assert_eq!(port_map(script, "code"), Some("let result = 1"));
    let _ = ScriptNode::new("1").unwrap();
}
