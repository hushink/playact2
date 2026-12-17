use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use playact2::*;

#[test]
fn manual_executor_runs_tasks_on_demand_and_tracks_finished() {
    let executor = ManualExecutor::new();
    let log = Arc::new(Mutex::new(Vec::<&'static str>::new()));

    let log_one = Arc::clone(&log);
    let first = executor
        .spawn(Box::new(move |token| {
            log_one.lock().unwrap().push("first");
            assert!(!token.is_cancelled());
        }))
        .unwrap();
    let log_two = Arc::clone(&log);
    let second = executor
        .spawn(Box::new(move |token| {
            log_two.lock().unwrap().push("second");
            assert!(token.is_cancelled());
        }))
        .unwrap();
    second.cancel();

    assert_eq!(executor.pending(), 2);
    assert!(!first.is_finished());
    assert!(!second.is_finished());

    assert!(executor.run_next());
    assert!(first.is_finished());
    assert!(!second.is_finished());
    assert_eq!(*log.lock().unwrap(), vec!["first"]);

    assert_eq!(executor.run_all(), 1);
    assert_eq!(executor.pending(), 0);
    assert!(second.is_finished());
    assert!(!executor.run_next());
    assert_eq!(*log.lock().unwrap(), vec!["first", "second"]);
}

struct ExecutorAsyncNode {
    done: Arc<AtomicBool>,
}

impl AsyncActionNode for ExecutorAsyncNode {
    fn start(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.done.store(false, Ordering::SeqCst);
        let done = Arc::clone(&self.done);
        ctx.executor()
            .spawn(Box::new(move |token| {
                if !token.is_cancelled() {
                    done.store(true, Ordering::SeqCst);
                }
            }))
            .map(|_| ())
    }

    fn poll(&mut self, _ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        if self.done.load(Ordering::SeqCst) {
            Ok(Status::Success)
        } else {
            Ok(Status::Running)
        }
    }

    fn cancel(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.done.store(false, Ordering::SeqCst);
        Ok(())
    }
}

#[test]
fn manual_executor_drives_async_node_adapter_deterministically() {
    let executor = ManualExecutor::new();
    let done = Arc::new(AtomicBool::new(false));
    let mut tree = TreeBuilder::new()
        .with_executor(Box::new(executor.clone()))
        .build(node(AsyncNodeAdapter::new(ExecutorAsyncNode {
            done: Arc::clone(&done),
        })))
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(executor.pending(), 1);
    assert!(!done.load(Ordering::SeqCst));

    assert!(executor.run_next());
    assert!(done.load(Ordering::SeqCst));
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
}
