use std::sync::Arc;

use playact2::{Blackboard, Factory, Key, NodeDef, NodeState, Tree, TreeBuilder};
use playact2_script::{ScriptEnums, ScriptFactoryExt};

fn build_tree(factory: &Factory, def: &NodeDef, bb: Blackboard) -> Tree {
    let builder = match factory.build_definition(def) {
        Ok(builder) => builder,
        Err(err) => panic!("build_definition failed: {err}"),
    };
    TreeBuilder::new()
        .with_blackboard(bb)
        .build(builder)
        .unwrap()
}

#[test]
fn register_script_nodes_binds_shared_enums_for_definition_loading() {
    let enums = Arc::new(ScriptEnums::new().with_enum("RED", 1).with_enum("BLUE", 3));
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    factory
        .register_script_nodes(Some(Arc::clone(&enums)))
        .unwrap();
    for name in ["Script", "ScriptCondition", "Precondition", "TestNode"] {
        assert!(factory.contains(name), "missing {name}");
    }
    // Duplicate registration errors with the default options.
    assert!(
        factory
            .register_script_nodes(Some(Arc::clone(&enums)))
            .is_err()
    );

    let mut bb = Blackboard::new();
    bb.set(&Key::<i32>::new("color"), 0).unwrap();
    let def = NodeDef::new("Script").with_port("code", "color = BLUE");
    let mut tree = build_tree(&factory, &def, bb);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard().get(&Key::<i32>::new("color")).unwrap(),
        Some(3)
    );

    let mut bb = Blackboard::new();
    bb.set(&Key::<i64>::new("color"), 3).unwrap();
    let def = NodeDef::new("ScriptCondition").with_port("code", "color == BLUE");
    let mut tree = build_tree(&factory, &def, bb);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    tree.blackboard_mut()
        .set(&Key::<i64>::new("color"), 1)
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);

    let mut bb = Blackboard::new();
    bb.set(&Key::<i64>::new("mode"), 3).unwrap();
    let def = NodeDef::new("Precondition")
        .with_port("if", "mode == BLUE")
        .with_child(NodeDef::new("AlwaysSuccess"));
    let mut tree = build_tree(&factory, &def, bb);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    tree.blackboard_mut()
        .set(&Key::<i64>::new("mode"), 1)
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);

    let def = NodeDef::new("TestNode");
    let mut tree = build_tree(&factory, &def, Blackboard::new());
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}

#[test]
fn script_enum_table_is_shared_with_switch_nodes() {
    let enums = Arc::new(ScriptEnums::new().with_enum("RED", 1).with_enum("BLUE", 2));
    let def = NodeDef::new("Switch2")
        .with_port("variable", "RED")
        .with_port("case_1", "1")
        .with_port("case_2", "BLUE")
        .with_child(NodeDef::new("AlwaysSuccess"))
        .with_child(NodeDef::new("AlwaysFailure"))
        .with_child(NodeDef::new("AlwaysFailure"));

    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    factory
        .register_script_nodes(Some(Arc::clone(&enums)))
        .unwrap();
    let mut tree = build_tree(&factory, &def, Blackboard::new());
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);

    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    factory.set_script_condition_compiler(Some(enums));
    let mut tree = build_tree(&factory, &def, Blackboard::new());
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}

#[test]
fn set_script_condition_compiler_uses_enums_when_supplied() {
    let enums = Arc::new(ScriptEnums::new().with_enum("DANGER", 2));
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    factory.set_script_condition_compiler(Some(Arc::clone(&enums)));
    let def = NodeDef::new("AlwaysSuccess")
        .with_port("_failureIf", "mode == DANGER")
        .with_port("_onFailure", "let result = \"blocked\"");

    let mut bb = Blackboard::new();
    bb.set(&Key::<i64>::new("mode"), 2).unwrap();
    let mut tree = build_tree(&factory, &def, bb);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert_eq!(
        tree.blackboard()
            .get(&Key::<String>::new("result"))
            .unwrap(),
        Some("blocked".into())
    );

    let mut bb = Blackboard::new();
    bb.set(&Key::<i64>::new("mode"), 1).unwrap();
    let mut tree = build_tree(&factory, &def, bb);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert!(!tree.blackboard().contains("result"));

    let mut plain = Factory::new();
    plain.register_builtins().unwrap();
    plain.set_script_condition_compiler(None);
    let def = NodeDef::new("AlwaysSuccess").with_port("_failureIf", "x == 1");
    let mut bb = Blackboard::new();
    bb.set(&Key::<i32>::new("x"), 1).unwrap();
    let mut tree = build_tree(&plain, &def, bb);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
}
