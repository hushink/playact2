use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use playact2::*;

#[test]
fn action_and_condition_closures_run_with_mutable_state_in_tree_builder() {
    let mut tree = TreeBuilder::new()
        .build(
            seq()
                .named("root")
                .child(action_fn("inc", |ctx| {
                    let count = ctx
                        .blackboard()
                        .get(&Key::<u64>::new("count"))
                        .map_err(|err| NodeError::new(err.to_string()))?
                        .unwrap_or(0)
                        + 1;
                    ctx.blackboard_mut()
                        .set(&Key::<u64>::new("count"), count)
                        .map_err(|err| NodeError::new(err.to_string()))?;
                    Ok(Status::Success)
                }))
                .child(condition_fn("at_least_two", |ctx| {
                    let count = ctx
                        .blackboard()
                        .get(&Key::<u64>::new("count"))
                        .map_err(|err| NodeError::new(err.to_string()))?
                        .unwrap_or(0);
                    Ok(if count >= 2 {
                        Status::Success
                    } else {
                        Status::Failure
                    })
                })),
        )
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard().get(&Key::<u64>::new("count")).unwrap(),
        Some(2)
    );
    assert!(tree.node_id("root/inc").is_some());
    assert!(tree.node_id("root/at_least_two").is_some());

    let snapshot = tree.tree_snapshot();
    let inc = snapshot
        .nodes
        .iter()
        .find(|node| node.name == "inc")
        .unwrap();
    assert_eq!(inc.kind, NodeKind::Action);
    let condition = snapshot
        .nodes
        .iter()
        .find(|node| node.name == "at_least_two")
        .unwrap();
    assert_eq!(condition.kind, NodeKind::Condition);
}

#[test]
fn fn_node_custom_halt_runs_and_decorator_fn_halts_children() {
    let halted = Arc::new(AtomicBool::new(false));
    let halted_cb = Arc::clone(&halted);
    let fn_node = FnNode::action(|_ctx| Ok(Status::Running)).with_halt(move |_ctx| {
        halted_cb.store(true, Ordering::SeqCst);
        Ok(())
    });
    let mut tree = TreeBuilder::new()
        .build(node(fn_node).named("running"))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    tree.halt().unwrap();
    assert!(halted.load(Ordering::SeqCst));

    let child_halted = Arc::new(AtomicBool::new(false));
    let child_halted_cb = Arc::clone(&child_halted);
    let child = node(
        FnNode::action(|_ctx| Ok(Status::Running)).with_halt(move |_ctx| {
            child_halted_cb.store(true, Ordering::SeqCst);
            Ok(())
        }),
    )
    .named("child");
    let mut tree = TreeBuilder::new()
        .build(decorator_fn("forward", |status, _ctx| Ok(status)).child(child))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    tree.halt().unwrap();
    assert!(child_halted.load(Ordering::SeqCst));
}

#[test]
fn decorator_fn_transforms_child_status_and_validates_children() {
    let mut tree = TreeBuilder::new()
        .build(
            decorator_fn("invert", |status, _ctx| {
                Ok(match status {
                    Status::Success => Status::Failure,
                    Status::Failure => Status::Success,
                    other => other,
                })
            })
            .child(always_success().named("ok")),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert!(tree.node_id("invert/ok").is_some());

    assert!(
        TreeBuilder::new()
            .build(decorator_fn("missing_child", |status, _ctx| Ok(status)))
            .is_err()
    );
    assert!(
        TreeBuilder::new()
            .build(condition_fn("leaf", |_ctx| Ok(Status::Success)).child(always_success()))
            .is_err()
    );
}

#[test]
fn factory_builder_closure_gives_each_instance_its_own_fn_node_state() {
    let mut factory = Factory::new();
    factory
        .register_builder(
            NodeManifestInfo::new("Counter", NodeKind::Action, &[]),
            || {
                let mut count = 0u64;
                Ok(Box::new(FnNode::action(move |ctx| {
                    count += 1;
                    ctx.blackboard_mut()
                        .set(&Key::<u64>::new("count"), count)
                        .map_err(|err| NodeError::new(err.to_string()))?;
                    Ok(Status::Success)
                })) as Box<dyn Node>)
            },
        )
        .unwrap();
    let def = TreeDefinition::new("Main", NodeDef::new("Counter"));
    let mut tree_a = factory.instantiate_tree(&def).unwrap();
    let mut tree_b = factory.instantiate_tree(&def).unwrap();

    assert_eq!(tree_a.tick_once().unwrap(), NodeState::Success);
    assert_eq!(tree_a.tick_once().unwrap(), NodeState::Success);
    assert_eq!(tree_b.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree_a.blackboard().get(&Key::<u64>::new("count")).unwrap(),
        Some(2)
    );
    assert_eq!(
        tree_b.blackboard().get(&Key::<u64>::new("count")).unwrap(),
        Some(1)
    );
}
