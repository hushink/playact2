use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use playact2::{
    Blackboard, Factory, FromPortValues, Key, Node, NodeContext, NodeError, NodeKind, NodeManifest,
    NodeState, PortValueDef, Status, TreeBuilder, node,
};
use playact2_script::PreconditionNode;

fn port(name: &str, value: &str) -> PortValueDef {
    PortValueDef {
        port: name.into(),
        value: value.into(),
    }
}

fn ports(pairs: &[(&str, &str)]) -> Vec<PortValueDef> {
    pairs
        .iter()
        .map(|(name, value)| port(name, value))
        .collect()
}

struct ScriptedNode {
    states: VecDeque<Status>,
    last: Status,
    ticks: Arc<AtomicUsize>,
    halts: Arc<AtomicUsize>,
}

fn scripted(states: &[Status]) -> (ScriptedNode, Arc<AtomicUsize>, Arc<AtomicUsize>) {
    let ticks = Arc::new(AtomicUsize::new(0));
    let halts = Arc::new(AtomicUsize::new(0));
    (
        ScriptedNode {
            states: states.iter().copied().collect(),
            last: *states.last().unwrap_or(&Status::Success),
            ticks: Arc::clone(&ticks),
            halts: Arc::clone(&halts),
        },
        ticks,
        halts,
    )
}

impl Node for ScriptedNode {
    fn tick(&mut self, _ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        self.ticks.fetch_add(1, Ordering::SeqCst);
        Ok(self.states.pop_front().unwrap_or(self.last))
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.halts.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

#[test]
fn precondition_manifest_registration_and_ports() {
    assert_eq!(PreconditionNode::MANIFEST.name, "Precondition");
    assert_eq!(PreconditionNode::MANIFEST.kind, NodeKind::Decorator);
    let if_port = PreconditionNode::MANIFEST.port("if").expect("if port");
    assert!(if_port.required);
    let else_port = PreconditionNode::MANIFEST.port("else").expect("else port");
    assert_eq!(else_port.default_value, Some("FAILURE"));
    assert!(else_port.parse.is_some());

    let mut factory = Factory::new();
    factory.register_ports::<PreconditionNode>().unwrap();
    assert!(factory.contains("Precondition"));

    assert!(
        factory
            .build_with_ports("Precondition", &[port("if", "true")])
            .is_ok()
    );
    assert!(
        factory
            .build_with_ports(
                "Precondition",
                &[port("if", "true"), port("else", "SUCCESS")],
            )
            .is_ok()
    );
    for else_value in ["FAILURE", "SUCCESS", "RUNNING", "SKIPPED"] {
        assert!(
            factory
                .build_with_ports(
                    "Precondition",
                    &[port("if", "true"), port("else", else_value)],
                )
                .is_ok(),
            "else={else_value}"
        );
    }
    assert!(factory.build_with_ports("Precondition", &[]).is_err());
    assert!(
        factory
            .build_with_ports("Precondition", &[port("if", "let x =")])
            .is_err()
    );
    assert!(
        factory
            .build_with_ports("Precondition", &[port("if", "true"), port("else", "IDLE")])
            .is_err()
    );
    assert!(
        factory
            .build_with_ports("Precondition", &[port("if", "true"), port("else", "nope")])
            .is_err()
    );

    let precondition = PreconditionNode::new("true").unwrap();
    let err = TreeBuilder::new().build(node(precondition)).unwrap_err();
    assert!(err.to_string().contains("decorator"), "{err}");
}

#[test]
fn precondition_true_ticks_child_and_false_returns_else() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<i32>::new("A"), 1).unwrap();
    bb.set(&Key::<i32>::new("B"), 1).unwrap();
    let precondition =
        PreconditionNode::from_port_values(&ports(&[("if", "A == B"), ("else", "FAILURE")]))
            .unwrap();
    let (child, child_ticks, _) = scripted(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(node(precondition).child(node(child)))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(child_ticks.load(Ordering::SeqCst), 1);

    let mut bb = Blackboard::new();
    bb.set(&Key::<i32>::new("A"), 2).unwrap();
    bb.set(&Key::<i32>::new("B"), 1).unwrap();
    let precondition =
        PreconditionNode::from_port_values(&ports(&[("if", "A == B"), ("else", "FAILURE")]))
            .unwrap();
    let (child, child_ticks, _) = scripted(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(node(precondition).child(node(child)))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert_eq!(child_ticks.load(Ordering::SeqCst), 0);
}

#[test]
fn precondition_else_status_supports_standard_values() {
    for (else_value, expected) in [
        ("SUCCESS", NodeState::Success),
        ("FAILURE", NodeState::Failure),
        ("SKIPPED", NodeState::Skipped),
        ("RUNNING", NodeState::Running),
    ] {
        let mut bb = Blackboard::new();
        bb.set(&Key::<i32>::new("A"), 0).unwrap();
        let precondition =
            PreconditionNode::from_port_values(&ports(&[("if", "A > 0"), ("else", else_value)]))
                .unwrap();
        let (child, child_ticks, _) = scripted(&[Status::Success]);
        let mut tree = TreeBuilder::new()
            .with_blackboard(bb)
            .build(node(precondition).child(node(child)))
            .unwrap();
        assert_eq!(tree.tick_once().unwrap(), expected, "else={else_value}");
        assert_eq!(child_ticks.load(Ordering::SeqCst), 0, "else={else_value}");
    }
}

#[test]
fn precondition_rechecks_condition_only_after_child_completes() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<i32>::new("A"), 0).unwrap();
    let precondition =
        PreconditionNode::from_port_values(&ports(&[("if", "A == 0"), ("else", "FAILURE")]))
            .unwrap();
    let (child, child_ticks, _) = scripted(&[Status::Running, Status::Success, Status::Success]);
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(node(precondition).child(node(child)))
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(child_ticks.load(Ordering::SeqCst), 1);

    tree.blackboard_mut().set(&Key::<i32>::new("A"), 1).unwrap();
    // The condition is not re-evaluated while the child is running; ticking continues on the child.
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(child_ticks.load(Ordering::SeqCst), 2);

    // After the child completes, the next tick re-evaluates the condition (now false).
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert_eq!(child_ticks.load(Ordering::SeqCst), 2);
}

#[test]
fn precondition_halt_clears_running_continuation() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<i32>::new("A"), 0).unwrap();
    let precondition =
        PreconditionNode::from_port_values(&ports(&[("if", "A == 0"), ("else", "FAILURE")]))
            .unwrap();
    let (child, child_ticks, _) = scripted(&[Status::Running, Status::Success, Status::Success]);
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(node(precondition).child(node(child)))
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    tree.halt().unwrap();
    tree.blackboard_mut().set(&Key::<i32>::new("A"), 1).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert_eq!(child_ticks.load(Ordering::SeqCst), 1);
}

#[test]
fn precondition_evaluates_script_with_blackboard_side_effects() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<i32>::new("counter"), 0).unwrap();
    let precondition = PreconditionNode::from_port_values(&ports(&[
        ("if", "counter += 1; counter > 1"),
        ("else", "FAILURE"),
    ]))
    .unwrap();
    let (child, child_ticks, _) = scripted(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(node(precondition).child(node(child)))
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert_eq!(child_ticks.load(Ordering::SeqCst), 0);
    assert_eq!(
        tree.blackboard().get(&Key::<i32>::new("counter")).unwrap(),
        Some(1)
    );

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(child_ticks.load(Ordering::SeqCst), 1);
    assert_eq!(
        tree.blackboard().get(&Key::<i32>::new("counter")).unwrap(),
        Some(2)
    );
}

#[test]
fn precondition_reports_script_eval_errors() {
    let precondition =
        PreconditionNode::from_port_values(&ports(&[("if", "missing == 0")])).unwrap();
    let (child, child_ticks, _) = scripted(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(node(precondition).child(node(child)))
        .unwrap();

    let err = tree.tick_once().unwrap_err();
    assert!(err.to_string().contains("script error"), "{err}");
    assert_eq!(child_ticks.load(Ordering::SeqCst), 0);
}
