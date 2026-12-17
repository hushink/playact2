use std::sync::{Arc, Mutex};

use playact2::*;

struct SkipGuard;

impl Guard for SkipGuard {
    fn check(&mut self, _ctx: &mut dyn NodeContext) -> Result<GuardOutcome, NodeError> {
        Ok(GuardOutcome::Skip)
    }
}

struct RecordingHook {
    log: Arc<Mutex<Vec<&'static str>>>,
    label: &'static str,
}

impl Hook for RecordingHook {
    fn before_tick(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.log.lock().unwrap().push(self.label);
        Ok(())
    }
}

#[test]
fn remove_runtime_guard_and_hook_by_handle() {
    let log = Arc::new(Mutex::new(Vec::new()));
    let mut tree = TreeBuilder::new()
        .build(always_success().named("leaf"))
        .unwrap();
    let leaf = tree.node_id("leaf").unwrap();

    let guard_id = tree.add_guard_with_id(leaf, Box::new(SkipGuard)).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Skipped);
    assert!(tree.remove_guard(leaf, guard_id).unwrap());
    assert!(!tree.remove_guard(leaf, guard_id).unwrap());
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);

    let hook_id = tree
        .add_hook_with_id(
            leaf,
            Box::new(RecordingHook {
                log: Arc::clone(&log),
                label: "one",
            }),
        )
        .unwrap();
    tree.tick_once().unwrap();
    assert_eq!(*log.lock().unwrap(), vec!["one"]);
    assert!(tree.remove_hook(leaf, hook_id).unwrap());
    assert!(!tree.remove_hook(leaf, hook_id).unwrap());
    tree.tick_once().unwrap();
    assert_eq!(*log.lock().unwrap(), vec!["one"]);

    let missing = NodeId::new(99);
    assert!(
        tree.add_guard_with_id(missing, Box::new(SkipGuard))
            .is_err()
    );
    assert!(tree.remove_guard(missing, guard_id).is_err());
    assert!(
        tree.add_hook_with_id(
            missing,
            Box::new(RecordingHook {
                log: Arc::clone(&log),
                label: "missing",
            }),
        )
        .is_err()
    );
    assert!(tree.remove_hook(missing, hook_id).is_err());
}

#[test]
fn removing_runtime_hook_preserves_builder_and_other_hooks_in_order() {
    let log = Arc::new(Mutex::new(Vec::new()));
    let root = always_success()
        .named("leaf")
        .with_hook(Box::new(RecordingHook {
            log: Arc::clone(&log),
            label: "builder",
        }));
    let mut tree = TreeBuilder::new().build(root).unwrap();
    let leaf = tree.root_id();
    let hook1 = tree
        .add_hook_with_id(
            leaf,
            Box::new(RecordingHook {
                log: Arc::clone(&log),
                label: "rt1",
            }),
        )
        .unwrap();
    let _hook2 = tree
        .add_hook_with_id(
            leaf,
            Box::new(RecordingHook {
                log: Arc::clone(&log),
                label: "rt2",
            }),
        )
        .unwrap();
    tree.tick_once().unwrap();
    assert_eq!(*log.lock().unwrap(), vec!["builder", "rt1", "rt2"]);
    log.lock().unwrap().clear();

    assert!(tree.remove_hook(leaf, hook1).unwrap());
    tree.tick_once().unwrap();
    assert_eq!(*log.lock().unwrap(), vec!["builder", "rt2"]);
}
