use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use playact2::*;
use playact2_tokio::{tokio_action, tokio_task};
use tokio::runtime::Handle;

fn paused_runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()
        .unwrap()
}

async fn advance(ms: u64) {
    tokio::time::advance(Duration::from_millis(ms)).await;
    tokio::task::yield_now().await;
}

#[test]
fn tokio_task_reports_progress_on_tick_thread_and_completes() {
    let runtime = paused_runtime();
    let handle: Handle = runtime.handle().clone();

    runtime.block_on(async move {
        let adapter = tokio_task::<u32, _, _, _>(
            handle.clone(),
            move |reporter, mut cancel| async move {
                for step in 1..=3u32 {
                    tokio::select! {
                        _ = &mut cancel => return Ok(Status::Failure),
                        _ = tokio::time::sleep(Duration::from_millis(50)) => {}
                    }
                    if !reporter.report(step * 10).await {
                        return Ok(Status::Failure);
                    }
                }
                Ok(Status::Success)
            },
            |ctx, progress| {
                ctx.blackboard_mut()
                    .set(&Key::<u32>::new("progress"), progress)?;
                Ok(())
            },
        );
        let mut tree = TreeBuilder::new().build(node(adapter)).unwrap();
        assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
        tokio::task::yield_now().await;

        advance(50).await;
        assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
        assert_eq!(
            tree.blackboard().get(&Key::<u32>::new("progress")).unwrap(),
            Some(10)
        );

        advance(50).await;
        assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
        assert_eq!(
            tree.blackboard().get(&Key::<u32>::new("progress")).unwrap(),
            Some(20)
        );

        advance(50).await;
        assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
        assert_eq!(
            tree.blackboard().get(&Key::<u32>::new("progress")).unwrap(),
            Some(30)
        );
    });
}

#[test]
fn halting_cancels_task_and_prevents_stale_progress_after_reactivation() {
    let runtime = paused_runtime();
    let handle = runtime.handle().clone();

    runtime.block_on(async move {
        let adapter = tokio_task::<u32, _, _, _>(
            handle.clone(),
            move |reporter, mut cancel| async move {
                for step in 1..=5u32 {
                    tokio::select! {
                        _ = &mut cancel => return Ok(Status::Failure),
                        _ = tokio::time::sleep(Duration::from_millis(50)) => {}
                    }
                    if !reporter.report(step * 10).await {
                        return Ok(Status::Failure);
                    }
                }
                Ok(Status::Success)
            },
            |ctx, progress| {
                ctx.blackboard_mut()
                    .set(&Key::<u32>::new("progress"), progress)?;
                Ok(())
            },
        );
        let mut tree = TreeBuilder::new().build(node(adapter)).unwrap();
        assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
        tokio::task::yield_now().await;
        advance(50).await;
        assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
        assert_eq!(
            tree.blackboard().get(&Key::<u32>::new("progress")).unwrap(),
            Some(10)
        );

        tree.halt().unwrap();
        // Old activation must not deliver its pending progress messages.
        advance(200).await;
        assert_eq!(
            tree.blackboard().get(&Key::<u32>::new("progress")).unwrap(),
            Some(10)
        );

        // A fresh activation starts cleanly and completes.
        assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
        tokio::task::yield_now().await;
        assert_eq!(
            tree.blackboard().get(&Key::<u32>::new("progress")).unwrap(),
            Some(10)
        );
        for expected in [10, 20, 30, 40] {
            advance(50).await;
            assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
            assert_eq!(
                tree.blackboard().get(&Key::<u32>::new("progress")).unwrap(),
                Some(expected)
            );
        }
        advance(50).await;
        assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
        assert_eq!(
            tree.blackboard().get(&Key::<u32>::new("progress")).unwrap(),
            Some(50)
        );
    });
}

#[test]
fn tokio_action_propagates_result_and_error() {
    let runtime = paused_runtime();
    let handle = runtime.handle().clone();

    runtime.block_on(async move {
        let ok = tokio_action(handle.clone(), |mut cancel| async move {
            tokio::select! {
                _ = &mut cancel => return Ok(Status::Failure),
                _ = tokio::time::sleep(Duration::from_millis(20)) => {}
            }
            Ok(Status::Success)
        });
        let mut tree = TreeBuilder::new().build(node(ok)).unwrap();
        assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
        tokio::task::yield_now().await;
        advance(20).await;
        assert_eq!(tree.tick_once().unwrap(), NodeState::Success);

        let failing = tokio_action(handle, |_cancel| async move {
            Err(NodeError::new("task failed"))
        });
        let mut tree = TreeBuilder::new().build(node(failing)).unwrap();
        assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
        tokio::task::yield_now().await;
        let err = tree.tick_once().unwrap_err();
        assert!(err.to_string().contains("task failed"), "{err}");
    });
}

#[test]
fn dropping_node_aborts_active_tokio_task() {
    let runtime = paused_runtime();
    let handle = runtime.handle().clone();
    let cancelled = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&cancelled);

    runtime.block_on(async move {
        let adapter = tokio_action(handle, move |_cancel| {
            let flag = Arc::clone(&flag);
            async move {
                struct Mark(Arc<AtomicBool>);
                impl Drop for Mark {
                    fn drop(&mut self) {
                        self.0.store(true, Ordering::SeqCst);
                    }
                }
                let _mark = Mark(flag);
                tokio::time::sleep(Duration::from_secs(3600)).await;
                Ok(Status::Success)
            }
        });
        let mut tree = TreeBuilder::new().build(node(adapter)).unwrap();
        assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
        tokio::task::yield_now().await;
        drop(tree);
        tokio::task::yield_now().await;
        assert!(cancelled.load(Ordering::SeqCst));
    });
}
