use std::sync::Arc;

use playact2::*;
use playact2_script::{
    ScriptConditionCompilerWithEnums, ScriptEnums, ScriptError, ScriptFunctions, ScriptValue,
    TestNode, TestNodeConfig,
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
fn test_node_scripts_use_configured_functions() {
    let functions = double_functions();
    let config = TestNodeConfig::new(Status::Success).with_success_script("let x = double_it(21)");
    let mut tree = TreeBuilder::new()
        .build(
            node(
                TestNode::new(config)
                    .unwrap()
                    .with_functions(Arc::clone(&functions)),
            )
            .named("test"),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard().get(&Key::<i64>::new("x")).unwrap(),
        Some(42)
    );

    let config = TestNodeConfig::new(Status::Failure).with_return_status_script("double_it(1) + 1");
    let mut tree = TreeBuilder::new()
        .build(node(TestNode::new(config).unwrap().with_functions(functions)).named("test"))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
}

#[test]
fn condition_compiler_scripts_use_configured_functions() {
    let functions = double_functions();
    let compiler = ScriptConditionCompilerWithEnums::new(Arc::new(ScriptEnums::new()))
        .with_functions(Arc::clone(&functions));

    let guard = compiler
        .compile_precondition(PreconditionKind::FailureIf, "double_it(1) == 2")
        .unwrap();
    let mut tree = TreeBuilder::new()
        .build(node(AlwaysSuccess::new()).with_guard(guard))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);

    let hook = compiler
        .compile_postcondition(PostconditionKind::OnSuccess, "let x = double_it(21)")
        .unwrap();
    let mut tree = TreeBuilder::new()
        .build(node(AlwaysSuccess::new()).with_hook(hook))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard().get(&Key::<i64>::new("x")).unwrap(),
        Some(42)
    );
}
