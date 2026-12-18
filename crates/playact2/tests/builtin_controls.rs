mod common;

use common::{ScriptHandle, ScriptNode};
use playact2::*;

fn script_leaf(states: &[Status]) -> (ScriptNode, ScriptHandle) {
    ScriptNode::leaf(states)
}

struct AlwaysSkipGuard;

impl Guard for AlwaysSkipGuard {
    fn check(&mut self, _ctx: &mut dyn NodeContext) -> Result<GuardOutcome, NodeError> {
        Ok(GuardOutcome::Skip)
    }
}

#[test]
fn sequence_integrates_with_guard_skipped_child() {
    let (c2, c2h) = script_leaf(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(
            seq()
                .named("seq")
                .child(
                    always_success()
                        .named("gated")
                        .with_guard(Box::new(AlwaysSkipGuard)),
                )
                .child(node(c2).named("c2")),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(c2h.ticks(), 1);
    let gated = tree.node_id("seq/gated").unwrap();
    assert_eq!(tree.state(gated), NodeState::Idle);

    let mut tree = TreeBuilder::new()
        .build(
            seq().named("seq").child(
                always_success()
                    .named("gated")
                    .with_guard(Box::new(AlwaysSkipGuard)),
            ),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Skipped);
    let gated = tree.node_id("seq/gated").unwrap();
    assert_eq!(tree.state(gated), NodeState::Idle);
}

// ---------------------------------------------------------------------------
// Sequence
// ---------------------------------------------------------------------------

#[test]
fn sequence_succeeds_when_all_children_succeed() {
    let (c1, c1h) = script_leaf(&[Status::Success]);
    let (c2, c2h) = script_leaf(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(
            seq()
                .named("seq")
                .child(node(c1).named("c1"))
                .child(node(c2).named("c2")),
        )
        .unwrap();
    let c1_id = tree.node_id("seq/c1").unwrap();
    let c2_id = tree.node_id("seq/c2").unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(c1h.ticks(), 1);
    assert_eq!(c2h.ticks(), 1);
    assert_eq!(tree.state(c1_id), NodeState::Idle);
    assert_eq!(tree.state(c2_id), NodeState::Idle);
}

#[test]
fn sequence_stops_on_failure_and_resets() {
    let (c1, c1h) = script_leaf(&[Status::Failure]);
    let (c2, c2h) = script_leaf(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(
            seq()
                .named("seq")
                .child(node(c1).named("c1"))
                .child(node(c2).named("c2")),
        )
        .unwrap();
    let c1_id = tree.node_id("seq/c1").unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert_eq!(c1h.ticks(), 1);
    assert_eq!(c2h.ticks(), 0);
    assert_eq!(tree.state(c1_id), NodeState::Idle);
}

#[test]
fn sequence_running_resumes_where_left_off() {
    let (c1, c1h) = script_leaf(&[Status::Running, Status::Success]);
    let (c2, c2h) = script_leaf(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(
            seq()
                .named("seq")
                .child(node(c1).named("c1"))
                .child(node(c2).named("c2")),
        )
        .unwrap();
    let c1_id = tree.node_id("seq/c1").unwrap();
    let c2_id = tree.node_id("seq/c2").unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(c1h.ticks(), 1);
    assert_eq!(c2h.ticks(), 0);
    assert_eq!(tree.state(c1_id), NodeState::Running);
    assert_eq!(tree.state(c2_id), NodeState::Idle);

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(c1h.ticks(), 2);
    assert_eq!(c2h.ticks(), 1);
    assert_eq!(tree.state(c1_id), NodeState::Idle);
    assert_eq!(tree.state(c2_id), NodeState::Idle);
}

#[test]
fn sequence_skips_skipped_children_and_continues() {
    let (c1, c1h) = script_leaf(&[Status::Skipped]);
    let (c2, c2h) = script_leaf(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(
            seq()
                .named("seq")
                .child(node(c1).named("c1"))
                .child(node(c2).named("c2")),
        )
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(c1h.ticks(), 1);
    assert_eq!(c2h.ticks(), 1);
}

#[test]
fn sequence_all_children_skipped_returns_skipped() {
    let (c1, _) = script_leaf(&[Status::Skipped]);
    let (c2, _) = script_leaf(&[Status::Skipped]);
    let mut tree = TreeBuilder::new()
        .build(
            seq()
                .named("seq")
                .child(node(c1).named("c1"))
                .child(node(c2).named("c2")),
        )
        .unwrap();
    let c1_id = tree.node_id("seq/c1").unwrap();
    let c2_id = tree.node_id("seq/c2").unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Skipped);
    assert_eq!(tree.state(c1_id), NodeState::Idle);
    assert_eq!(tree.state(c2_id), NodeState::Idle);
}

#[test]
fn sequence_halt_resets_progress() {
    let (c1, c1h) = script_leaf(&[Status::Running, Status::Success]);
    let (c2, c2h) = script_leaf(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(
            seq()
                .named("seq")
                .child(node(c1).named("c1"))
                .child(node(c2).named("c2")),
        )
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    tree.halt().unwrap();
    assert_eq!(c1h.halts(), 1);

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(c1h.ticks(), 2);
    assert_eq!(c2h.ticks(), 1);
}

// ---------------------------------------------------------------------------
// Fallback
// ---------------------------------------------------------------------------

#[test]
fn fallback_succeeds_on_first_success() {
    let (c1, c1h) = script_leaf(&[Status::Failure]);
    let (c2, c2h) = script_leaf(&[Status::Success]);
    let (c3, c3h) = script_leaf(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(
            fallback()
                .named("fb")
                .child(node(c1).named("c1"))
                .child(node(c2).named("c2"))
                .child(node(c3).named("c3")),
        )
        .unwrap();
    let c2_id = tree.node_id("fb/c2").unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(c1h.ticks(), 1);
    assert_eq!(c2h.ticks(), 1);
    assert_eq!(c3h.ticks(), 0);
    assert_eq!(tree.state(c2_id), NodeState::Idle);
}

#[test]
fn fallback_fails_when_all_children_fail() {
    let (c1, _) = script_leaf(&[Status::Failure]);
    let (c2, _) = script_leaf(&[Status::Failure]);
    let mut tree = TreeBuilder::new()
        .build(
            fallback()
                .named("fb")
                .child(node(c1).named("c1"))
                .child(node(c2).named("c2")),
        )
        .unwrap();
    let c1_id = tree.node_id("fb/c1").unwrap();
    let c2_id = tree.node_id("fb/c2").unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert_eq!(tree.state(c1_id), NodeState::Idle);
    assert_eq!(tree.state(c2_id), NodeState::Idle);
}

#[test]
fn fallback_running_resumes_and_rewinds_to_failed_slot() {
    let (c1, c1h) = script_leaf(&[Status::Running, Status::Failure]);
    let (c2, c2h) = script_leaf(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(
            fallback()
                .named("fb")
                .child(node(c1).named("c1"))
                .child(node(c2).named("c2")),
        )
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(c1h.ticks(), 1);
    assert_eq!(c2h.ticks(), 0);

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(c1h.ticks(), 2);
    assert_eq!(c2h.ticks(), 1);
}

#[test]
fn fallback_skipped_children_and_all_skipped_returns_skipped() {
    let (c1, _) = script_leaf(&[Status::Skipped]);
    let (c2, _) = script_leaf(&[Status::Failure]);
    let mut tree = TreeBuilder::new()
        .build(
            fallback()
                .named("fb")
                .child(node(c1).named("c1"))
                .child(node(c2).named("c2")),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);

    let (c1, _) = script_leaf(&[Status::Skipped]);
    let (c2, _) = script_leaf(&[Status::Skipped]);
    let mut tree = TreeBuilder::new()
        .build(
            fallback()
                .named("fb")
                .child(node(c1).named("c1"))
                .child(node(c2).named("c2")),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Skipped);
}

// ---------------------------------------------------------------------------
// ReactiveSequence
// ---------------------------------------------------------------------------

#[test]
fn reactive_sequence_reticks_earlier_children() {
    let (c1, c1h) = script_leaf(&[Status::Success, Status::Success]);
    let (c2, c2h) = script_leaf(&[Status::Running, Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(
            reactive_seq()
                .named("rs")
                .child(node(c1).named("c1"))
                .child(node(c2).named("c2")),
        )
        .unwrap();
    let c1_id = tree.node_id("rs/c1").unwrap();
    let c2_id = tree.node_id("rs/c2").unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(c1h.ticks(), 1);
    assert_eq!(c2h.ticks(), 1);
    assert_eq!(tree.state(c1_id), NodeState::Idle);
    assert_eq!(tree.state(c2_id), NodeState::Running);

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(c1h.ticks(), 2);
    assert_eq!(c2h.ticks(), 2);
    assert_eq!(tree.state(c1_id), NodeState::Idle);
    assert_eq!(tree.state(c2_id), NodeState::Idle);
}

#[test]
fn reactive_sequence_fails_fast_and_resets_others() {
    let (c1, _) = script_leaf(&[Status::Success]);
    let (c2, _) = script_leaf(&[Status::Failure]);
    let (c3, c3h) = script_leaf(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(
            reactive_seq()
                .named("rs")
                .child(node(c1).named("c1"))
                .child(node(c2).named("c2"))
                .child(node(c3).named("c3")),
        )
        .unwrap();
    let c1_id = tree.node_id("rs/c1").unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert_eq!(c3h.ticks(), 0);
    assert_eq!(tree.state(c1_id), NodeState::Idle);
}

#[test]
fn reactive_sequence_halts_other_running_children() {
    // tick1: c1 Success, c2 Running -> c2 Running
    // tick2: c1 Running -> c2 is halted
    let (c1, c1h) = script_leaf(&[Status::Success, Status::Running]);
    let (c2, c2h) = script_leaf(&[Status::Running]);
    let mut tree = TreeBuilder::new()
        .build(
            reactive_seq()
                .named("rs")
                .child(node(c1).named("c1"))
                .child(node(c2).named("c2")),
        )
        .unwrap();
    let c1_id = tree.node_id("rs/c1").unwrap();
    let c2_id = tree.node_id("rs/c2").unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(tree.state(c1_id), NodeState::Idle);
    assert_eq!(tree.state(c2_id), NodeState::Running);
    assert_eq!(c2h.halts(), 0);

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(c1h.ticks(), 2);
    assert_eq!(c2h.halts(), 1);
    assert_eq!(tree.state(c1_id), NodeState::Running);
    assert_eq!(tree.state(c2_id), NodeState::Idle);
}

#[test]
fn reactive_sequence_all_skipped_returns_skipped() {
    let (c1, c1h) = script_leaf(&[Status::Skipped]);
    let (c2, c2h) = script_leaf(&[Status::Skipped]);
    let mut tree = TreeBuilder::new()
        .build(
            reactive_seq()
                .named("rs")
                .child(node(c1).named("c1"))
                .child(node(c2).named("c2")),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Skipped);
    assert_eq!(c1h.ticks(), 1);
    assert_eq!(c2h.ticks(), 1);
}

// ---------------------------------------------------------------------------
// ReactiveFallback
// ---------------------------------------------------------------------------

#[test]
fn reactive_fallback_reticks_earlier_children() {
    let (c1, c1h) = script_leaf(&[Status::Failure, Status::Failure]);
    let (c2, c2h) = script_leaf(&[Status::Running, Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(
            reactive_fallback()
                .named("rf")
                .child(node(c1).named("c1"))
                .child(node(c2).named("c2")),
        )
        .unwrap();
    let c1_id = tree.node_id("rf/c1").unwrap();
    let c2_id = tree.node_id("rf/c2").unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(c1h.ticks(), 1);
    assert_eq!(c2h.ticks(), 1);
    assert_eq!(tree.state(c1_id), NodeState::Idle);
    assert_eq!(tree.state(c2_id), NodeState::Running);

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(c1h.ticks(), 2);
    assert_eq!(c2h.ticks(), 2);
    assert_eq!(tree.state(c1_id), NodeState::Idle);
    assert_eq!(tree.state(c2_id), NodeState::Idle);
}

#[test]
fn reactive_fallback_succeeds_fast_and_fails_when_all_fail() {
    let (c1, _) = script_leaf(&[Status::Success]);
    let (c2, c2h) = script_leaf(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(
            reactive_fallback()
                .named("rf")
                .child(node(c1).named("c1"))
                .child(node(c2).named("c2")),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(c2h.ticks(), 0);

    let (c1, _) = script_leaf(&[Status::Failure]);
    let (c2, _) = script_leaf(&[Status::Failure]);
    let mut tree = TreeBuilder::new()
        .build(
            reactive_fallback()
                .named("rf")
                .child(node(c1).named("c1"))
                .child(node(c2).named("c2")),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
}

#[test]
fn reactive_fallback_all_skipped_returns_skipped() {
    let (c1, _) = script_leaf(&[Status::Skipped]);
    let (c2, _) = script_leaf(&[Status::Skipped]);
    let mut tree = TreeBuilder::new()
        .build(
            reactive_fallback()
                .named("rf")
                .child(node(c1).named("c1"))
                .child(node(c2).named("c2")),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Skipped);
}

// ---------------------------------------------------------------------------
// Parallel
// ---------------------------------------------------------------------------

#[test]
fn parallel_default_succeeds_when_all_succeed() {
    let (c1, c1h) = script_leaf(&[Status::Success]);
    let (c2, c2h) = script_leaf(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(
            node(Parallel::default())
                .named("p")
                .child(node(c1).named("c1"))
                .child(node(c2).named("c2")),
        )
        .unwrap();
    let c1_id = tree.node_id("p/c1").unwrap();
    let c2_id = tree.node_id("p/c2").unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(c1h.ticks(), 1);
    assert_eq!(c2h.ticks(), 1);
    assert_eq!(tree.state(c1_id), NodeState::Idle);
    assert_eq!(tree.state(c2_id), NodeState::Idle);
}

#[test]
fn parallel_default_fails_on_first_failure_without_ticking_rest() {
    let (c1, c1h) = script_leaf(&[Status::Failure]);
    let (c2, c2h) = script_leaf(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(
            node(Parallel::default())
                .named("p")
                .child(node(c1).named("c1"))
                .child(node(c2).named("c2")),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert_eq!(c1h.ticks(), 1);
    assert_eq!(c2h.ticks(), 0);
}

#[test]
fn parallel_remembers_completed_children() {
    let (c1, c1h) = script_leaf(&[Status::Running, Status::Success]);
    let (c2, c2h) = script_leaf(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(
            node(Parallel::default())
                .named("p")
                .child(node(c1).named("c1"))
                .child(node(c2).named("c2")),
        )
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(c1h.ticks(), 1);
    assert_eq!(c2h.ticks(), 1);

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    // The already-completed c2 is not ticked again
    assert_eq!(c1h.ticks(), 2);
    assert_eq!(c2h.ticks(), 1);
}

#[test]
fn parallel_success_threshold_stops_early() {
    let (c1, _) = script_leaf(&[Status::Success]);
    let (c2, _) = script_leaf(&[Status::Success]);
    let (c3, c3h) = script_leaf(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(
            node(Parallel::new(2, 3))
                .named("p")
                .child(node(c1).named("c1"))
                .child(node(c2).named("c2"))
                .child(node(c3).named("c3")),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(c3h.ticks(), 0);
}

#[test]
fn parallel_failure_threshold_stops_early() {
    let (c1, _) = script_leaf(&[Status::Failure]);
    let (c2, _) = script_leaf(&[Status::Failure]);
    let (c3, c3h) = script_leaf(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(
            node(Parallel::new(3, 2))
                .named("p")
                .child(node(c1).named("c1"))
                .child(node(c2).named("c2"))
                .child(node(c3).named("c3")),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert_eq!(c3h.ticks(), 0);
}

#[test]
fn parallel_fails_early_when_success_is_impossible() {
    let (c1, _) = script_leaf(&[Status::Failure]);
    let (c2, c2h) = script_leaf(&[Status::Success]);
    let (c3, _) = script_leaf(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(
            node(Parallel::new(3, 3))
                .named("p")
                .child(node(c1).named("c1"))
                .child(node(c2).named("c2"))
                .child(node(c3).named("c3")),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert_eq!(c2h.ticks(), 0);
}

#[test]
fn parallel_threshold_exceeding_children_is_an_error() {
    let (c1, _) = script_leaf(&[Status::Success]);
    let (c2, _) = script_leaf(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(
            node(Parallel::new(3, 1))
                .named("p")
                .child(node(c1).named("c1"))
                .child(node(c2).named("c2")),
        )
        .unwrap();
    let err = match tree.tick_once() {
        Ok(state) => panic!("expected error, got {state:?}"),
        Err(err) => err,
    };
    assert!(err.to_string().contains("less than threshold"), "{err}");

    let (c1, _) = script_leaf(&[Status::Success]);
    let (c2, _) = script_leaf(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(
            node(Parallel::new(1, 3))
                .named("p")
                .child(node(c1).named("c1"))
                .child(node(c2).named("c2")),
        )
        .unwrap();
    let err = match tree.tick_once() {
        Ok(state) => panic!("expected error, got {state:?}"),
        Err(err) => err,
    };
    assert!(err.to_string().contains("less than threshold"), "{err}");
}

#[test]
fn parallel_default_skipped_children_count_as_success() {
    // Matches upstream: when success_threshold is negative (default -1), skipped children count toward the success threshold.
    let (c1, _) = script_leaf(&[Status::Skipped]);
    let (c2, _) = script_leaf(&[Status::Skipped]);
    let mut tree = TreeBuilder::new()
        .build(
            node(Parallel::default())
                .named("p")
                .child(node(c1).named("c1"))
                .child(node(c2).named("c2")),
        )
        .unwrap();
    let c1_id = tree.node_id("p/c1").unwrap();
    let c2_id = tree.node_id("p/c2").unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(tree.state(c1_id), NodeState::Idle);
    assert_eq!(tree.state(c2_id), NodeState::Idle);
}

#[test]
fn parallel_all_skipped_with_positive_threshold_returns_skipped() {
    let (c1, _) = script_leaf(&[Status::Skipped]);
    let (c2, _) = script_leaf(&[Status::Skipped]);
    let mut tree = TreeBuilder::new()
        .build(
            node(Parallel::new(1, 2))
                .named("p")
                .child(node(c1).named("c1"))
                .child(node(c2).named("c2")),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Skipped);
}

#[test]
fn parallel_halt_clears_progress() {
    let (c1, c1h) = script_leaf(&[Status::Running, Status::Success]);
    let (c2, c2h) = script_leaf(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(
            node(Parallel::default())
                .named("p")
                .child(node(c1).named("c1"))
                .child(node(c2).named("c2")),
        )
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    tree.halt().unwrap();
    assert_eq!(c1h.halts(), 1);

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(c1h.ticks(), 2);
    assert_eq!(c2h.ticks(), 2);
}

// ---------------------------------------------------------------------------
// IfThenElse
// ---------------------------------------------------------------------------

#[test]
fn if_then_else_runs_then_branch_on_condition_success() {
    let (cond, cond_h) = script_leaf(&[Status::Success]);
    let (then_n, then_h) = script_leaf(&[Status::Success]);
    let (else_n, else_h) = script_leaf(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(
            if_then_else()
                .named("ite")
                .child(node(cond).named("cond"))
                .child(node(then_n).named("then"))
                .child(node(else_n).named("else")),
        )
        .unwrap();
    let then_id = tree.node_id("ite/then").unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(cond_h.ticks(), 1);
    assert_eq!(then_h.ticks(), 1);
    assert_eq!(else_h.ticks(), 0);
    assert_eq!(tree.state(then_id), NodeState::Idle);
}

#[test]
fn if_then_else_with_two_children_fails_when_condition_fails() {
    let (cond, _) = script_leaf(&[Status::Failure]);
    let (then_n, then_h) = script_leaf(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(
            if_then_else()
                .named("ite")
                .child(node(cond).named("cond"))
                .child(node(then_n).named("then")),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert_eq!(then_h.ticks(), 0);
}

#[test]
fn if_then_else_runs_else_branch_when_condition_fails() {
    let (cond, cond_h) = script_leaf(&[Status::Failure]);
    let (then_n, then_h) = script_leaf(&[Status::Success]);
    let (else_n, else_h) = script_leaf(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(
            if_then_else()
                .named("ite")
                .child(node(cond).named("cond"))
                .child(node(then_n).named("then"))
                .child(node(else_n).named("else")),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(cond_h.ticks(), 1);
    assert_eq!(then_h.ticks(), 0);
    assert_eq!(else_h.ticks(), 1);
}

#[test]
fn if_then_else_keeps_selected_branch_while_running() {
    let (cond, cond_h) = script_leaf(&[Status::Success]);
    let (then_n, then_h) = script_leaf(&[Status::Running, Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(
            if_then_else()
                .named("ite")
                .child(node(cond).named("cond"))
                .child(node(then_n).named("then")),
        )
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(cond_h.ticks(), 1);
    assert_eq!(then_h.ticks(), 1);

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(cond_h.ticks(), 1);
    assert_eq!(then_h.ticks(), 2);
}

#[test]
fn if_then_else_condition_skipped_propagates_and_resets() {
    let (cond, _) = script_leaf(&[Status::Skipped]);
    let (then_n, then_h) = script_leaf(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(
            if_then_else()
                .named("ite")
                .child(node(cond).named("cond"))
                .child(node(then_n).named("then")),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Skipped);
    assert_eq!(then_h.ticks(), 0);
}

#[test]
fn if_then_else_halt_resets_selected_branch() {
    let (cond, cond_h) = script_leaf(&[Status::Success]);
    let (then_n, then_h) = script_leaf(&[Status::Running, Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(
            if_then_else()
                .named("ite")
                .child(node(cond).named("cond"))
                .child(node(then_n).named("then")),
        )
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    tree.halt().unwrap();
    assert_eq!(then_h.halts(), 1);

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    // After halt, child_idx resets and execution restarts from the condition node
    assert_eq!(cond_h.ticks(), 2);
    assert_eq!(then_h.ticks(), 2);
}

#[test]
fn if_then_else_validates_child_count() {
    let (cond, _) = script_leaf(&[Status::Success]);
    let one_child = if_then_else().named("ite").child(node(cond).named("cond"));
    match TreeBuilder::new().build(one_child) {
        Err(Error::Build(e)) => assert!(e.to_string().contains("2 or 3"), "{e}"),
        other => panic!("expected build error, got {other:?}"),
    }

    let (c1, _) = script_leaf(&[Status::Success]);
    let (c2, _) = script_leaf(&[Status::Success]);
    let (c3, _) = script_leaf(&[Status::Success]);
    let (c4, _) = script_leaf(&[Status::Success]);
    let four = if_then_else()
        .named("ite")
        .child(node(c1))
        .child(node(c2))
        .child(node(c3))
        .child(node(c4));
    match TreeBuilder::new().build(four) {
        Err(Error::Build(e)) => assert!(e.to_string().contains("2 or 3"), "{e}"),
        other => panic!("expected build error, got {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// WhileDoElse
// ---------------------------------------------------------------------------

#[test]
fn while_do_else_runs_do_branch_when_condition_succeeds() {
    let (cond, _) = script_leaf(&[Status::Success]);
    let (do_n, do_h) = script_leaf(&[Status::Success]);
    let (else_n, else_h) = script_leaf(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(
            while_do_else()
                .named("wde")
                .child(node(cond).named("cond"))
                .child(node(do_n).named("do"))
                .child(node(else_n).named("else")),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(do_h.ticks(), 1);
    assert_eq!(else_h.ticks(), 0);
}

#[test]
fn while_do_else_runs_else_branch_when_condition_fails() {
    let (cond, _) = script_leaf(&[Status::Failure]);
    let (do_n, do_h) = script_leaf(&[Status::Success]);
    let (else_n, else_h) = script_leaf(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(
            while_do_else()
                .named("wde")
                .child(node(cond).named("cond"))
                .child(node(do_n).named("do"))
                .child(node(else_n).named("else")),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(do_h.ticks(), 0);
    assert_eq!(else_h.ticks(), 1);
}

#[test]
fn while_do_else_with_two_children_fails_when_condition_fails() {
    let (cond, _) = script_leaf(&[Status::Failure]);
    let (do_n, do_h) = script_leaf(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(
            while_do_else()
                .named("wde")
                .child(node(cond).named("cond"))
                .child(node(do_n).named("do")),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert_eq!(do_h.ticks(), 0);
}

#[test]
fn while_do_else_halts_inactive_branch_before_running_active_branch() {
    // tick1: cond Failure -> else Running
    // tick2: cond Success -> halt else -> do Success
    let (cond, cond_h) = script_leaf(&[Status::Failure, Status::Success]);
    let (do_n, do_h) = script_leaf(&[Status::Success]);
    let (else_n, else_h) = script_leaf(&[Status::Running]);
    let mut tree = TreeBuilder::new()
        .build(
            while_do_else()
                .named("wde")
                .child(node(cond).named("cond"))
                .child(node(do_n).named("do"))
                .child(node(else_n).named("else")),
        )
        .unwrap();
    let else_id = tree.node_id("wde/else").unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(else_h.ticks(), 1);
    assert_eq!(tree.state(else_id), NodeState::Running);

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(cond_h.ticks(), 2);
    assert_eq!(do_h.ticks(), 1);
    assert_eq!(else_h.halts(), 1);
    assert_eq!(tree.state(else_id), NodeState::Idle);
}

#[test]
fn while_do_else_returns_running_while_condition_running() {
    let (cond, cond_h) = script_leaf(&[Status::Running, Status::Success]);
    let (do_n, do_h) = script_leaf(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(
            while_do_else()
                .named("wde")
                .child(node(cond).named("cond"))
                .child(node(do_n).named("do")),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(do_h.ticks(), 0);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(cond_h.ticks(), 2);
    assert_eq!(do_h.ticks(), 1);
}

#[test]
fn while_do_else_condition_skipped_propagates() {
    let (cond, _) = script_leaf(&[Status::Skipped]);
    let (do_n, do_h) = script_leaf(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(
            while_do_else()
                .named("wde")
                .child(node(cond).named("cond"))
                .child(node(do_n).named("do")),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Skipped);
    assert_eq!(do_h.ticks(), 0);
}

#[test]
fn while_do_else_validates_child_count() {
    let (cond, _) = script_leaf(&[Status::Success]);
    let one_child = while_do_else().named("wde").child(node(cond).named("cond"));
    match TreeBuilder::new().build(one_child) {
        Err(Error::Build(e)) => assert!(e.to_string().contains("2 or 3"), "{e}"),
        other => panic!("expected build error, got {other:?}"),
    }
}
