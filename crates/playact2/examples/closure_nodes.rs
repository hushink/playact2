//! Closure-based nodes, guards/hooks, and async actions without one-off node structs.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use playact2::*;

fn main() -> Result<(), Error> {
    // 1. Stateful FnMut closures in TreeBuilder.
    let mut tree = TreeBuilder::new().build(
        seq()
            .named("root")
            .child(action_fn("increment", |ctx| {
                let count = ctx
                    .blackboard()
                    .get(&Key::<u64>::new("count"))?
                    .unwrap_or(0)
                    + 1;
                ctx.blackboard_mut().set(&Key::<u64>::new("count"), count)?;
                Ok(Status::Success)
            }))
            .child(condition_fn("at_least_two", |ctx| {
                let count = ctx
                    .blackboard()
                    .get(&Key::<u64>::new("count"))?
                    .unwrap_or(0);
                Ok(if count >= 2 {
                    Status::Success
                } else {
                    Status::Failure
                })
            }))
            .child(
                decorator_fn("invert", |status, _ctx| {
                    Ok(match status {
                        Status::Success => Status::Failure,
                        Status::Failure => Status::Success,
                        other => other,
                    })
                })
                .child(action_fn("fail", |_ctx| Ok(Status::Failure))),
            ),
    )?;
    println!("first tick:  {:?}", tree.tick_once()?);
    println!("second tick: {:?}", tree.tick_once()?);
    println!(
        "count = {:?}",
        tree.blackboard().get(&Key::<u64>::new("count"))?
    );

    // 2. Closure-based guard and hook.
    let guard = guard_fn(GuardScope::ActivationOnly, |ctx| {
        let blocked = ctx
            .blackboard()
            .get(&Key::<bool>::new("blocked"))?
            .unwrap_or(false);
        Ok(if blocked {
            GuardOutcome::Skip
        } else {
            GuardOutcome::Continue
        })
    });
    let mut hooked = TreeBuilder::new().build(
        action_fn("work", |_ctx| Ok(Status::Success))
            .with_guard(guard)
            .with_hook(after_tick_fn(|ctx, status| {
                ctx.blackboard_mut()
                    .set(&Key::<String>::new("last_status"), format!("{status:?}"))?;
                Ok(())
            })),
    )?;
    println!("hooked tick: {:?}", hooked.tick_once()?);
    println!(
        "last_status = {:?}",
        hooked
            .blackboard()
            .get(&Key::<String>::new("last_status"))?
    );

    // 3. Closure-based async action with ManualExecutor.
    let executor = ManualExecutor::new();
    let done = Arc::new(AtomicBool::new(false));
    let done_start = Arc::clone(&done);
    let done_poll = Arc::clone(&done);
    let async_work = async_action_fn(
        move |ctx| {
            done_start.store(false, Ordering::SeqCst);
            let done = Arc::clone(&done_start);
            let _task = ctx.executor().spawn(Box::new(move |_token| {
                done.store(true, Ordering::SeqCst);
            }))?;
            Ok(())
        },
        move |_ctx| {
            Ok(if done_poll.load(Ordering::SeqCst) {
                Status::Success
            } else {
                Status::Running
            })
        },
        |_ctx| Ok(()),
    );
    let mut async_tree = TreeBuilder::new()
        .with_executor(Box::new(executor.clone()))
        .build(node(async_work).named("async_work"))?;
    println!("async before task: {:?}", async_tree.tick_once()?);
    executor.run_all();
    println!("async after task:  {:?}", async_tree.tick_once()?);
    Ok(())
}
