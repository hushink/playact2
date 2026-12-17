mod common;

use common::{ScriptHandle, ScriptNode};
use playact2::*;

fn script_leaf(states: &[Status]) -> (ScriptNode, ScriptHandle) {
    ScriptNode::leaf(states)
}

fn single_child_tree(builder: NodeBuilder, states: &[Status]) -> (Tree, ScriptHandle) {
    let (child, handle) = script_leaf(states);
    let tree = TreeBuilder::new()
        .build(builder.named("dec").child(node(child).named("child")))
        .unwrap();
    (tree, handle)
}

// ---------------------------------------------------------------------------
// Inverter
// ---------------------------------------------------------------------------

#[test]
fn inverter_inverts_success_and_failure() {
    let (mut tree, child) = single_child_tree(inverter(), &[Status::Success]);
    let child_id = tree.node_id("dec/child").unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert_eq!(child.ticks(), 1);
    assert_eq!(tree.state(child_id), NodeState::Idle);

    let (mut tree, child) = single_child_tree(inverter(), &[Status::Failure]);
    let child_id = tree.node_id("dec/child").unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(child.ticks(), 1);
    assert_eq!(tree.state(child_id), NodeState::Idle);
}

#[test]
fn inverter_passes_through_running_and_skipped() {
    let (mut tree, child) = single_child_tree(inverter(), &[Status::Running, Status::Success]);
    let child_id = tree.node_id("dec/child").unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(tree.state(child_id), NodeState::Running);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert_eq!(child.ticks(), 2);

    let (mut tree, child) = single_child_tree(inverter(), &[Status::Skipped]);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Skipped);
    assert_eq!(child.ticks(), 1);
}

#[test]
fn inverter_halt_resets_child() {
    let (mut tree, child) = single_child_tree(inverter(), &[Status::Running, Status::Success]);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    tree.halt().unwrap();
    assert_eq!(child.halts(), 1);
    let child_id = tree.node_id("dec/child").unwrap();
    assert_eq!(tree.state(child_id), NodeState::Idle);
}

// ---------------------------------------------------------------------------
// ForceSuccess / ForceFailure
// ---------------------------------------------------------------------------

#[test]
fn force_success_always_succeeds_on_completion() {
    for state in [Status::Success, Status::Failure] {
        let (mut tree, child) = single_child_tree(force_success(), &[state]);
        let child_id = tree.node_id("dec/child").unwrap();
        assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
        assert_eq!(child.ticks(), 1);
        assert_eq!(tree.state(child_id), NodeState::Idle);
    }

    let (mut tree, _) = single_child_tree(force_success(), &[Status::Running, Status::Failure]);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);

    let (mut tree, _) = single_child_tree(force_success(), &[Status::Skipped]);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Skipped);
}

#[test]
fn force_failure_always_fails_on_completion() {
    for state in [Status::Success, Status::Failure] {
        let (mut tree, child) = single_child_tree(force_failure(), &[state]);
        let child_id = tree.node_id("dec/child").unwrap();
        assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
        assert_eq!(child.ticks(), 1);
        assert_eq!(tree.state(child_id), NodeState::Idle);
    }

    let (mut tree, _) = single_child_tree(force_failure(), &[Status::Running, Status::Success]);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);

    let (mut tree, _) = single_child_tree(force_failure(), &[Status::Skipped]);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Skipped);
}

// ---------------------------------------------------------------------------
// Repeat
// ---------------------------------------------------------------------------

#[test]
fn repeat_loops_until_num_cycles_succeed() {
    let (mut tree, child) = single_child_tree(repeat(3), &[Status::Success]);
    let child_id = tree.node_id("dec/child").unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(child.ticks(), 3);
    assert_eq!(tree.state(child_id), NodeState::Idle);
}

#[test]
fn repeat_fails_immediately_and_resets_counter() {
    let (mut tree, child) = single_child_tree(
        repeat(2),
        &[
            Status::Success,
            Status::Failure,
            Status::Success,
            Status::Success,
        ],
    );
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert_eq!(child.ticks(), 2); // 第一次成功 + 第二次失败

    // 失败会清零计数，因此需要再次成功 2 次
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(child.ticks(), 4);
}

#[test]
fn repeat_returns_running_and_resumes_count() {
    let (mut tree, child) = single_child_tree(
        repeat(2),
        &[Status::Running, Status::Success, Status::Success],
    );
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(child.ticks(), 1);

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(child.ticks(), 3);
}

#[test]
fn repeat_zero_cycles_succeeds_without_ticking() {
    let (mut tree, child) = single_child_tree(repeat(0), &[Status::Failure]);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(child.ticks(), 0);
}

#[test]
fn repeat_skipped_passes_through_and_resets_child() {
    let (mut tree, child) = single_child_tree(repeat(2), &[Status::Skipped]);
    let child_id = tree.node_id("dec/child").unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Skipped);
    assert_eq!(child.ticks(), 1);
    assert_eq!(tree.state(child_id), NodeState::Idle);
}

#[test]
fn repeat_halt_resets_counter_and_child() {
    let (mut tree, child) = single_child_tree(
        repeat(2),
        &[
            Status::Success,
            Status::Running,
            Status::Success,
            Status::Success,
        ],
    );
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(child.ticks(), 2); // 1 次成功 + 1 次 Running
    tree.halt().unwrap();
    assert_eq!(child.halts(), 1);

    // 计数器被清零：需要再成功 2 次
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(child.ticks(), 4);
}

// ---------------------------------------------------------------------------
// RetryUntilSuccessful
// ---------------------------------------------------------------------------

#[test]
fn retry_retries_until_success() {
    let (mut tree, child) = single_child_tree(
        retry_until_successful(3),
        &[Status::Failure, Status::Failure, Status::Success],
    );
    let child_id = tree.node_id("dec/child").unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(child.ticks(), 3);
    assert_eq!(tree.state(child_id), NodeState::Idle);
}

#[test]
fn retry_fails_after_max_attempts() {
    let (mut tree, child) = single_child_tree(retry_until_successful(3), &[Status::Failure]);
    let child_id = tree.node_id("dec/child").unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert_eq!(child.ticks(), 3);
    assert_eq!(tree.state(child_id), NodeState::Idle);
}

#[test]
fn retry_zero_attempts_fails_without_ticking() {
    let (mut tree, child) = single_child_tree(retry_until_successful(0), &[Status::Success]);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert_eq!(child.ticks(), 0);
}

#[test]
fn retry_returns_running_and_resumes_attempt_count() {
    let (mut tree, child) = single_child_tree(
        retry_until_successful(3),
        &[Status::Failure, Status::Running, Status::Success],
    );
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(child.ticks(), 2);

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(child.ticks(), 3);
}

#[test]
fn retry_skipped_passes_through_and_resets_child() {
    let (mut tree, child) = single_child_tree(retry_until_successful(3), &[Status::Skipped]);
    let child_id = tree.node_id("dec/child").unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Skipped);
    assert_eq!(child.ticks(), 1);
    assert_eq!(tree.state(child_id), NodeState::Idle);
}

#[test]
fn retry_halt_resets_attempt_counter() {
    let (mut tree, child) = single_child_tree(
        retry_until_successful(2),
        &[
            Status::Failure,
            Status::Running,
            Status::Failure,
            Status::Success,
        ],
    );
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(child.ticks(), 2); // Failure(1) + Running
    tree.halt().unwrap();
    assert_eq!(child.halts(), 1);

    // 计数清零：还能再失败一次后成功（若计数未清零，第二次失败会直接判定失败）
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(child.ticks(), 4);
}

// ---------------------------------------------------------------------------
// SubTree
// ---------------------------------------------------------------------------

#[test]
fn subtree_passes_through_child_outcome_and_resets_on_completion() {
    for state in [Status::Success, Status::Failure] {
        let (mut tree, child) = single_child_tree(subtree("Sub"), &[state]);
        let child_id = tree.node_id("dec/child").unwrap();
        assert_eq!(
            tree.tick_once().unwrap(),
            if state == Status::Success {
                NodeState::Success
            } else {
                NodeState::Failure
            }
        );
        assert_eq!(child.ticks(), 1);
        assert_eq!(tree.state(child_id), NodeState::Idle);
    }

    let (mut tree, _) = single_child_tree(subtree("Sub"), &[Status::Running, Status::Success]);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);

    let (mut tree, _) = single_child_tree(subtree("Sub"), &[Status::Skipped]);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Skipped);
}

#[test]
fn subtree_halt_resets_child() {
    let (mut tree, child) = single_child_tree(subtree("Sub"), &[Status::Running, Status::Success]);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    tree.halt().unwrap();
    assert_eq!(child.halts(), 1);
    let child_id = tree.node_id("dec/child").unwrap();
    assert_eq!(tree.state(child_id), NodeState::Idle);
}

#[test]
fn subtree_template_function_with_type_safe_key_remapping() {
    // 子树模板函数：把目标 key 作为参数传入（编译期保证 Key<T> 类型一致）
    fn move_subtree(target: Key<u32>) -> NodeBuilder {
        seq().named("MoveSub").child(
            node(MoveToNode {
                target: Input::new(target),
                report: Output::new(Key::new("sub_report")),
            })
            .named("move"),
        )
    }

    struct MoveToNode {
        target: Input<u32>,
        report: Output<bool>,
    }
    impl Node for MoveToNode {
        fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
            let target = self.target.get(ctx)?;
            self.report.set(ctx, target > 0)?;
            Ok(Status::Success)
        }
        fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
            Ok(())
        }
        fn kind(&self) -> NodeKind {
            NodeKind::Action
        }
    }

    let mut tree = TreeBuilder::new()
        .build(
            seq()
                .named("root")
                .child(subtree("MoveSubBoundary").child(move_subtree(Key::new("goal")))),
        )
        .unwrap();
    let goal_path = tree.node_id("root/MoveSubBoundary/MoveSub/move").unwrap();
    assert!(tree.full_path(goal_path).ends_with("move"));

    tree.blackboard_mut()
        .set(&Key::<u32>::new("goal"), 7)
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard()
            .get(&Key::<bool>::new("sub_report"))
            .unwrap(),
        Some(true)
    );
}
