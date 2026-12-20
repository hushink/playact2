//! A minimal non-blocking tick loop with decision/execution separation.
//!
//! - Execution layer: a background worker thread simulates a 400 ms download and publishes progress via atomics.
//! - Bridge layer: `async_action_fn` starts the background task on `ThreadExecutor` and polls it without blocking the tree.
//! - Decision layer: behavior-tree conditions read the blackboard to choose cache reuse vs background fetch,
//!   and apply the result only after execution completes.
//!
//! Run: `cargo run -p playact2 --example simple_async_decision`

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use playact2::*;

fn main() -> Result<(), Error> {
    let progress = Arc::new(AtomicU32::new(0));
    let done = Arc::new(AtomicBool::new(false));

    let start_progress = Arc::clone(&progress);
    let start_done = Arc::clone(&done);
    let start = move |ctx: &mut dyn NodeContext| -> Result<(), NodeError> {
        start_progress.store(0, Ordering::SeqCst);
        start_done.store(false, Ordering::SeqCst);
        let progress = Arc::clone(&start_progress);
        let done = Arc::clone(&start_done);
        let _task = ctx.executor().spawn(Box::new(move |_cancel| {
            for step in 1..=5 {
                std::thread::sleep(Duration::from_millis(80));
                progress.store(step * 20, Ordering::SeqCst);
            }
            done.store(true, Ordering::SeqCst);
        }))?;
        Ok(())
    };

    let poll_progress = Arc::clone(&progress);
    let poll_done = Arc::clone(&done);
    let poll = move |ctx: &mut dyn NodeContext| -> Result<Status, NodeError> {
        let pct = poll_progress.load(Ordering::SeqCst);
        ctx.blackboard_mut()
            .set(&Key::<u32>::new("progress"), pct)?;
        if poll_done.load(Ordering::SeqCst) {
            ctx.blackboard_mut()
                .set(&Key::<bool>::new("loaded"), true)?;
            Ok(Status::Success)
        } else {
            Ok(Status::Running)
        }
    };
    let fetch = async_action_fn(start, poll, |_ctx| Ok(()));

    let root = fallback()
        .named("decide_source")
        .child(
            seq()
                .named("use_cache")
                .child(condition_fn("cache_ready", |ctx| {
                    let cached = ctx
                        .blackboard()
                        .get(&Key::<bool>::new("cached"))?
                        .unwrap_or(false);
                    Ok(if cached {
                        Status::Success
                    } else {
                        Status::Failure
                    })
                }))
                .child(action_fn("apply_cache", |ctx| {
                    ctx.blackboard_mut()
                        .set(&Key::<String>::new("result"), "from cache".to_string())?;
                    Ok(Status::Success)
                })),
        )
        .child(
            seq()
                .named("fetch_async")
                .child(condition_fn("needs_download", |ctx| {
                    let loaded = ctx
                        .blackboard()
                        .get(&Key::<bool>::new("loaded"))?
                        .unwrap_or(false);
                    Ok(if loaded {
                        Status::Failure
                    } else {
                        Status::Success
                    })
                }))
                .child(node(fetch).named("download"))
                .child(action_fn("apply_download", |ctx| {
                    let progress = ctx
                        .blackboard()
                        .get(&Key::<u32>::new("progress"))?
                        .unwrap_or(0);
                    ctx.blackboard_mut().set(
                        &Key::<String>::new("result"),
                        format!("downloaded ({progress}%)"),
                    )?;
                    Ok(Status::Success)
                })),
        );

    let mut initial = Blackboard::new();
    initial.set(&Key::<bool>::new("cached"), false)?;
    initial.set(&Key::<bool>::new("loaded"), false)?;
    initial.set(&Key::<u32>::new("progress"), 0)?;
    initial.set(&Key::<String>::new("result"), String::new())?;

    let mut tree = TreeBuilder::new()
        .with_executor(Box::new(ThreadExecutor::new()))
        .with_blackboard(initial)
        .build(root)?;

    println!("decision: cache_ready ? use_cache : (needs_download ? background fetch -> apply)");
    let mut tick = 0u32;
    loop {
        tick += 1;
        let started = Instant::now();
        let state = tree.tick_once()?;
        let elapsed = started.elapsed();
        let progress = tree
            .blackboard()
            .get(&Key::<u32>::new("progress"))?
            .unwrap_or(0);
        println!("tick {tick:>2}: state={state:?}, progress={progress:>3}%, tick took {elapsed:?}");
        if state != NodeState::Running {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    println!(
        "result = {:?}",
        tree.blackboard().get(&Key::<String>::new("result"))?
    );
    Ok(())
}
