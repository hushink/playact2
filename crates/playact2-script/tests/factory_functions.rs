use std::sync::Arc;

use playact2::*;
use playact2_script::{ScriptError, ScriptFactoryExt, ScriptFunctions, ScriptValue};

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
fn factory_registers_script_nodes_with_shared_functions() {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    factory
        .register_script_nodes_with_functions(None, Some(double_functions()))
        .unwrap();
    let def = TreeDefinition::new(
        "Main",
        NodeDef::new("Script").with_port("code", "let x = double_it(21)"),
    );
    let mut tree = factory.instantiate_tree(&def).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard().get(&Key::<i64>::new("x")).unwrap(),
        Some(42)
    );
}

#[test]
fn factory_condition_compiler_with_functions_evaluates_functions() {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    factory.set_script_condition_compiler_with_functions(None, Some(double_functions()));
    let def = TreeDefinition::new(
        "Main",
        NodeDef::new("AlwaysSuccess").with_port("_failureIf", "double_it(1) == 2"),
    );
    let mut tree = factory.instantiate_tree(&def).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
}
