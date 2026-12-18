use std::sync::Arc;

use playact2::{Blackboard, Key, NodeState, TreeBuilder, always_success, node, seq};
use playact2_script::{
    BlackboardEnv, PreconditionNode, Script, ScriptConditionNode, ScriptError, ScriptFunctions,
    ScriptNode, ScriptValue,
};

fn double_functions() -> Arc<ScriptFunctions> {
    Arc::new(ScriptFunctions::new().with_function("double_it", |args| {
        match args {
            [ScriptValue::Int(value)] => value
                .checked_mul(2)
                .map(ScriptValue::Int)
                .ok_or_else(|| ScriptError::Eval("integer overflow in double_it".into())),
            _ => Err(ScriptError::Eval("double_it expects one integer".into())),
        }
    }))
}

#[test]
fn shared_functions_registry_and_blackboard_env() {
    let functions = double_functions();
    assert_eq!(functions.len(), 1);
    assert!(functions.contains("double_it"));

    let mut bb = Blackboard::new();
    let mut env = BlackboardEnv::new(&mut bb).with_functions(Arc::clone(&functions));
    let value = Script::parse("double_it(21)")
        .unwrap()
        .eval(&mut env)
        .unwrap();
    assert_eq!(value, ScriptValue::Int(42));
    assert_eq!(
        Script::parse("abs(-2)").unwrap().eval(&mut env).unwrap(),
        ScriptValue::Int(2)
    );
    assert!(functions.call("missing", &[]).is_none());
}

#[test]
fn script_nodes_use_configured_functions() {
    let functions = double_functions();
    let root = seq()
        .named("root")
        .child(
            node(
                ScriptNode::new("let x = double_it(21)")
                    .unwrap()
                    .with_functions(Arc::clone(&functions)),
            )
            .named("script"),
        )
        .child(node(ScriptConditionNode::new("x == 42").unwrap()).named("condition"))
        .child(
            node(
                PreconditionNode::new("double_it(2) == 4")
                    .unwrap()
                    .with_functions(Arc::clone(&functions)),
            )
            .named("precondition")
            .child(always_success().named("then")),
        );
    let mut tree = TreeBuilder::new().build(root).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard().get(&Key::<i64>::new("x")).unwrap(),
        Some(42)
    );

    let mut cond_tree = TreeBuilder::new()
        .build(
            node(
                ScriptConditionNode::new("double_it(2) == 4")
                    .unwrap()
                    .with_functions(Arc::clone(&functions)),
            )
            .named("cond"),
        )
        .unwrap();
    assert_eq!(cond_tree.tick_once().unwrap(), NodeState::Success);

    let mut failing = TreeBuilder::new()
        .build(
            node(
                PreconditionNode::new("double_it(2) == 5")
                    .unwrap()
                    .with_functions(functions),
            )
            .named("pre")
            .child(always_success().named("then")),
        )
        .unwrap();
    assert_eq!(failing.tick_once().unwrap(), NodeState::Failure);
}
