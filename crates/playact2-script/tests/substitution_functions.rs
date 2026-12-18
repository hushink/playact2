use std::sync::Arc;

use playact2::*;
use playact2_script::{ScriptEnums, ScriptError, ScriptFactoryExt, ScriptFunctions, ScriptValue};

#[test]
fn test_node_substitutions_share_configured_functions() {
    let functions = Arc::new(ScriptFunctions::new().with_function("double_it", |args| {
        match args {
            [ScriptValue::Int(value)] => value
                .checked_mul(2)
                .map(ScriptValue::Int)
                .ok_or_else(|| ScriptError::Eval("integer overflow in double_it".into())),
            _ => Err(ScriptError::Eval("double_it expects one integer".into())),
        }
    }));
    let enums = Arc::new(ScriptEnums::new().with_enum("TARGET", 21));
    let json = r#"{
        "TestNodeConfigs": {
            "DoubleIt": {
                "return_status": "SUCCESS",
                "success_script": "let x = double_it(TARGET)"
            }
        },
        "SubstitutionRules": { "Leaf": "DoubleIt" }
    }"#;

    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    factory
        .load_test_node_substitutions_with_functions(
            json,
            Some(Arc::clone(&enums)),
            Some(Arc::clone(&functions)),
        )
        .unwrap();

    let def = TreeDefinition::new(
        "Main",
        NodeDef::new("AlwaysSuccess").with_instance_name("Leaf"),
    );
    let mut tree = factory.instantiate_tree(&def).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard().get(&Key::<i64>::new("x")).unwrap(),
        Some(42)
    );
}
