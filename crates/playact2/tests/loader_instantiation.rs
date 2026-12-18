use playact2::*;

fn expect_err<T>(result: Result<T, Error>) -> Error {
    match result {
        Ok(_) => panic!("expected error"),
        Err(err) => err,
    }
}

#[derive(BTNode)]
#[node(name = "Echo", kind = "action")]
struct Echo {
    #[port(input)]
    src: Input<u32>,
    #[port(input, default = "3")]
    offset: Input<u32>,
    #[port(output)]
    dst: Output<u32>,
}

impl Node for Echo {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let value = self.src.get(ctx)? + self.offset.get(ctx)?;
        self.dst.set(ctx, value)?;
        Ok(Status::Success)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Pose {
    x: f64,
}

#[derive(BTNode)]
#[node(name = "PoseUser", kind = "action")]
struct PoseUser {
    #[port(input, required = false)]
    pose: Input<Pose>,
}

impl Node for PoseUser {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let _ = self.pose.get_optional(ctx)?;
        Ok(Status::Success)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

#[test]
fn macro_node_instantiates_from_definition_with_literal_and_pointer_ports() {
    let mut factory = Factory::new();
    factory.register_ports::<Echo>().unwrap();

    let def = NodeDef::new("Echo")
        .with_instance_name("echo")
        .with_port("src", "5")
        .with_port("dst", "{out}");
    let tree_def = TreeDefinition::new("Main", def);
    let mut tree = factory.instantiate_tree(&tree_def).unwrap();

    assert!(tree.node_id("echo").is_some());
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    // src=5 + default offset 3 -> out=8 (dst is remapped to blackboard key "out" via {out})
    assert_eq!(
        tree.blackboard().get(&Key::<u32>::new("out")).unwrap(),
        Some(8)
    );
}

#[test]
fn definition_port_pointer_for_input_and_explicit_literal_overrides_default() {
    let mut factory = Factory::new();
    factory.register_ports::<Echo>().unwrap();

    let def = NodeDef::new("Echo")
        .with_instance_name("echo")
        .with_port("src", "{input_val}")
        .with_port("offset", "10")
        .with_port("dst", "{out}");
    let mut tree = factory
        .instantiate_tree(&TreeDefinition::new("Main", def))
        .unwrap();
    tree.blackboard_mut()
        .set(&Key::<u32>::new("input_val"), 9)
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard().get(&Key::<u32>::new("out")).unwrap(),
        Some(19)
    );
}

#[test]
fn custom_type_without_converter_requires_pointer_not_literal() {
    let mut factory = Factory::new();
    factory.register_ports::<PoseUser>().unwrap();

    let literal = NodeDef::new("PoseUser").with_port("pose", "1.0");
    let err = expect_err(factory.build_definition(&literal));
    match err {
        Error::Port(PortError::NoTextConverter { port, type_name }) => {
            assert_eq!(port, "pose");
            assert!(type_name.contains("Pose"));
        }
        other => panic!("unexpected error: {other:?}"),
    }

    let pointer = NodeDef::new("PoseUser").with_port("pose", "{goal_pose}");
    let builder = factory.build_definition(&pointer).unwrap();
    let mut tree = TreeBuilder::new().build(builder).unwrap();
    tree.blackboard_mut()
        .set(&Key::<Pose>::new("goal_pose"), Pose { x: 2.5 })
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}

#[test]
fn register_builtins_registers_all_v1_nodes_with_manifests() {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();

    let expected = [
        "Sequence",
        "Fallback",
        "ReactiveSequence",
        "ReactiveFallback",
        "Parallel",
        "IfThenElse",
        "WhileDoElse",
        "Inverter",
        "ForceSuccess",
        "ForceFailure",
        "RetryUntilSuccessful",
        "Repeat",
        "SubTree",
        "AlwaysSuccess",
        "AlwaysFailure",
        "Sleep",
    ];
    for name in expected {
        assert!(factory.contains(name), "missing builtin {name}");
        assert!(factory.manifest(name).is_some(), "missing manifest {name}");
    }

    let parallel = factory.manifest("Parallel").unwrap();
    assert_eq!(parallel.kind, NodeKind::Control);
    let success = parallel.port("success_count").unwrap();
    assert_eq!(success.direction, PortDirection::Input);
    assert_eq!(success.default_value, Some("-1"));
    assert!(success.parse.is_some());
    let failure = parallel.port("failure_count").unwrap();
    assert_eq!(failure.default_value, Some("1"));

    let repeat = factory.manifest("Repeat").unwrap();
    assert_eq!(repeat.kind, NodeKind::Decorator);
    let num_cycles = repeat.port("num_cycles").unwrap();
    assert!(num_cycles.required);
    assert_eq!(num_cycles.default_value, None);
    assert!(num_cycles.parse.is_some());

    let sleep = factory.manifest("Sleep").unwrap();
    assert_eq!(sleep.kind, NodeKind::Action);
    assert!(sleep.port("msec").is_some());

    let err = match factory.register_builtins() {
        Ok(()) => panic!("expected duplicate registration error"),
        Err(err) => err,
    };
    assert!(matches!(err, RegistryError::DuplicateName { .. }));
}

#[test]
fn build_definition_instantiates_builtin_ports_and_children() {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();

    let repeat = NodeDef::new("Repeat")
        .with_instance_name("loop")
        .with_port("num_cycles", "0")
        .with_child(NodeDef::new("AlwaysFailure").with_instance_name("never"));
    let parallel = NodeDef::new("Parallel")
        .with_instance_name("par")
        .with_port("success_count", "1")
        .with_port("failure_count", "1")
        .with_child(NodeDef::new("AlwaysSuccess").with_instance_name("p1"));
    let def = NodeDef::new("Sequence")
        .with_instance_name("root")
        .with_child(repeat)
        .with_child(parallel);

    let mut tree = factory
        .instantiate_tree(&TreeDefinition::new("Main", def))
        .unwrap();
    assert!(tree.node_id("root/loop/never").is_some());
    assert!(tree.node_id("root/par/p1").is_some());
    assert_eq!(tree.node_count(), 5);
    // Repeat(0) does not execute AlwaysFailure, so the whole Sequence succeeds
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}

#[test]
fn build_definition_reports_port_errors() {
    let mut factory = Factory::new();
    factory.register_ports::<Echo>().unwrap();
    factory.register_builtins().unwrap();

    let err = expect_err(factory.build_definition(&NodeDef::new("Echo").with_port("nope", "1")));
    assert!(matches!(err, Error::Port(PortError::UnknownPort { port }) if port == "nope"));

    let err = expect_err(factory.build_definition(&NodeDef::new("Echo")));
    assert!(matches!(
        err,
        Error::Port(PortError::MissingRequired { .. })
    ));

    let err = expect_err(
        factory.build_definition(
            &NodeDef::new("Echo")
                .with_port("src", "abc")
                .with_port("dst", "{o}"),
        ),
    );
    assert!(matches!(err, Error::Port(PortError::ParseFailed { port, .. }) if port == "src"));

    let err = expect_err(
        factory.build_definition(
            &NodeDef::new("Echo")
                .with_port("src", "1")
                .with_port("dst", "literal"),
        ),
    );
    assert!(matches!(err, Error::Port(PortError::LiteralNotAllowed { port }) if port == "dst"));

    let err = expect_err(factory.build_definition(&NodeDef::new("Repeat")));
    assert!(
        matches!(err, Error::Port(PortError::MissingRequired { port }) if port == "num_cycles")
    );

    let err = expect_err(
        factory.build_definition(&NodeDef::new("Repeat").with_port("num_cycles", "abc")),
    );
    assert!(
        matches!(err, Error::Port(PortError::ParseFailed { port, .. }) if port == "num_cycles")
    );

    assert!(
        factory
            .build_definition(&NodeDef::new("Repeat").with_port("num_cycles", "{n}"))
            .is_ok()
    );

    let err =
        expect_err(factory.build_definition(&NodeDef::new("Sequence").with_port("bogus", "1")));
    assert!(matches!(err, Error::Port(PortError::UnknownPort { port }) if port == "bogus"));
}

#[test]
fn build_definition_with_allow_empty_ports_uses_manifest_defaults() {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();

    // Parallel has defaults for both success_count/failure_count
    let def = NodeDef::new("Parallel")
        .with_instance_name("par")
        .with_child(NodeDef::new("AlwaysSuccess").with_instance_name("p1"))
        .with_child(NodeDef::new("AlwaysSuccess").with_instance_name("p2"));
    let mut tree = factory
        .instantiate_tree(&TreeDefinition::new("Main", def))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}

#[test]
fn subtree_reference_in_definition_is_reported_as_unsupported() {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    let def = NodeDef::subtree_ref("Sub");
    let err = expect_err(factory.instantiate_tree(&TreeDefinition::new("Main", def)));
    assert!(matches!(err, Error::Loader(_)));
    assert!(err.to_string().contains("Sub"));
}
