use std::time::Duration;

use playact2::*;

fn factory() -> Factory {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    factory
}

#[test]
fn sleep_and_delay_ports_accept_blackboard_pointers() {
    let clock = ManualClock::new();
    let mut bb = Blackboard::new();
    bb.set(&Key::<u64>::new("nap"), 50).unwrap();
    let def = TreeDefinition::new("Main", NodeDef::new("Sleep").with_port("msec", "{nap}"));
    let mut tree = factory()
        .instantiate_tree_with(&def, |builder| {
            builder
                .with_clock(Box::new(clock.clone()))
                .with_blackboard(bb)
        })
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    clock.advance(Duration::from_millis(49));
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    clock.advance(Duration::from_millis(1));
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);

    let clock = ManualClock::new();
    let mut bb = Blackboard::new();
    bb.set(&Key::<u64>::new("wait"), 25).unwrap();
    let def = TreeDefinition::new(
        "Main",
        NodeDef::new("Delay")
            .with_port("delay_msec", "{wait}")
            .with_child(NodeDef::new("AlwaysSuccess")),
    );
    let mut tree = factory()
        .instantiate_tree_with(&def, |builder| {
            builder
                .with_clock(Box::new(clock.clone()))
                .with_blackboard(bb)
        })
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    clock.advance(Duration::from_millis(25));
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}

#[test]
fn repeat_and_parallel_ports_accept_blackboard_pointers() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<i32>::new("cycles"), 1).unwrap();
    let def = TreeDefinition::new(
        "Main",
        NodeDef::new("Repeat")
            .with_port("num_cycles", "{cycles}")
            .with_child(NodeDef::new("AlwaysSuccess")),
    );
    let mut tree = factory()
        .instantiate_tree_with(&def, |builder| builder.with_blackboard(bb))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);

    let mut bb = Blackboard::new();
    bb.set(&Key::<i32>::new("need"), 2).unwrap();
    bb.set(&Key::<i32>::new("allow_fail"), 1).unwrap();
    let def = TreeDefinition::new(
        "Main",
        NodeDef::new("Parallel")
            .with_port("success_count", "{need}")
            .with_port("failure_count", "{allow_fail}")
            .with_child(NodeDef::new("AlwaysSuccess"))
            .with_child(NodeDef::new("AlwaysSuccess")),
    );
    let mut tree = factory()
        .instantiate_tree_with(&def, |builder| builder.with_blackboard(bb))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}

#[test]
fn run_once_then_skip_accepts_blackboard_pointer() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<bool>::new("skip"), false).unwrap();
    let def = TreeDefinition::new(
        "Main",
        NodeDef::new("RunOnce")
            .with_port("then_skip", "{skip}")
            .with_child(NodeDef::new("AlwaysFailure")),
    );
    let mut tree = factory()
        .instantiate_tree_with(&def, |builder| builder.with_blackboard(bb))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
}

#[test]
fn timeout_and_retry_ports_accept_blackboard_pointers() {
    let clock = ManualClock::new();
    let mut bb = Blackboard::new();
    bb.set(&Key::<u64>::new("limit"), 10).unwrap();
    let def = TreeDefinition::new(
        "Main",
        NodeDef::new("Timeout")
            .with_port("msec", "{limit}")
            .with_child(NodeDef::new("Sleep").with_port("msec", "1000")),
    );
    let mut tree = factory()
        .instantiate_tree_with(&def, |builder| {
            builder
                .with_clock(Box::new(clock.clone()))
                .with_blackboard(bb)
        })
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    clock.advance(Duration::from_millis(10));
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);

    let mut bb = Blackboard::new();
    bb.set(&Key::<i32>::new("attempts"), 2).unwrap();
    let def = TreeDefinition::new(
        "Main",
        NodeDef::new("RetryUntilSuccessful")
            .with_port("num_attempts", "{attempts}")
            .with_child(NodeDef::new("AlwaysFailure")),
    );
    let mut tree = factory()
        .instantiate_tree_with(&def, |builder| builder.with_blackboard(bb))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);

    let mut bb = Blackboard::new();
    bb.set(&Key::<i32>::new("max"), 1).unwrap();
    let def = TreeDefinition::new(
        "Main",
        NodeDef::new("ParallelAll")
            .with_port("max_failures", "{max}")
            .with_child(NodeDef::new("AlwaysSuccess"))
            .with_child(NodeDef::new("AlwaysFailure")),
    );
    let mut tree = factory()
        .instantiate_tree_with(&def, |builder| builder.with_blackboard(bb))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
}

#[test]
fn loop_if_empty_and_finally_timeout_accept_blackboard_pointers() {
    let mut bb = Blackboard::new();
    bb.set(&Key::<String>::new("empty_status"), "FAILURE".to_string())
        .unwrap();
    let def = TreeDefinition::new(
        "Main",
        NodeDef::new("LoopInt")
            .with_port("queue", "")
            .with_port("if_empty", "{empty_status}")
            .with_port("value", "{out}")
            .with_child(NodeDef::new("AlwaysSuccess")),
    );
    let mut tree = factory()
        .instantiate_tree_with(&def, |builder| builder.with_blackboard(bb))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    tree.set_blackboard(&Key::<String>::new("empty_status"), "SUCCESS".to_string())
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);

    let mut bb = Blackboard::new();
    bb.set(&Key::<u64>::new("timeout"), 5).unwrap();
    let def = TreeDefinition::new(
        "Main",
        NodeDef::new("Finally")
            .with_port("halt_timeout_msec", "{timeout}")
            .with_child(NodeDef::new("AlwaysSuccess"))
            .with_child(NodeDef::new("AlwaysSuccess")),
    );
    let mut tree = factory()
        .instantiate_tree_with(&def, |builder| builder.with_blackboard(bb))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}
