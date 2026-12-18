use playact2::{Blackboard, FromPortValues, Key, NodeState, PortValueDef, TreeBuilder, node};
use playact2_script::{PreconditionNode, ScriptNode};

fn port(name: &str, value: &str) -> PortValueDef {
    PortValueDef {
        port: name.into(),
        value: value.into(),
    }
}

#[test]
fn precondition_resets_child_after_completion_like_upstream() {
    let precondition =
        PreconditionNode::from_port_values(&[port("if", "true"), port("else", "FAILURE")]).unwrap();
    let child = ScriptNode::new("let seen = 1").unwrap();
    let mut tree = TreeBuilder::new()
        .build(
            node(precondition)
                .named("pre")
                .child(node(child).named("child")),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    let child_id = tree.node_id("pre/child").unwrap();
    assert_eq!(
        tree.state(child_id),
        NodeState::Idle,
        "completed child must be reset by Precondition"
    );
}

#[test]
fn precondition_supports_blackboard_script_pointer() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<String>::new("cond"), "A == 1".into())
        .unwrap();
    bb.set(&Key::<i64>::new("A"), 1).unwrap();
    let precondition = PreconditionNode::from_port_values(&[port("if", "{cond}")]).unwrap();
    let child = ScriptNode::new("let seen = 1").unwrap();
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(node(precondition).child(node(child)))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);

    // After modifying the script on the blackboard, the next activation evaluates the new script.
    tree.set_blackboard(&Key::<String>::new("cond"), "A == 2".into())
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
}

#[test]
fn precondition_supports_blackboard_else_pointer() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<i64>::new("A"), 0).unwrap();
    bb.set(&Key::<String>::new("fallback"), "SUCCESS".into())
        .unwrap();
    let precondition =
        PreconditionNode::from_port_values(&[port("if", "A == 1"), port("else", "{fallback}")])
            .unwrap();
    let child = ScriptNode::new("let seen = 1").unwrap();
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(node(precondition).child(node(child)))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);

    tree.set_blackboard(&Key::<String>::new("fallback"), "FAILURE".into())
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
}
