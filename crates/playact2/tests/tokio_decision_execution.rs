#[path = "../examples/tokio_decision_execution.rs"]
#[allow(dead_code)]
mod example;

use std::time::Duration;

use playact2::*;

fn initial_blackboard() -> Blackboard {
    let mut bb = Blackboard::new();
    bb.set(&Key::<bool>::new("loaded"), false).unwrap();
    bb.set(&Key::<bool>::new("abort"), false).unwrap();
    bb.set(&Key::<u32>::new("progress"), 0).unwrap();
    bb.set(&Key::<String>::new("result"), String::new())
        .unwrap();
    bb
}

fn progress(tree: &Tree) -> u32 {
    tree.blackboard()
        .get(&Key::<u32>::new("progress"))
        .unwrap()
        .unwrap_or(0)
}

fn result(tree: &Tree) -> String {
    tree.blackboard()
        .get(&Key::<String>::new("result"))
        .unwrap()
        .unwrap_or_default()
}

async fn advance_step() {
    tokio::time::advance(Duration::from_millis(80)).await;
    tokio::task::yield_now().await;
}

#[test]
fn tokio_decision_execution_cancels_old_activation_and_completes_new_one() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()
        .unwrap();
    let handle = runtime.handle().clone();

    runtime.block_on(async move {
        let mut tree = TreeBuilder::new()
            .with_blackboard(initial_blackboard())
            .build(example::decision_tree(handle))
            .unwrap();

        assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
        assert_eq!(progress(&tree), 0);
        tokio::task::yield_now().await;

        advance_step().await;
        assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
        assert_eq!(progress(&tree), 20);

        advance_step().await;
        assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
        assert_eq!(progress(&tree), 40);

        tree.blackboard_mut()
            .set(&Key::<bool>::new("abort"), true)
            .unwrap();
        assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
        assert_eq!(result(&tree), "aborted");
        assert_eq!(progress(&tree), 0);

        tokio::time::advance(Duration::from_millis(500)).await;
        tokio::task::yield_now().await;
        assert_eq!(progress(&tree), 0);
        assert_eq!(result(&tree), "aborted");

        tree.blackboard_mut()
            .set(&Key::<bool>::new("abort"), false)
            .unwrap();
        assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
        assert_eq!(progress(&tree), 0);
        tokio::task::yield_now().await;

        for expected in [20, 40, 60, 80] {
            advance_step().await;
            assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
            assert_eq!(progress(&tree), expected);
        }

        advance_step().await;
        assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
        assert_eq!(progress(&tree), 100);
        assert_eq!(result(&tree), "downloaded (100%)");
    });
}
