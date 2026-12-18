use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use playact2::{
    Blackboard, Error, Factory, Key, Node, NodeContext, NodeDef, NodeError, NodeKind,
    NodeManifestInfo, NodeState, Status, Tree, TreeBuilder,
};
use playact2_script::ScriptConditionCompiler;

struct TestNode {
    states: Mutex<VecDeque<Status>>,
    last: Status,
    ticks: Arc<AtomicUsize>,
    halts: Arc<AtomicUsize>,
}

impl Node for TestNode {
    fn tick(&mut self, _ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        self.ticks.fetch_add(1, Ordering::SeqCst);
        Ok(self.states.lock().unwrap().pop_front().unwrap_or(self.last))
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.halts.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

fn factory() -> Factory {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    factory.set_condition_compiler(Arc::new(ScriptConditionCompiler));
    factory
}

fn register_scripted(
    factory: &mut Factory,
    name: &'static str,
    statuses: &[Status],
) -> (Arc<AtomicUsize>, Arc<AtomicUsize>) {
    let states: Vec<Status> = statuses.to_vec();
    let last = *statuses.last().unwrap_or(&Status::Success);
    let ticks = Arc::new(AtomicUsize::new(0));
    let halts = Arc::new(AtomicUsize::new(0));
    let node_ticks = Arc::clone(&ticks);
    let node_halts = Arc::clone(&halts);
    let manifest = NodeManifestInfo::new(name, NodeKind::Action, &[]);
    factory
        .register_builder(manifest, move || {
            Ok(Box::new(TestNode {
                states: Mutex::new(states.iter().copied().collect()),
                last,
                ticks: Arc::clone(&node_ticks),
                halts: Arc::clone(&node_halts),
            }))
        })
        .unwrap();
    (ticks, halts)
}

fn build_tree(factory: &Factory, def: &NodeDef, bb: Blackboard) -> Tree {
    let builder = match factory.build_definition(def) {
        Ok(builder) => builder,
        Err(err) => panic!("build_definition failed: {err}"),
    };
    TreeBuilder::new()
        .with_blackboard(bb)
        .build(builder)
        .unwrap()
}

#[test]
fn failure_if_short_circuits_and_runs_on_failure_and_post_scripts() {
    let factory = factory();
    let mut bb = Blackboard::new();
    bb.set(&Key::<i32>::new("x"), 1).unwrap();
    bb.set(&Key::<i32>::new("count"), 0).unwrap();
    let def = NodeDef::new("AlwaysSuccess")
        .with_port("_failureIf", "x == 1")
        .with_port("_onSuccess", "let ok_flag = 1")
        .with_port("_onFailure", "let res = \"failed\"")
        .with_port("_post", "count += 1");
    let mut tree = build_tree(&factory, &def, bb);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert_eq!(
        tree.blackboard().get(&Key::<String>::new("res")).unwrap(),
        Some("failed".into())
    );
    assert_eq!(
        tree.blackboard().get(&Key::<i32>::new("count")).unwrap(),
        Some(1)
    );
    assert!(!tree.blackboard().contains("ok_flag"));
}

#[test]
fn success_if_short_circuits_success_and_runs_on_success_and_post_scripts() {
    let factory = factory();
    let mut bb = Blackboard::new();
    bb.set(&Key::<i32>::new("count"), 0).unwrap();
    let def = NodeDef::new("AlwaysFailure")
        .with_port("_successIf", "true")
        .with_port("_onSuccess", "let res = \"ok\"; count += 1")
        .with_port("_onFailure", "let res = \"bad\"")
        .with_port("_post", "res += \"!\"");
    let mut tree = build_tree(&factory, &def, bb);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard().get(&Key::<String>::new("res")).unwrap(),
        Some("ok!".into())
    );
    assert_eq!(
        tree.blackboard().get(&Key::<i32>::new("count")).unwrap(),
        Some(1)
    );
}

#[test]
fn skip_if_and_only_if_skip_without_running_post_hooks() {
    let factory = factory();
    let mut bb = Blackboard::new();
    bb.set(&Key::<i32>::new("count"), 0).unwrap();
    let def = NodeDef::new("AlwaysSuccess")
        .with_port("_skipIf", "true")
        .with_port("_onSuccess", "let done = 1")
        .with_port("_post", "count += 1");
    let mut tree = build_tree(&factory, &def, bb);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Skipped);
    assert_eq!(
        tree.blackboard().get(&Key::<i32>::new("count")).unwrap(),
        Some(0)
    );
    assert!(!tree.blackboard().contains("done"));

    let mut bb = Blackboard::new();
    bb.set(&Key::<i32>::new("count"), 0).unwrap();
    let def = NodeDef::new("AlwaysSuccess")
        .with_port("_onlyIf", "false")
        .with_port("_post", "count += 1");
    let mut tree = build_tree(&factory, &def, bb);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Skipped);
    assert_eq!(
        tree.blackboard().get(&Key::<i32>::new("count")).unwrap(),
        Some(0)
    );

    let mut bb = Blackboard::new();
    bb.set(&Key::<i32>::new("count"), 0).unwrap();
    let def = NodeDef::new("AlwaysSuccess")
        .with_port("_onlyIf", "true")
        .with_port("_skipIf", "false")
        .with_port("_post", "count += 1");
    let mut tree = build_tree(&factory, &def, bb);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard().get(&Key::<i32>::new("count")).unwrap(),
        Some(1)
    );
}

#[test]
fn preconditions_follow_canonical_evaluation_order() {
    let factory = factory();
    let def = NodeDef::new("AlwaysSuccess")
        .with_port("_skipIf", "true")
        .with_port("_failureIf", "true");
    let mut tree = build_tree(&factory, &def, Blackboard::new());
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);

    let def = NodeDef::new("AlwaysSuccess")
        .with_port("_skipIf", "true")
        .with_port("_successIf", "true");
    let mut tree = build_tree(&factory, &def, Blackboard::new());
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);

    let def = NodeDef::new("AlwaysSuccess")
        .with_port("_onlyIf", "false")
        .with_port("_while", "true");
    let mut tree = build_tree(&factory, &def, Blackboard::new());
    assert_eq!(tree.tick_once().unwrap(), NodeState::Skipped);
}

#[test]
fn on_start_runs_only_on_activation_and_not_while_running() {
    let mut factory = factory();
    let (ticks, _) = register_scripted(
        &mut factory,
        "RunThenSuccess",
        &[Status::Running, Status::Success],
    );
    let mut bb = Blackboard::new();
    bb.set(&Key::<i32>::new("starts"), 0).unwrap();
    let def = NodeDef::new("RunThenSuccess").with_port("_onStart", "starts += 1");
    let mut tree = build_tree(&factory, &def, bb);

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(
        tree.blackboard().get(&Key::<i32>::new("starts")).unwrap(),
        Some(1)
    );
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard().get(&Key::<i32>::new("starts")).unwrap(),
        Some(1)
    );
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(
        tree.blackboard().get(&Key::<i32>::new("starts")).unwrap(),
        Some(2)
    );
    assert_eq!(ticks.load(Ordering::SeqCst), 3);
}

#[test]
fn on_start_does_not_run_when_earlier_precondition_short_circuits() {
    let factory = factory();
    let def = NodeDef::new("AlwaysSuccess")
        .with_port("_onStart", "let x = 1")
        .with_port("_failureIf", "true");
    let mut tree = build_tree(&factory, &def, Blackboard::new());
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert!(!tree.blackboard().contains("x"));
}

#[test]
fn activation_only_precondition_is_not_reevaluated_while_running() {
    let mut factory = factory();
    let (ticks, _) = register_scripted(
        &mut factory,
        "RunThenSuccess",
        &[Status::Running, Status::Success],
    );
    let mut bb = Blackboard::new();
    bb.set(&Key::<i32>::new("stop"), 0).unwrap();
    let def = NodeDef::new("RunThenSuccess").with_port("_failureIf", "stop == 1");
    let mut tree = build_tree(&factory, &def, bb);

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    tree.blackboard_mut()
        .set(&Key::<i32>::new("stop"), 1)
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(ticks.load(Ordering::SeqCst), 2);
}

#[test]
fn while_precondition_halts_running_node_and_runs_on_halted() {
    let mut factory = factory();
    let (ticks, halts) = register_scripted(&mut factory, "RunForever", &[Status::Running]);
    let mut bb = Blackboard::new();
    bb.set(&Key::<i32>::new("allow"), 1).unwrap();
    bb.set(&Key::<bool>::new("halted"), false).unwrap();
    bb.set(&Key::<i32>::new("post_count"), 0).unwrap();
    let def = NodeDef::new("RunForever")
        .with_port("_while", "allow == 1")
        .with_port("_onHalted", "halted = true")
        .with_port("_post", "post_count += 1");
    let mut tree = build_tree(&factory, &def, bb);

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(ticks.load(Ordering::SeqCst), 1);
    assert_eq!(halts.load(Ordering::SeqCst), 0);

    tree.blackboard_mut()
        .set(&Key::<i32>::new("allow"), 0)
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Skipped);
    assert_eq!(ticks.load(Ordering::SeqCst), 1);
    assert_eq!(halts.load(Ordering::SeqCst), 1);
    assert_eq!(
        tree.blackboard().get(&Key::<bool>::new("halted")).unwrap(),
        Some(true)
    );
    assert_eq!(
        tree.blackboard()
            .get(&Key::<i32>::new("post_count"))
            .unwrap(),
        Some(0)
    );
}

#[test]
fn while_false_when_idle_skips_without_running_on_halted() {
    let factory = factory();
    let mut bb = Blackboard::new();
    bb.set(&Key::<bool>::new("halted"), false).unwrap();
    let def = NodeDef::new("AlwaysSuccess")
        .with_port("_while", "false")
        .with_port("_onHalted", "halted = true");
    let mut tree = build_tree(&factory, &def, bb);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Skipped);
    assert_eq!(
        tree.blackboard().get(&Key::<bool>::new("halted")).unwrap(),
        Some(false)
    );
}

#[test]
fn post_script_does_not_run_on_halt_but_on_halted_does() {
    let mut factory = factory();
    register_scripted(&mut factory, "RunForever", &[Status::Running]);
    let mut bb = Blackboard::new();
    bb.set(&Key::<i32>::new("post_count"), 0).unwrap();
    bb.set(&Key::<i32>::new("halt_count"), 0).unwrap();
    let def = NodeDef::new("RunForever")
        .with_port("_post", "post_count += 1")
        .with_port("_onHalted", "halt_count += 1");
    let mut tree = build_tree(&factory, &def, bb);

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    tree.halt().unwrap();
    assert_eq!(
        tree.blackboard()
            .get(&Key::<i32>::new("halt_count"))
            .unwrap(),
        Some(1)
    );
    assert_eq!(
        tree.blackboard()
            .get(&Key::<i32>::new("post_count"))
            .unwrap(),
        Some(0)
    );
}

#[test]
fn condition_parse_errors_and_eval_errors_are_reported() {
    let factory = factory();
    let bad_parse = NodeDef::new("AlwaysSuccess").with_port("_failureIf", "let x =");
    let err = match factory.build_definition(&bad_parse) {
        Ok(_) => panic!("expected parse error"),
        Err(err) => err,
    };
    assert!(err.to_string().contains("_failureIf"), "{err}");

    let eval_error = NodeDef::new("AlwaysSuccess").with_port("_failureIf", "missing == 1");
    let mut tree = build_tree(&factory, &eval_error, Blackboard::new());
    let err = tree.tick_once().unwrap_err();
    assert!(err.to_string().contains("script error"), "{err}");

    let hook_parse = NodeDef::new("AlwaysSuccess").with_port("_onSuccess", "let x =");
    let err = match factory.build_definition(&hook_parse) {
        Ok(_) => panic!("expected parse error"),
        Err(err) => err,
    };
    assert!(err.to_string().contains("_onSuccess"), "{err}");

    let hook_eval = NodeDef::new("AlwaysSuccess").with_port("_post", "missing += 1");
    let mut tree = build_tree(&factory, &hook_eval, Blackboard::new());
    let err = tree.tick_once().unwrap_err();
    assert!(err.to_string().contains("script error"), "{err}");
}

#[test]
fn script_compiler_is_a_core_error_for_invalid_scripts() {
    let factory = factory();
    let def = NodeDef::new("AlwaysSuccess").with_port("_while", "((");
    let err = match factory.build_definition(&def) {
        Ok(_) => panic!("expected parse error"),
        Err(err) => err,
    };
    assert!(matches!(err, Error::Port(_)), "got {err:?}");
    assert!(err.to_string().contains("_while"), "{err}");
}
