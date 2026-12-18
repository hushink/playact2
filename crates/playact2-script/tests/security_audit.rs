use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use playact2::{
    Blackboard, Clock, Factory, Key, Node, NodeContext, NodeError, NodeKind, Status, TreeBuilder,
    node,
};
use playact2_script::{
    BlackboardEnv, PreconditionNode, ScriptFactoryExt, ScriptValue, TestNode, TestNodeConfig,
    eval_script,
};

fn eval_bb(source: &str, bb: &mut Blackboard) -> Result<ScriptValue, String> {
    let mut env = BlackboardEnv::new(bb);
    eval_script(source, &mut env).map_err(|err| err.to_string())
}

#[test]
fn string_concatenation_is_bounded() {
    let mut source = String::from("let s = \"x\";");
    for _ in 0..21 {
        source.push_str("s += s;");
    }
    let mut bb = Blackboard::new();
    let err = eval_bb(&source, &mut bb).expect_err("string growth must be limited");
    let lower = err.to_lowercase();
    assert!(
        lower.contains("string") && (lower.contains("limit") || lower.contains("length")),
        "unexpected error: {err}"
    );
}

#[test]
fn integer_compound_division_remains_an_integer() {
    let mut bb = Blackboard::new();
    let value = eval_bb("let x = 4; x /= 2; x", &mut bb).unwrap();
    assert_eq!(value, ScriptValue::Int(2));
    assert_eq!(bb.get(&Key::<i64>::new("x")).unwrap(), Some(2));
}

#[test]
fn nan_is_falsey_and_float_remainder_by_zero_yields_nan() {
    let mut bb = Blackboard::new();
    let value = eval_bb("0.0 / 0.0", &mut bb).unwrap();
    assert!(!value.truthy());

    let mut bb = Blackboard::new();
    let value = eval_bb("let x = 1.0; x %= 0.0; x", &mut bb).unwrap();
    assert!(matches!(value, ScriptValue::Double(number) if number.is_nan()));
}

#[test]
fn blackboard_env_supports_wide_and_pointer_sized_integers() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<usize>::new("n"), 7usize).unwrap();
    bb.set(&Key::<i128>::new("m"), 5i128).unwrap();
    let value = eval_bb("n + m", &mut bb).unwrap();
    assert_eq!(value, ScriptValue::Int(12));

    let mut bb = Blackboard::new();
    bb.set(&Key::<usize>::new("n"), 7usize).unwrap();
    eval_bb("n = 8", &mut bb).unwrap();
    assert_eq!(bb.get(&Key::<usize>::new("n")).unwrap(), Some(8));
}

#[test]
fn test_node_does_not_run_post_script_or_restart_delay_while_running() {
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

    let mut bb = Blackboard::new();
    bb.set(&Key::<i32>::new("post_count"), 0).unwrap();
    bb.set(&Key::<i64>::new("mode"), 1).unwrap(); // RUNNING
    let config = TestNodeConfig::new(Status::Success)
        .with_return_status_script("mode")
        .with_post_script("post_count += 1");
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(node(TestNode::new(config).unwrap()))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), playact2::NodeState::Running);
    assert_eq!(tree.tick_once().unwrap(), playact2::NodeState::Running);
    assert_eq!(
        tree.blackboard()
            .get(&Key::<i32>::new("post_count"))
            .unwrap(),
        Some(0)
    );

    let clock = ManualClock::new();
    let mut bb = Blackboard::new();
    bb.set(&Key::<i64>::new("mode"), 1).unwrap();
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
    assert_eq!(tree.tick_once().unwrap(), playact2::NodeState::Running);
    tree.blackboard_mut()
        .set(&Key::<i64>::new("mode"), 2)
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), playact2::NodeState::Success);
}

struct FlakyChild {
    calls: usize,
}

impl Node for FlakyChild {
    fn tick(&mut self, _ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        self.calls += 1;
        match self.calls {
            1 => Ok(Status::Running),
            2 => Err(NodeError::new("boom")),
            _ => Ok(Status::Success),
        }
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

#[test]
fn precondition_reevaluates_after_child_error() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<i64>::new("allow"), 1).unwrap();
    let precondition = PreconditionNode::new("allow").unwrap();
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(node(precondition).child(node(FlakyChild { calls: 0 })))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), playact2::NodeState::Running);
    assert!(tree.tick_once().is_err());
    tree.blackboard_mut()
        .set(&Key::<i64>::new("allow"), 0)
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), playact2::NodeState::Failure);
}

#[test]
fn test_node_substitution_rejects_unknown_fields_and_empty_targets() {
    let unknown = r#"{
      "TestNodeConfigs": {
        "A": { "return_status": "SUCCESS", "typo_script": "let ok = 1" }
      },
      "SubstitutionRules": { "X": "A" }
    }"#;
    assert!(
        Factory::new()
            .load_test_node_substitutions(unknown)
            .is_err()
    );

    let empty = r#"{ "SubstitutionRules": { "X": "" } }"#;
    assert!(Factory::new().load_test_node_substitutions(empty).is_err());
}
