use playact2::*;

mod common;
use common::ScriptNode;

fn factory() -> Factory {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    factory
}

#[test]
fn manual_selector_is_registered_with_control_manifest_and_ports() {
    let factory = factory();
    assert!(factory.contains("ManualSelector"));
    let manifest = factory.manifest("ManualSelector").unwrap();
    assert_eq!(manifest.kind, NodeKind::Control);
    let repeat = manifest.port("repeat_last_selection").unwrap();
    assert_eq!(repeat.default_value, Some("false"));
    let selection = manifest.port("selection").unwrap();
    assert!(!selection.required);
}

#[test]
fn manual_selector_literal_selection_ticks_selected_child() {
    let (first, first_handle) = ScriptNode::leaf(&[Status::Success]);
    let (second, second_handle) = ScriptNode::leaf(&[Status::Success]);
    let (third, third_handle) = ScriptNode::leaf(&[Status::Failure]);
    let mut tree = TreeBuilder::new()
        .build(
            node(ManualSelector::new(false).with_selection("1"))
                .child(node(first))
                .child(node(second))
                .child(node(third)),
        )
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(first_handle.ticks(), 0);
    assert_eq!(second_handle.ticks(), 1);
    assert_eq!(third_handle.ticks(), 0);
}

#[test]
fn manual_selector_pointer_selection_and_repeat_last() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<i64>::new("choice"), 0).unwrap();
    let def = TreeDefinition::new(
        "Main",
        NodeDef::new("ManualSelector")
            .with_port("selection", "{choice}")
            .with_port("repeat_last_selection", "true")
            .with_child(NodeDef::new("AlwaysFailure"))
            .with_child(NodeDef::new("AlwaysSuccess")),
    );
    let mut tree = factory()
        .instantiate_tree_with(&def, |builder| builder.with_blackboard(bb))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    tree.set_blackboard(&Key::<i64>::new("choice"), 1).unwrap();
    // repeat_last_selection=true reuses the previous selection and still runs child 0.
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);

    let mut bb = Blackboard::new();
    bb.set(&Key::<i64>::new("choice"), 0).unwrap();
    let def = TreeDefinition::new(
        "Main",
        NodeDef::new("ManualSelector")
            .with_port("selection", "{choice}")
            .with_port("repeat_last_selection", "false")
            .with_child(NodeDef::new("AlwaysFailure"))
            .with_child(NodeDef::new("AlwaysSuccess")),
    );
    let mut tree = factory()
        .instantiate_tree_with(&def, |builder| builder.with_blackboard(bb))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    tree.set_blackboard(&Key::<i64>::new("choice"), 1).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}

#[test]
fn manual_selector_status_selection_and_errors() {
    let def = TreeDefinition::new(
        "Main",
        NodeDef::new("ManualSelector").with_port("selection", "SUCCESS"),
    );
    let mut tree = factory().instantiate_tree(&def).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);

    let mut tree = TreeBuilder::new()
        .build(
            node(ManualSelector::new(false))
                .child(node(AlwaysSuccess::new()))
                .named("pick"),
        )
        .unwrap();
    let err = tree.tick_once().unwrap_err();
    assert!(err.to_string().contains("selection"), "{err}");

    let mut tree = TreeBuilder::new()
        .build(
            node(ManualSelector::new(false).with_selection("5"))
                .child(node(AlwaysSuccess::new()))
                .named("pick"),
        )
        .unwrap();
    let err = tree.tick_once().unwrap_err();
    assert!(err.to_string().contains("out of range"), "{err}");
}
