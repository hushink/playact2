use playact2::*;

#[test]
fn simple_action_runs_closure_and_registers_action_manifest() {
    let mut factory = Factory::new();
    factory
        .register_simple_action("Increment", |ctx| {
            let next = ctx
                .blackboard()
                .get(&Key::<i64>::new("count"))
                .map_err(|err| NodeError::new(err.to_string()))?
                .unwrap_or(0)
                + 1;
            ctx.blackboard_mut()
                .set(&Key::<i64>::new("count"), next)
                .map_err(|err| NodeError::new(err.to_string()))?;
            Ok(Status::Success)
        })
        .unwrap();
    assert_eq!(
        factory.manifest("Increment").unwrap().kind,
        NodeKind::Action
    );
    assert!(factory.manifest("Increment").unwrap().ports.is_empty());

    let def = TreeDefinition::new("Main", NodeDef::new("Increment"));
    let mut tree = factory.instantiate_tree(&def).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard().get(&Key::<i64>::new("count")).unwrap(),
        Some(1)
    );
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard().get(&Key::<i64>::new("count")).unwrap(),
        Some(2)
    );
}

#[test]
fn simple_condition_reads_blackboard_and_returns_condition_kind() {
    let mut factory = Factory::new();
    factory
        .register_simple_condition("IsReady", |ctx| {
            let ready = ctx
                .blackboard()
                .get(&Key::<bool>::new("ready"))
                .map_err(|err| NodeError::new(err.to_string()))?
                .unwrap_or(false);
            Ok(if ready {
                Status::Success
            } else {
                Status::Failure
            })
        })
        .unwrap();
    assert_eq!(
        factory.manifest("IsReady").unwrap().kind,
        NodeKind::Condition
    );

    let def = TreeDefinition::new("Main", NodeDef::new("IsReady"));
    let mut tree = factory.instantiate_tree(&def).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    tree.set_blackboard(&Key::<bool>::new("ready"), true)
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}

#[test]
fn simple_decorator_receives_child_status_and_can_transform_it() {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    factory
        .register_simple_decorator("InvertViaClosure", |child_status, ctx| {
            if ctx.child_count() != 1 {
                return Err(NodeError::new("expected exactly one child"));
            }
            Ok(match child_status {
                Status::Success => Status::Failure,
                Status::Failure => Status::Success,
                other => other,
            })
        })
        .unwrap();
    assert_eq!(
        factory.manifest("InvertViaClosure").unwrap().kind,
        NodeKind::Decorator
    );

    let def = TreeDefinition::new(
        "Main",
        NodeDef::new("InvertViaClosure").with_child(NodeDef::new("AlwaysFailure")),
    );
    let mut tree = factory.instantiate_tree(&def).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);

    let childless = TreeDefinition::new("Main", NodeDef::new("InvertViaClosure"));
    assert!(factory.instantiate_tree(&childless).is_err());
}

#[test]
fn simple_action_closure_error_propagates_as_node_error() {
    let mut factory = Factory::new();
    factory
        .register_simple_action("Broken", |_ctx| Err(NodeError::new("boom")))
        .unwrap();
    let def = TreeDefinition::new("Main", NodeDef::new("Broken"));
    let mut tree = factory.instantiate_tree(&def).unwrap();
    let err = tree.tick_once().unwrap_err();
    assert!(err.to_string().contains("boom"), "{err}");
}
