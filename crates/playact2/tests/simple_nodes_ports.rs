use playact2::*;

const ACTION_PORTS: &[PortManifest] = &[
    PortManifest::convertible::<i32>("delta", PortDirection::Input),
    PortManifest::convertible::<i32>("out", PortDirection::Output),
];
const CONDITION_PORTS: &[PortManifest] = &[PortManifest::convertible::<i32>(
    "min",
    PortDirection::Input,
)];
const DECORATOR_PORTS: &[PortManifest] = &[PortManifest::convertible::<bool>(
    "invert",
    PortDirection::Input,
)];

#[test]
fn simple_action_with_ports_reads_inputs_and_writes_outputs() {
    let mut factory = Factory::new();
    factory
        .register_simple_action_with_ports(
            NodeManifestInfo::new("Adder", NodeKind::Action, ACTION_PORTS),
            |ctx, ports| {
                let delta: i32 = ports.get(ctx, "delta")?;
                let current = ctx
                    .blackboard()
                    .get(&Key::<i32>::new("result"))
                    .map_err(NodeError::from)?
                    .unwrap_or(0);
                ports.set(ctx, "out", current + delta)?;
                Ok(Status::Success)
            },
        )
        .unwrap();

    let def = TreeDefinition::new(
        "Main",
        NodeDef::new("Adder")
            .with_port("delta", "5")
            .with_port("out", "{result}"),
    );
    let mut tree = factory.instantiate_tree(&def).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard().get(&Key::<i32>::new("result")).unwrap(),
        Some(5)
    );

    let mut bb = Blackboard::new();
    bb.set(&Key::<i32>::new("step"), 7).unwrap();
    let def = TreeDefinition::new(
        "Main",
        NodeDef::new("Adder")
            .with_port("delta", "{step}")
            .with_port("out", "{result}"),
    );
    let mut tree = factory
        .instantiate_tree_with(&def, |builder| builder.with_blackboard(bb))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard().get(&Key::<i32>::new("result")).unwrap(),
        Some(7)
    );
}

#[test]
fn simple_condition_with_ports_reads_pointer_input() {
    let mut factory = Factory::new();
    factory
        .register_simple_condition_with_ports(
            NodeManifestInfo::new("AtLeast", NodeKind::Condition, CONDITION_PORTS),
            |ctx, ports| {
                let min: i32 = ports.get(ctx, "min")?;
                let value = ctx
                    .blackboard()
                    .get(&Key::<i32>::new("value"))
                    .map_err(NodeError::from)?
                    .unwrap_or(0);
                Ok(if value >= min {
                    Status::Success
                } else {
                    Status::Failure
                })
            },
        )
        .unwrap();
    let mut bb = Blackboard::new();
    bb.set(&Key::<i32>::new("threshold"), 10).unwrap();
    bb.set(&Key::<i32>::new("value"), 12).unwrap();
    let def = TreeDefinition::new(
        "Main",
        NodeDef::new("AtLeast").with_port("min", "{threshold}"),
    );
    let mut tree = factory
        .instantiate_tree_with(&def, |builder| builder.with_blackboard(bb))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    tree.set_blackboard(&Key::<i32>::new("value"), 3).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
}

#[test]
fn simple_decorator_with_ports_receives_child_status_and_ports() {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    factory
        .register_simple_decorator_with_ports(
            NodeManifestInfo::new("MaybeInvert", NodeKind::Decorator, DECORATOR_PORTS),
            |child_status, ctx, ports| {
                if ports.get::<bool>(ctx, "invert")? {
                    Ok(match child_status {
                        Status::Success => Status::Failure,
                        Status::Failure => Status::Success,
                        other => other,
                    })
                } else {
                    Ok(child_status)
                }
            },
        )
        .unwrap();
    let def = TreeDefinition::new(
        "Main",
        NodeDef::new("MaybeInvert")
            .with_port("invert", "true")
            .with_child(NodeDef::new("AlwaysFailure")),
    );
    let mut tree = factory.instantiate_tree(&def).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}

#[test]
fn simple_node_with_ports_validates_required_and_output_pointers() {
    let mut factory = Factory::new();
    factory
        .register_simple_action_with_ports(
            NodeManifestInfo::new("Adder", NodeKind::Action, ACTION_PORTS),
            |ctx, ports| {
                let delta: i32 = ports.get(ctx, "delta")?;
                ports.set(ctx, "out", delta)?;
                Ok(Status::Success)
            },
        )
        .unwrap();
    assert!(
        factory
            .build_definition(&NodeDef::new("Adder").with_port("out", "{result}"))
            .is_err()
    );
    let def = TreeDefinition::new(
        "Main",
        NodeDef::new("Adder")
            .with_port("delta", "1")
            .with_port("out", "literal"),
    );
    let mut tree = factory.instantiate_tree(&def).unwrap();
    let err = tree.tick_once().unwrap_err();
    assert!(err.to_string().contains("literal"), "{err}");
}
