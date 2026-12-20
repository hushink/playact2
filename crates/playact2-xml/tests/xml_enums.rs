use std::sync::Arc;

use playact2::{Blackboard, Factory, Key, NodeState, TreeBuilder, TreeLoader};
use playact2_script::{ScriptEnums, ScriptFactoryExt};
use playact2_xml::XmlLoader;

#[test]
fn xml_script_nodes_and_conditions_share_script_enums() {
    let xml = r#"
<root PLAYACT_format="1" main_tree_to_execute="M">
  <BehaviorTree ID="M">
    <Sequence>
      <Script code="let color = BLUE" />
      <AlwaysSuccess _failureIf="mode == DANGER" _onFailure="let blocked = &quot;yes&quot;" />
      <ScriptCondition code="color == BLUE" />
    </Sequence>
  </BehaviorTree>
</root>
"#;
    let def = XmlLoader::new().with_script_conditions().load(xml).unwrap();
    let enums = Arc::new(
        ScriptEnums::new()
            .with_enum("BLUE", 3)
            .with_enum("DANGER", 2),
    );
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    factory
        .register_script_nodes(Some(Arc::clone(&enums)))
        .unwrap();
    factory.set_script_condition_compiler(Some(Arc::clone(&enums)));
    let builder = factory.build_definition(&def.root).unwrap();

    let mut bb = Blackboard::new();
    bb.set(&Key::<i64>::new("mode"), 2).unwrap();
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(builder)
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert_eq!(
        tree.blackboard().get(&Key::<i64>::new("color")).unwrap(),
        Some(3)
    );
    assert_eq!(
        tree.blackboard()
            .get(&Key::<String>::new("blocked"))
            .unwrap(),
        Some("yes".into())
    );

    let builder = factory.build_definition(&def.root).unwrap();
    let mut bb = Blackboard::new();
    bb.set(&Key::<i64>::new("mode"), 1).unwrap();
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(builder)
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert!(!tree.blackboard().contains("blocked"));
}
