use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use playact2::{
    AlwaysSuccess, Guard, GuardOutcome, Hook, Node, NodeContext, NodeError, NodeId, NodeKind,
    NodeState, Status, TreeBuilder, node, seq,
};

struct CallbackGuard(
    Box<dyn FnMut(&mut dyn NodeContext) -> Result<GuardOutcome, NodeError> + Send>,
);

impl Guard for CallbackGuard {
    fn check(&mut self, ctx: &mut dyn NodeContext) -> Result<GuardOutcome, NodeError> {
        (self.0)(ctx)
    }
}

struct LogHook {
    log: Arc<Mutex<Vec<String>>>,
}

impl Hook for LogHook {
    fn before_tick(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.log.lock().unwrap().push("before".into());
        Ok(())
    }

    fn after_tick(&mut self, _ctx: &mut dyn NodeContext, status: Status) -> Result<(), NodeError> {
        self.log.lock().unwrap().push(format!("after:{status:?}"));
        Ok(())
    }

    fn after_halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.log.lock().unwrap().push("after_halt".into());
        Ok(())
    }
}

struct RunningNode;

impl Node for RunningNode {
    fn tick(&mut self, _ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        Ok(Status::Running)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

#[test]
fn runtime_guards_can_be_added_and_cleared() {
    let mut tree = TreeBuilder::new()
        .build(node(AlwaysSuccess::new()).named("leaf"))
        .unwrap();
    let root = tree.root_id();
    let checks = Arc::new(AtomicUsize::new(0));
    let checks_for_guard = Arc::clone(&checks);
    tree.add_guard(
        root,
        Box::new(CallbackGuard(Box::new(move |_| {
            checks_for_guard.fetch_add(1, Ordering::SeqCst);
            Ok(GuardOutcome::Skip)
        }))),
    )
    .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Skipped);
    assert_eq!(checks.load(Ordering::SeqCst), 1);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Skipped);
    assert_eq!(checks.load(Ordering::SeqCst), 2);

    tree.clear_guards(root).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(checks.load(Ordering::SeqCst), 2);

    let log = Arc::new(Mutex::new(Vec::new()));
    let missing = NodeId::new(99);
    let err = match tree.add_guard(
        missing,
        Box::new(CallbackGuard(Box::new(|_| Ok(GuardOutcome::Continue)))),
    ) {
        Ok(()) => panic!("expected invalid node id error"),
        Err(err) => err,
    };
    assert!(err.to_string().contains("99"), "{err}");
    assert!(tree.clear_guards(missing).is_err());
    assert!(tree.add_hook(missing, Box::new(LogHook { log })).is_err());
    assert!(tree.clear_hooks(missing).is_err());
}

#[test]
fn runtime_hooks_target_nodes_and_run_around_ticks_and_halt() {
    let log = Arc::new(Mutex::new(Vec::new()));
    let mut tree = TreeBuilder::new()
        .build(seq().child(node(AlwaysSuccess::new()).named("leaf")))
        .unwrap();
    let leaf = tree.node_id("Sequence/leaf").unwrap();
    tree.add_hook(
        leaf,
        Box::new(LogHook {
            log: Arc::clone(&log),
        }),
    )
    .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(*log.lock().unwrap(), vec!["before", "after:Success"]);

    tree.clear_hooks(leaf).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(*log.lock().unwrap(), vec!["before", "after:Success"]);

    let halt_log = Arc::new(Mutex::new(Vec::new()));
    let mut tree = TreeBuilder::new().build(node(RunningNode)).unwrap();
    tree.add_hook(
        tree.root_id(),
        Box::new(LogHook {
            log: Arc::clone(&halt_log),
        }),
    )
    .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    tree.halt().unwrap();
    assert_eq!(
        *halt_log.lock().unwrap(),
        vec!["before", "after:Running", "after_halt"]
    );
}
