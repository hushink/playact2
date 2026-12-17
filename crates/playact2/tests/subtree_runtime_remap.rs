use std::sync::Arc;

use playact2::*;

#[derive(BTNode)]
#[node(name = "CopyNode", kind = "action")]
struct CopyNode {
    #[port(input)]
    src: Input<u32>,
    #[port(output)]
    dst: Output<u32>,
}

impl Node for CopyNode {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let value = self.src.get(ctx)?;
        self.dst.set(ctx, value + 1)?;
        Ok(Status::Success)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

fn base_factory() -> Factory {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    factory.register_ports::<CopyNode>().unwrap();
    factory
}

fn leaf_def() -> TreeDefinition {
    TreeDefinition::new(
        "Sub",
        NodeDef::new("CopyNode")
            .with_port("src", "{in}")
            .with_port("dst", "{out}"),
    )
}

#[test]
fn runtime_subtree_remapping_is_opt_in_and_remaps_literals_and_pointers() {
    let main = TreeDefinition::new(
        "Main",
        NodeDef::new("Sequence").with_child(
            NodeDef::subtree_ref("Sub")
                .with_instance_name("call")
                .with_port("in", "41")
                .with_port("out", "{parent_dst}"),
        ),
    );

    let mut enabled = base_factory();
    enabled.set_runtime_subtree_remapping(true);
    enabled.register_tree_definition(leaf_def()).unwrap();
    let mut tree = enabled.instantiate_tree(&main).unwrap();
    assert_eq!(tree.node_count(), 3);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard()
            .get(&Key::<u32>::new("parent_dst"))
            .unwrap(),
        Some(42)
    );

    let mut disabled = base_factory();
    disabled.register_tree_definition(leaf_def()).unwrap();
    let err = match disabled.instantiate_tree(&main) {
        Ok(_) => panic!("expected port remapping error without opt-in"),
        Err(err) => err,
    };
    assert!(err.to_string().contains("port"), "{err}");
}

#[test]
fn runtime_subtree_remapping_composes_through_nested_subtrees() {
    let mut factory = base_factory();
    factory.set_runtime_subtree_remapping(true);
    factory
        .register_tree_definition(TreeDefinition::new(
            "Leaf",
            NodeDef::new("CopyNode")
                .with_port("src", "{leaf_in}")
                .with_port("dst", "{leaf_out}"),
        ))
        .unwrap();
    factory
        .register_tree_definition(TreeDefinition::new(
            "Mid",
            NodeDef::new("Sequence").with_child(
                NodeDef::subtree_ref("Leaf")
                    .with_instance_name("leaf")
                    .with_port("leaf_in", "{mid_in}")
                    .with_port("leaf_out", "{mid_out}"),
            ),
        ))
        .unwrap();

    let main = TreeDefinition::new(
        "Main",
        NodeDef::subtree_ref("Mid")
            .with_port("mid_in", "9")
            .with_port("mid_out", "{final_out}"),
    );
    let mut tree = factory.instantiate_tree(&main).unwrap();
    assert_eq!(tree.node_count(), 4);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard()
            .get(&Key::<u32>::new("final_out"))
            .unwrap(),
        Some(10)
    );
}

struct FailGuard;

impl Guard for FailGuard {
    fn check(&mut self, _ctx: &mut dyn NodeContext) -> Result<GuardOutcome, NodeError> {
        Ok(GuardOutcome::Failure)
    }
}

struct NoopHook;

impl Hook for NoopHook {}

struct DummyCompiler;

impl ConditionCompiler for DummyCompiler {
    fn compile_precondition(
        &self,
        _kind: PreconditionKind,
        _script: &str,
    ) -> Result<Box<dyn Guard>, Error> {
        Ok(Box::new(FailGuard))
    }

    fn compile_postcondition(
        &self,
        _kind: PostconditionKind,
        _script: &str,
    ) -> Result<Box<dyn Hook>, Error> {
        Ok(Box::new(NoopHook))
    }
}

#[test]
fn runtime_subtree_remapping_keeps_condition_attributes_on_wrapper() {
    let mut factory = base_factory();
    factory.set_runtime_subtree_remapping(true);
    factory.set_condition_compiler(Arc::new(DummyCompiler));
    factory
        .register_tree_definition(TreeDefinition::new("Sub", NodeDef::new("AlwaysSuccess")))
        .unwrap();
    let main = TreeDefinition::new(
        "Main",
        NodeDef::subtree_ref("Sub")
            .with_instance_name("call")
            .with_port("_failureIf", "x"),
    );
    let mut tree = factory.instantiate_tree(&main).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert!(
        tree.node_id("call/AlwaysSuccess").is_some(),
        "wrapper name/path preserved"
    );
}

fn modeled_sub() -> TreeDefinition {
    leaf_def().with_model(
        NodeModel::new(NodeModelKind::SubTree, "Sub")
            .with_port(PortModel::new(PortModelDirection::Input, "in").with_default("5"))
            .with_port(
                PortModel::new(PortModelDirection::Output, "out").with_default("{model_out}"),
            ),
    )
}

#[test]
fn runtime_subtree_model_defaults_apply_and_explicit_remap_wins() {
    let mut factory = base_factory();
    factory.set_runtime_subtree_remapping(true);
    factory.register_tree_definition(modeled_sub()).unwrap();
    let main = TreeDefinition::new(
        "Main",
        NodeDef::new("Sequence")
            .with_child(NodeDef::subtree_ref("Sub").with_instance_name("defaults"))
            .with_child(
                NodeDef::subtree_ref("Sub")
                    .with_instance_name("explicit")
                    .with_port("in", "9")
                    .with_port("out", "{explicit_out}"),
            ),
    );
    let mut tree = factory.instantiate_tree(&main).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard()
            .get(&Key::<u32>::new("model_out"))
            .unwrap(),
        Some(6)
    );
    assert_eq!(
        tree.blackboard()
            .get(&Key::<u32>::new("explicit_out"))
            .unwrap(),
        Some(10)
    );
}

#[test]
fn runtime_strict_model_ports_require_remap_or_default() {
    let mut factory = base_factory();
    factory.set_runtime_subtree_remapping(true);
    let strict_sub = leaf_def().with_model(
        NodeModel::new(NodeModelKind::SubTree, "Sub")
            .with_port(PortModel::new(PortModelDirection::Input, "in"))
            .with_port(PortModel::new(PortModelDirection::Output, "out")),
    );
    factory.register_tree_definition(strict_sub).unwrap();
    let missing = TreeDefinition::new("Main", NodeDef::subtree_ref("Sub"));
    let tree = factory.instantiate_tree(&missing).unwrap();
    assert_eq!(
        tree.node_count(),
        2,
        "lenient mode builds without mandatory ports"
    );

    factory.set_strict_subtree_ports(true);
    let err = match factory.instantiate_tree(&missing) {
        Ok(_) => panic!("expected strict mandatory port error"),
        Err(err) => err.to_string(),
    };
    assert!(err.contains("mandatory"), "{err}");
    assert!(err.contains("in"), "{err}");
    assert!(err.contains("Sub"), "{err}");

    let explicit = TreeDefinition::new(
        "Main",
        NodeDef::subtree_ref("Sub")
            .with_port("in", "4")
            .with_port("out", "{strict_out}"),
    );
    let mut tree = factory.instantiate_tree(&explicit).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard()
            .get(&Key::<u32>::new("strict_out"))
            .unwrap(),
        Some(5)
    );
}
