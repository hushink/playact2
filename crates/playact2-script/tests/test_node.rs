use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use playact2::{
    Blackboard, Clock, Factory, FromPortValues, Key, NodeKind, NodeManifest, NodeState, Status,
    TreeBuilder, node,
};
use playact2_script::{ScriptEnums, TestNode, TestNodeConfig};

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
fn test_node_manifest_registration_and_default_status() {
    assert_eq!(TestNode::MANIFEST.name, "TestNode");
    assert_eq!(TestNode::MANIFEST.kind, NodeKind::Action);
    assert!(TestNode::MANIFEST.ports.is_empty());

    let mut factory = Factory::new();
    factory.register_ports::<TestNode>().unwrap();
    assert!(factory.contains("TestNode"));
    let built = factory.build_with_ports("TestNode", &[]).unwrap();
    assert_eq!(built.kind(), NodeKind::Action);
    assert!(factory.build_with_ports("TestNode", &[]).is_ok());
    assert!(TestNode::from_port_values(&[]).is_ok());

    for status in [Status::Success, Status::Failure, Status::Skipped] {
        let node_instance = TestNode::new(TestNodeConfig::new(status)).unwrap();
        let mut tree = TreeBuilder::new().build(node(node_instance)).unwrap();
        assert_eq!(tree.tick_once().unwrap(), NodeState::from(status));
    }
}

#[test]
fn test_node_runs_completion_scripts_conditionally() {
    for (status, expected_branch) in [(Status::Success, "success"), (Status::Failure, "failure")] {
        let config = TestNodeConfig::new(status)
            .with_success_script("let branch = \"success\"")
            .with_failure_script("let branch = \"failure\"")
            .with_post_script("post_count += 1");
        let mut bb = Blackboard::new();
        bb.set(&Key::<i32>::new("post_count"), 0).unwrap();
        let node_instance = TestNode::new(config).unwrap();
        let mut tree = TreeBuilder::new()
            .with_blackboard(bb)
            .build(node(node_instance))
            .unwrap();
        assert_eq!(tree.tick_once().unwrap(), NodeState::from(status));
        assert_eq!(
            tree.blackboard()
                .get(&Key::<String>::new("branch"))
                .unwrap(),
            Some(expected_branch.into())
        );
        assert_eq!(
            tree.blackboard()
                .get(&Key::<i32>::new("post_count"))
                .unwrap(),
            Some(1)
        );
    }
}

#[test]
fn test_node_return_status_script_resolves_status_names_numbers_and_enums() {
    let enums = Arc::new(ScriptEnums::new().with_enum("GOOD", 1));
    let config = TestNodeConfig::new(Status::Failure)
        .with_return_status_script("if mode == GOOD { SUCCESS } else { FAILURE }");
    let node_instance = TestNode::new(config)
        .unwrap()
        .with_enums(Arc::clone(&enums));
    let mut bb = Blackboard::new();
    bb.set(&Key::<i64>::new("mode"), 1).unwrap();
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(node(node_instance))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    tree.blackboard_mut()
        .set(&Key::<i64>::new("mode"), 2)
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);

    // String status names and numeric status values.
    let string_status = TestNode::new(
        TestNodeConfig::new(Status::Failure).with_return_status_script("\"SKIPPED\""),
    )
    .unwrap();
    let mut tree = TreeBuilder::new().build(node(string_status)).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Skipped);

    let alias_status =
        TestNode::new(TestNodeConfig::new(Status::Failure).with_return_status_script("SKIPPED"))
            .unwrap();
    let mut tree = TreeBuilder::new().build(node(alias_status)).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Skipped);

    // Status aliases in the return status script override same-named custom enums; completion scripts see only custom enums.
    let base = Arc::new(ScriptEnums::new().with_enum("SUCCESS", 99));
    let config = TestNodeConfig::new(Status::Failure)
        .with_return_status_script("SUCCESS")
        .with_post_script("let post_value = SUCCESS");
    let node_instance = TestNode::new(config).unwrap().with_enums(Arc::clone(&base));
    let mut tree = TreeBuilder::new().build(node(node_instance)).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard()
            .get(&Key::<i64>::new("post_value"))
            .unwrap(),
        Some(99)
    );
}

#[test]
fn test_node_return_status_script_errors_and_parse_errors() {
    assert!(
        TestNode::new(TestNodeConfig::new(Status::Success).with_return_status_script("let x ="))
            .is_err()
    );
    assert!(
        TestNode::new(TestNodeConfig::new(Status::Success).with_post_script("let x =")).is_err()
    );

    for (script, needle) in [
        ("\"IDLE\"", "IDLE"),
        ("0", "invalid status"),
        ("3.5", "NodeStatus-compatible"),
    ] {
        let node_instance =
            TestNode::new(TestNodeConfig::new(Status::Success).with_return_status_script(script))
                .unwrap();
        let mut tree = TreeBuilder::new().build(node(node_instance)).unwrap();
        let err = tree.tick_once().unwrap_err();
        assert!(err.to_string().contains(needle), "{script} => {err}");
    }

    // Completion scripts do not include status aliases; referencing SUCCESS errors as an unknown variable.
    let node_instance =
        TestNode::new(TestNodeConfig::new(Status::Success).with_post_script("let seen = SUCCESS"))
            .unwrap();
    let mut tree = TreeBuilder::new().build(node(node_instance)).unwrap();
    let err = tree.tick_once().unwrap_err();
    assert!(err.to_string().contains("SUCCESS"), "{err}");
}

#[test]
fn test_node_async_delay_uses_clock_runs_once_then_halt_resets() {
    let clock = ManualClock::new();
    let config = TestNodeConfig::new(Status::Success)
        .with_async_delay_msec(100)
        .with_post_script("done += 1");
    let node_instance = TestNode::new(config).unwrap();
    let mut bb = Blackboard::new();
    bb.set(&Key::<i32>::new("done"), 0).unwrap();
    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .with_clock(Box::new(clock.clone()))
        .build(node(node_instance))
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    clock.advance(Duration::from_millis(99));
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    clock.advance(Duration::from_millis(1));
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard().get(&Key::<i32>::new("done")).unwrap(),
        Some(1)
    );

    // The second activation waits for the async delay again and runs the post script again after completion.
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(
        tree.blackboard().get(&Key::<i32>::new("done")).unwrap(),
        Some(1)
    );
    clock.advance(Duration::from_millis(100));
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard().get(&Key::<i32>::new("done")).unwrap(),
        Some(2)
    );

    // halt clears the pending delay state; the next tick restarts timing.
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    tree.halt().unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    clock.advance(Duration::from_millis(100));
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard().get(&Key::<i32>::new("done")).unwrap(),
        Some(3)
    );
}
