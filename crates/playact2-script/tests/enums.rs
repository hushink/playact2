use std::sync::Arc;

use playact2::{AlwaysSuccess, Blackboard, Factory, Key, NodeDef, NodeState, TreeBuilder, node};
use playact2_script::{
    BlackboardEnv, PreconditionNode, ScriptConditionCompilerWithEnums, ScriptConditionNode,
    ScriptEnums, ScriptNode, ScriptValue, eval_script,
};

#[test]
fn script_evaluates_enum_constants_and_assignments() {
    let enums = ScriptEnums::new()
        .with_enum("RED", 1)
        .with_enum("BLUE", 3)
        .with_enum("GREEN", 5)
        .with_enum("THE_ANSWER", 42);
    assert_eq!(enums.get("BLUE"), Some(3));
    assert_eq!(enums.get("MISSING"), None);
    assert!(enums.contains("RED"));
    assert_eq!(enums.len(), 4);
    assert!(!enums.is_empty());

    let mut bb = Blackboard::new();
    bb.set(&Key::<i32>::new("level"), 0).unwrap();
    let mut env = BlackboardEnv::with_enums(&mut bb, &enums);
    let value = eval_script(
        "let A = THE_ANSWER; let color1 = RED; let color2 = BLUE; let color3 = GREEN; \
         level = GREEN; A == 42 && color2 > color1",
        &mut env,
    )
    .unwrap();
    assert_eq!(value, ScriptValue::Int(1));
    drop(env);

    assert_eq!(bb.get(&Key::<i64>::new("A")).unwrap(), Some(42));
    assert_eq!(bb.get(&Key::<i64>::new("color1")).unwrap(), Some(1));
    assert_eq!(bb.get(&Key::<i64>::new("color2")).unwrap(), Some(3));
    assert_eq!(bb.get(&Key::<i64>::new("color3")).unwrap(), Some(5));
    assert_eq!(bb.get(&Key::<i32>::new("level")).unwrap(), Some(5));

    // Variables take precedence over enum constants; a same-named variable shadows the enum.
    let mut shadowed = Blackboard::new();
    shadowed.set(&Key::<i64>::new("RED"), 100).unwrap();
    let mut env = BlackboardEnv::with_enums(&mut shadowed, &enums);
    assert_eq!(
        eval_script("RED + 1", &mut env).unwrap(),
        ScriptValue::Int(101)
    );
    drop(env);

    // Unknown identifiers still error.
    let mut empty = Blackboard::new();
    let mut env = BlackboardEnv::with_enums(&mut empty, &enums);
    let err = eval_script("UNKNOWN", &mut env).unwrap_err();
    assert!(err.to_string().contains("UNKNOWN"), "{err}");
}

#[test]
fn script_nodes_use_enum_table() {
    let enums = Arc::new(
        ScriptEnums::new()
            .with_enum("BATT", 1)
            .with_enum("CONTROLLER", 2),
    );

    let mut bb = Blackboard::new();
    bb.set(&Key::<bool>::new("is_batt"), false).unwrap();
    let script = ScriptNode::new("let device = BATT; is_batt = device == BATT")
        .unwrap()
        .with_enums(Arc::clone(&enums));
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(node(script))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard().get(&Key::<i64>::new("device")).unwrap(),
        Some(1)
    );
    assert_eq!(
        tree.blackboard().get(&Key::<bool>::new("is_batt")).unwrap(),
        Some(true)
    );

    let mut bb = Blackboard::new();
    bb.set(&Key::<i64>::new("device"), 2).unwrap();
    let condition = ScriptConditionNode::new("device == CONTROLLER")
        .unwrap()
        .with_enums(Arc::clone(&enums));
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(node(condition))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    tree.blackboard_mut()
        .set(&Key::<i64>::new("device"), 1)
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);

    let mut bb = Blackboard::new();
    bb.set(&Key::<i64>::new("device"), 1).unwrap();
    let precondition = PreconditionNode::new("device == BATT")
        .unwrap()
        .with_enums(Arc::clone(&enums));
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(node(precondition).child(node(AlwaysSuccess::new())))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    tree.blackboard_mut()
        .set(&Key::<i64>::new("device"), 2)
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
}

#[test]
fn condition_compiler_with_enums_compiles_guard_and_post_scripts() {
    let enums = Arc::new(
        ScriptEnums::new()
            .with_enum("SAFE", 1)
            .with_enum("DANGER", 2),
    );
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    factory.set_condition_compiler(Arc::new(ScriptConditionCompilerWithEnums::new(Arc::clone(
        &enums,
    ))));
    let def = NodeDef::new("AlwaysSuccess")
        .with_port("_failureIf", "mode == DANGER")
        .with_port("_onFailure", "let result = \"blocked\"");

    let mut bb = Blackboard::new();
    bb.set(&Key::<i64>::new("mode"), 2).unwrap();
    let builder = factory.build_definition(&def).unwrap();
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(builder)
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert_eq!(
        tree.blackboard()
            .get(&Key::<String>::new("result"))
            .unwrap(),
        Some("blocked".into())
    );

    let mut bb = Blackboard::new();
    bb.set(&Key::<i64>::new("mode"), 1).unwrap();
    let builder = factory.build_definition(&def).unwrap();
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(builder)
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert!(!tree.blackboard().contains("result"));
}
