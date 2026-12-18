use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use playact2::{
    Blackboard, Clock, Key, Node, NodeContext, NodeError, NodeKind, Status, TreeBuilder, node,
};
use playact2_script::{
    PreconditionNode, ScriptFactoryExt, ScriptValue, TestNode, TestNodeConfig, eval_script,
    validate_script,
};

#[test]
fn infinity_equality_follows_rhai_semantics() {
    let mut bb = Blackboard::new();
    let mut env = playact2_script::BlackboardEnv::new(&mut bb);
    let value = eval_script("(1.0 / 0.0) == (1.0 / 0.0)", &mut env).unwrap();
    assert_eq!(value, ScriptValue::Int(0));
}

#[test]
fn if_else_branch_accepts_assignment() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<i64>::new("x"), 0).unwrap();
    let mut env = playact2_script::BlackboardEnv::new(&mut bb);
    let value = eval_script("if false { x = 1; } else { x = 7; } x", &mut env).unwrap();
    assert_eq!(value, ScriptValue::Int(7));
}

#[test]
fn hex_literal_expression_parses() {
    validate_script("\"ab\" + 0x1 + 2").expect("hex literal in expression must parse");
}

#[test]
fn nesting_limit_rejection_does_not_overflow_small_stacks() {
    std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(|| {
            let parens = format!("{}1{}", "(".repeat(129), ")".repeat(129));
            assert!(
                validate_script(&parens).is_err(),
                "over-deep parentheses must error"
            );
            let unary = format!("{}0", "!".repeat(129));
            assert!(
                validate_script(&unary).is_err(),
                "over-deep unary chain must error"
            );
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn script_complexity_limits_cover_source_depth_literals_and_operations() {
    let huge_source = format!("1 + 1 // {}", "x".repeat(300 * 1024));
    assert!(validate_script(&huge_source).is_err(), "source cap");

    let deep_unary = format!("{}0", "!".repeat(5000));
    assert!(
        validate_script(&deep_unary).is_err(),
        "expression depth cap"
    );

    let literal = format!("\"{}\"", "a".repeat(100_000));
    assert!(validate_script(&literal).is_err(), "string literal cap");

    let mut bb = Blackboard::new();
    let mut env = playact2_script::BlackboardEnv::new(&mut bb);
    let loop_script = "let i = 0; while i < 20000 { i += 1; } i";
    assert!(eval_script(loop_script, &mut env).is_err(), "operation cap");
}

struct RecordingChild {
    calls: usize,
    fail_on: usize,
    halts: Arc<Mutex<usize>>,
}

impl Node for RecordingChild {
    fn tick(&mut self, _ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        self.calls += 1;
        if self.calls == self.fail_on {
            return Err(NodeError::new("boom"));
        }
        if self.calls < self.fail_on {
            return Ok(Status::Running);
        }
        Ok(Status::Success)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        *self.halts.lock().unwrap() += 1;
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

fn precondition_with(fail_on: usize) -> (playact2::Tree, Arc<Mutex<usize>>) {
    let mut bb = Blackboard::new();
    bb.set(&Key::<i64>::new("allow"), 1).unwrap();
    let halts = Arc::new(Mutex::new(0));
    let tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(
            node(PreconditionNode::new("allow").unwrap()).child(node(RecordingChild {
                calls: 0,
                fail_on,
                halts: halts.clone(),
            })),
        )
        .unwrap();
    (tree, halts)
}

#[test]
fn precondition_halts_child_when_tick_errors() {
    let (mut tree, halts) = precondition_with(1);
    assert!(tree.tick_once().is_err());
    assert_eq!(*halts.lock().unwrap(), 0, "idle child needs no halt");

    let (mut tree, halts) = precondition_with(2);
    assert_eq!(tree.tick_once().unwrap(), playact2::NodeState::Running);
    assert!(tree.tick_once().is_err());
    assert_eq!(
        *halts.lock().unwrap(),
        1,
        "running tick error must halt child"
    );
}

#[derive(Clone)]
struct ManualClock {
    base: Instant,
    elapsed: Arc<Mutex<Duration>>,
}

impl ManualClock {
    fn new() -> Self {
        Self {
            base: Instant::now(),
            elapsed: Arc::new(Mutex::new(Duration::ZERO)),
        }
    }

    fn advance(&self, duration: Duration) {
        *self.elapsed.lock().unwrap() += duration;
    }
}

impl Clock for ManualClock {
    fn now(&self) -> Instant {
        self.base + *self.elapsed.lock().unwrap()
    }
}

#[test]
fn substitution_rules_reject_empty_filters() {
    let json = r#"{ "SubstitutionRules": { "": "TestNode" } }"#;
    assert!(
        playact2::Factory::new()
            .load_test_node_substitutions(json)
            .is_err()
    );
}

#[test]
fn test_node_completion_error_resets_async_delay() {
    let clock = ManualClock::new();
    let mut bb = Blackboard::new();
    // 99 is not a valid status, so completion errors after the delay.
    bb.set(&Key::<i64>::new("mode"), 99).unwrap();
    let config = TestNodeConfig::new(Status::Success)
        .with_async_delay_msec(10)
        .with_return_status_script("mode");
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .with_clock(Box::new(clock.clone()))
        .build(node(TestNode::new(config).unwrap()))
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), playact2::NodeState::Running);
    clock.advance(Duration::from_millis(10));
    assert!(tree.tick_once().is_err());

    tree.blackboard_mut()
        .set(&Key::<i64>::new("mode"), 2)
        .unwrap();
    assert_eq!(
        tree.tick_once().unwrap(),
        playact2::NodeState::Running,
        "delay must restart after a failed completion"
    );
    clock.advance(Duration::from_millis(10));
    assert_eq!(tree.tick_once().unwrap(), playact2::NodeState::Success);
}
