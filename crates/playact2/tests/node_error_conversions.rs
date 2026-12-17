use std::error::Error as _;

use playact2::*;

#[test]
fn blackboard_error_converts_to_node_error_with_source() {
    let source = BlackboardError::TypeMismatch {
        key: "count".to_string(),
        expected: "i64",
        actual: "alloc::string::String",
    };
    let err: NodeError = source.clone().into();
    assert!(err.to_string().contains("count"), "{err}");
    assert!(err.source().is_some());
    assert!(
        err.source()
            .unwrap()
            .downcast_ref::<BlackboardError>()
            .is_some()
    );
}

#[test]
fn port_error_converts_to_node_error() {
    let err: NodeError = PortError::MissingValue {
        port: "target".to_string(),
    }
    .into();
    assert!(err.to_string().contains("target"), "{err}");
}

#[test]
fn simple_action_can_use_question_mark_for_blackboard_errors() {
    let mut factory = Factory::new();
    factory
        .register_simple_action("ReadCount", |ctx| {
            let _ = ctx.blackboard().get(&Key::<bool>::new("count"))?;
            Ok(Status::Success)
        })
        .unwrap();
    let mut tree = factory
        .instantiate_tree(&TreeDefinition::new("Main", NodeDef::new("ReadCount")))
        .unwrap();
    tree.set_blackboard(&Key::<i64>::new("count"), 3).unwrap();
    let err = tree.tick_once().unwrap_err();
    assert!(err.to_string().contains("count"), "{err}");
}
