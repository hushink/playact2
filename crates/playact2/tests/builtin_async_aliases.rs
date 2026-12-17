use playact2::*;

mod common;
use common::ScriptNode;

#[test]
fn async_sequence_and_fallback_are_registered_with_control_manifests() {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    for name in ["AsyncSequence", "AsyncFallback"] {
        assert!(factory.contains(name), "missing {name}");
        assert_eq!(factory.manifest(name).unwrap().kind, NodeKind::Control);
    }

    let sequence_def = TreeDefinition::new(
        "Main",
        NodeDef::new("AsyncSequence").with_child(NodeDef::new("AlwaysSuccess")),
    );
    let mut tree = factory.instantiate_tree(&sequence_def).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);

    let fallback_def = TreeDefinition::new(
        "Main",
        NodeDef::new("AsyncFallback")
            .with_child(NodeDef::new("AlwaysFailure"))
            .with_child(NodeDef::new("AlwaysSuccess")),
    );
    let mut tree = factory.instantiate_tree(&fallback_def).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}

#[test]
fn async_sequence_yields_after_each_synchronously_started_child() {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    let def = TreeDefinition::new(
        "Main",
        NodeDef::new("AsyncSequence")
            .with_child(NodeDef::new("AlwaysSuccess"))
            .with_child(NodeDef::new("AlwaysSuccess"))
            .with_child(NodeDef::new("AlwaysSuccess")),
    );
    let mut tree = factory.instantiate_tree(&def).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}

#[test]
fn async_nodes_do_not_yield_for_child_that_was_already_running() {
    let (first, first_handle) = ScriptNode::leaf(&[Status::Running, Status::Success]);
    let (second, second_handle) = ScriptNode::leaf(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(
            node(Sequence::new().with_async(true))
                .child(node(first))
                .child(node(second)),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(first_handle.ticks(), 1);
    assert_eq!(second_handle.ticks(), 0);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(first_handle.ticks(), 2);
    assert_eq!(second_handle.ticks(), 1);

    let (first, first_handle) = ScriptNode::leaf(&[Status::Running, Status::Failure]);
    let (second, second_handle) = ScriptNode::leaf(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(
            node(Fallback::new().with_async(true))
                .child(node(first))
                .child(node(second)),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(first_handle.ticks(), 1);
    assert_eq!(second_handle.ticks(), 0);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(first_handle.ticks(), 2);
    assert_eq!(second_handle.ticks(), 1);
}
