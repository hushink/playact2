use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use playact2::{
    ConditionCompiler, Error, Factory, Guard, GuardOutcome, GuardScope, Hook, LoaderError, Node,
    NodeContext, NodeDef, NodeError, NodeKind, NodeState, PostconditionKind, PreconditionKind,
    Status, TreeBuilder, node,
};

struct ScopedGuard {
    scope: GuardScope,
    outcome: GuardOutcome,
    checks: Arc<AtomicUsize>,
}

impl Guard for ScopedGuard {
    fn check(&mut self, _ctx: &mut dyn NodeContext) -> Result<GuardOutcome, NodeError> {
        self.checks.fetch_add(1, Ordering::SeqCst);
        Ok(self.outcome)
    }

    fn scope(&self) -> GuardScope {
        self.scope
    }
}

struct RecordingHook {
    before: Arc<AtomicUsize>,
    after: Arc<Mutex<Vec<Status>>>,
    after_halt: Arc<AtomicUsize>,
}

impl Hook for RecordingHook {
    fn before_tick(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.before.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    fn after_tick(&mut self, _ctx: &mut dyn NodeContext, status: Status) -> Result<(), NodeError> {
        self.after.lock().unwrap().push(status);
        Ok(())
    }

    fn after_halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.after_halt.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

struct StatusNode {
    statuses: VecDeque<Status>,
    last: Status,
    ticks: Arc<AtomicUsize>,
}

impl StatusNode {
    fn new(states: &[Status]) -> (Self, Arc<AtomicUsize>) {
        let ticks = Arc::new(AtomicUsize::new(0));
        (
            Self {
                statuses: states.iter().copied().collect(),
                last: *states.last().unwrap_or(&Status::Success),
                ticks: Arc::clone(&ticks),
            },
            ticks,
        )
    }
}

impl Node for StatusNode {
    fn tick(&mut self, _ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        self.ticks.fetch_add(1, Ordering::SeqCst);
        Ok(self.statuses.pop_front().unwrap_or(self.last))
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

#[test]
fn condition_kind_attribute_names_cover_all_reserved_scripts() {
    assert_eq!(
        PreconditionKind::ALL.map(PreconditionKind::attribute_name),
        [
            "_failureIf",
            "_successIf",
            "_skipIf",
            "_while",
            "_onlyIf",
            "_onStart",
        ]
    );
    assert_eq!(
        PostconditionKind::ALL.map(PostconditionKind::attribute_name),
        ["_onSuccess", "_onFailure", "_onHalted", "_post"]
    );
    assert_eq!(
        PreconditionKind::from_attribute_name("_while"),
        Some(PreconditionKind::While)
    );
    assert_eq!(
        PostconditionKind::from_attribute_name("_onHalted"),
        Some(PostconditionKind::OnHalted)
    );
    assert!(PreconditionKind::from_attribute_name("_bogus").is_none());
    assert!(PostconditionKind::from_attribute_name("_onStart").is_none());
}

#[test]
fn activation_only_guard_skips_while_running_and_default_scope_is_always() {
    struct DefaultGuard;
    impl Guard for DefaultGuard {
        fn check(&mut self, _ctx: &mut dyn NodeContext) -> Result<GuardOutcome, NodeError> {
            Ok(GuardOutcome::Continue)
        }
    }
    assert_eq!(DefaultGuard.scope(), GuardScope::Always);

    let (leaf, _) = StatusNode::new(&[Status::Running, Status::Success, Status::Success]);
    let checks = Arc::new(AtomicUsize::new(0));
    let mut tree = TreeBuilder::new()
        .build(node(leaf).with_guard(Box::new(ScopedGuard {
            scope: GuardScope::ActivationOnly,
            outcome: GuardOutcome::Continue,
            checks: Arc::clone(&checks),
        })))
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(checks.load(Ordering::SeqCst), 1);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(checks.load(Ordering::SeqCst), 1);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(checks.load(Ordering::SeqCst), 2);
}

#[test]
fn always_guard_runs_every_tick_including_while_running() {
    let (leaf, _) = StatusNode::new(&[Status::Running, Status::Running, Status::Success]);
    let checks = Arc::new(AtomicUsize::new(0));
    let mut tree = TreeBuilder::new()
        .build(node(leaf).with_guard(Box::new(ScopedGuard {
            scope: GuardScope::Always,
            outcome: GuardOutcome::Continue,
            checks: Arc::clone(&checks),
        })))
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(checks.load(Ordering::SeqCst), 3);
}

#[test]
fn guard_short_circuit_runs_after_tick_hooks_only_for_completed_outcomes() {
    for (outcome, expected_state, expected_status) in [
        (
            GuardOutcome::Success,
            NodeState::Success,
            Some(Status::Success),
        ),
        (
            GuardOutcome::Failure,
            NodeState::Failure,
            Some(Status::Failure),
        ),
        (GuardOutcome::Skip, NodeState::Skipped, None),
    ] {
        let (leaf, ticks) = StatusNode::new(&[Status::Running]);
        let before = Arc::new(AtomicUsize::new(0));
        let after = Arc::new(Mutex::new(Vec::new()));
        let after_halt = Arc::new(AtomicUsize::new(0));
        let mut tree = TreeBuilder::new()
            .build(
                node(leaf)
                    .with_guard(Box::new(ScopedGuard {
                        scope: GuardScope::Always,
                        outcome,
                        checks: Arc::new(AtomicUsize::new(0)),
                    }))
                    .with_hook(Box::new(RecordingHook {
                        before: Arc::clone(&before),
                        after: Arc::clone(&after),
                        after_halt: Arc::clone(&after_halt),
                    })),
            )
            .unwrap();

        assert_eq!(tree.tick_once().unwrap(), expected_state);
        assert_eq!(ticks.load(Ordering::SeqCst), 0);
        assert_eq!(before.load(Ordering::SeqCst), 0);
        assert_eq!(after_halt.load(Ordering::SeqCst), 0);
        assert_eq!(
            *after.lock().unwrap(),
            expected_status.into_iter().collect::<Vec<_>>()
        );
    }
}

struct LogGuard {
    label: String,
    log: Arc<Mutex<Vec<String>>>,
}

impl Guard for LogGuard {
    fn check(&mut self, _ctx: &mut dyn NodeContext) -> Result<GuardOutcome, NodeError> {
        self.log.lock().unwrap().push(self.label.clone());
        Ok(GuardOutcome::Continue)
    }
}

struct LogHook {
    label: String,
    log: Arc<Mutex<Vec<String>>>,
}

impl Hook for LogHook {
    fn after_tick(&mut self, _ctx: &mut dyn NodeContext, _status: Status) -> Result<(), NodeError> {
        self.log
            .lock()
            .unwrap()
            .push(format!("after:{}", self.label));
        Ok(())
    }

    fn after_halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.log
            .lock()
            .unwrap()
            .push(format!("halt:{}", self.label));
        Ok(())
    }
}

struct StubCompiler {
    pre_calls: Arc<Mutex<Vec<String>>>,
    post_calls: Arc<Mutex<Vec<String>>>,
    eval_log: Arc<Mutex<Vec<String>>>,
    fail_on_script: Option<&'static str>,
}

impl ConditionCompiler for StubCompiler {
    fn compile_precondition(
        &self,
        kind: PreconditionKind,
        script: &str,
    ) -> Result<Box<dyn Guard>, Error> {
        self.pre_calls
            .lock()
            .unwrap()
            .push(format!("{}={script}", kind.attribute_name()));
        if self.fail_on_script == Some(script) {
            return Err(Error::Loader(LoaderError::new("compile boom")));
        }
        Ok(Box::new(LogGuard {
            label: format!("pre:{}", kind.attribute_name()),
            log: Arc::clone(&self.eval_log),
        }))
    }

    fn compile_postcondition(
        &self,
        kind: PostconditionKind,
        script: &str,
    ) -> Result<Box<dyn Hook>, Error> {
        self.post_calls
            .lock()
            .unwrap()
            .push(format!("{}={script}", kind.attribute_name()));
        Ok(Box::new(LogHook {
            label: format!("post:{}", kind.attribute_name()),
            log: Arc::clone(&self.eval_log),
        }))
    }
}

#[test]
fn factory_compiles_condition_ports_in_canonical_order_and_extracts_them() {
    let pre_calls = Arc::new(Mutex::new(Vec::new()));
    let post_calls = Arc::new(Mutex::new(Vec::new()));
    let eval_log = Arc::new(Mutex::new(Vec::new()));
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    factory.set_condition_compiler(Arc::new(StubCompiler {
        pre_calls: Arc::clone(&pre_calls),
        post_calls: Arc::clone(&post_calls),
        eval_log: Arc::clone(&eval_log),
        fail_on_script: None,
    }));

    let def = NodeDef::new("AlwaysSuccess")
        .with_port("_onStart", "s")
        .with_port("_onlyIf", "o")
        .with_port("_failureIf", "f")
        .with_port("_post", "p")
        .with_port("_onHalted", "h")
        .with_port("_onSuccess", "ok")
        .with_port("_onFailure", "bad");
    let builder = match factory.build_definition(&def) {
        Ok(builder) => builder,
        Err(err) => panic!("build_definition failed: {err}"),
    };
    let mut tree = TreeBuilder::new().build(builder).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);

    assert_eq!(
        *pre_calls.lock().unwrap(),
        vec!["_failureIf=f", "_onlyIf=o", "_onStart=s"]
    );
    assert_eq!(
        *post_calls.lock().unwrap(),
        vec!["_onSuccess=ok", "_onFailure=bad", "_onHalted=h", "_post=p"]
    );
    assert_eq!(
        *eval_log.lock().unwrap(),
        vec![
            "pre:_failureIf",
            "pre:_onlyIf",
            "pre:_onStart",
            "after:post:_onSuccess",
            "after:post:_onFailure",
            "after:post:_onHalted",
            "after:post:_post",
        ]
    );
}

#[test]
fn factory_requires_condition_compiler_and_propagates_compile_errors() {
    fn build_err(factory: &Factory, def: &NodeDef) -> Error {
        match factory.build_definition(def) {
            Ok(_) => panic!("expected build error"),
            Err(err) => err,
        }
    }

    let def = NodeDef::new("AlwaysSuccess").with_port("_failureIf", "x");
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    let err = build_err(&factory, &def);
    assert!(err.to_string().contains("condition compiler"), "{err}");

    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    factory.set_condition_compiler(Arc::new(StubCompiler {
        pre_calls: Arc::new(Mutex::new(Vec::new())),
        post_calls: Arc::new(Mutex::new(Vec::new())),
        eval_log: Arc::new(Mutex::new(Vec::new())),
        fail_on_script: Some("bad"),
    }));
    let err = build_err(
        &factory,
        &NodeDef::new("AlwaysSuccess").with_port("_failureIf", "bad"),
    );
    assert!(err.to_string().contains("compile boom"), "{err}");

    // Ordinary unknown ports still error (reserved attributes were stripped, but normal ports still go through manifest validation).
    let err = build_err(
        &factory,
        &NodeDef::new("AlwaysSuccess")
            .with_port("_failureIf", "ok")
            .with_port("bogus", "1"),
    );
    assert!(err.to_string().contains("bogus"), "{err}");
}
