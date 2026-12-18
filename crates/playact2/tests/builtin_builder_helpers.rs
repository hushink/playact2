use std::time::Duration;

use playact2::*;

#[test]
fn manual_selector_builder_sets_name_and_selection() {
    let mut tree = TreeBuilder::new()
        .build(
            manual_selector(false, "1")
                .child(node(AlwaysFailure::new()))
                .child(node(AlwaysSuccess::new())),
        )
        .unwrap();
    assert!(tree.node_id("ManualSelector").is_some());
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}

#[test]
fn async_builder_helpers_yield_between_children() {
    let mut tree = TreeBuilder::new()
        .build(
            async_sequence()
                .child(node(AlwaysSuccess::new()))
                .child(node(AlwaysSuccess::new())),
        )
        .unwrap();
    assert!(tree.node_id("AsyncSequence").is_some());
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);

    let mut tree = TreeBuilder::new()
        .build(
            async_fallback()
                .child(node(AlwaysFailure::new()))
                .child(node(AlwaysSuccess::new())),
        )
        .unwrap();
    assert!(tree.node_id("AsyncFallback").is_some());
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}

#[test]
fn async_nodes_emit_wake_up_signal_on_yield() {
    let mut tree = TreeBuilder::new()
        .build(
            async_sequence()
                .child(node(AlwaysSuccess::new()))
                .child(node(AlwaysSuccess::new())),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert!(tree.sleep(Duration::ZERO));
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);

    let mut tree = TreeBuilder::new()
        .build(
            async_fallback()
                .child(node(AlwaysFailure::new()))
                .child(node(AlwaysSuccess::new())),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert!(tree.sleep(Duration::ZERO));
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}

#[test]
fn switch_builder_helpers_select_default_child() {
    let mut tree = TreeBuilder::new()
        .build(
            switch2()
                .child(node(AlwaysFailure::new()))
                .child(node(AlwaysFailure::new()))
                .child(node(AlwaysSuccess::new())),
        )
        .unwrap();
    assert!(tree.node_id("Switch2").is_some());
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);

    let mut tree = TreeBuilder::new()
        .build(
            switch3()
                .child(node(AlwaysSuccess::new()))
                .child(node(AlwaysSuccess::new()))
                .child(node(AlwaysSuccess::new()))
                .child(node(AlwaysSuccess::new())),
        )
        .unwrap();
    assert!(tree.node_id("Switch3").is_some());
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}
