//! 装饰（Decorator）节点使用示例：Inverter / ForceSuccess / ForceFailure /
//! Repeat / RetryUntilSuccessful / RunOnce / Timeout / Delay / Finally / ManualSelector。
//!
//! 运行：`cargo run -p playact2 --example decorator_nodes`

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use playact2::*;

/// 每次 tick 计数并返回 Success 的叶子节点。
struct CountingAction {
    name: &'static str,
    calls: Arc<AtomicUsize>,
    log: Arc<Mutex<Vec<String>>>,
}

impl CountingAction {
    fn new(name: &'static str, calls: &Arc<AtomicUsize>, log: &Arc<Mutex<Vec<String>>>) -> Self {
        Self {
            name,
            calls: Arc::clone(calls),
            log: Arc::clone(log),
        }
    }
}

impl Node for CountingAction {
    fn tick(&mut self, _ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.log.lock().unwrap().push(self.name.to_string());
        Ok(Status::Success)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

/// 前 `failures` 次 tick 返回 Failure，之后返回 Success。
struct FlakyAction {
    failures_left: u32,
    attempts: Arc<AtomicUsize>,
}

impl Node for FlakyAction {
    fn tick(&mut self, _ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        self.attempts.fetch_add(1, Ordering::SeqCst);
        if self.failures_left > 0 {
            self.failures_left -= 1;
            Ok(Status::Failure)
        } else {
            Ok(Status::Success)
        }
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

/// 永远返回 Running 的节点（用于 Timeout 示例）。
struct ForeverRunning;
impl Node for ForeverRunning {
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

fn main() -> Result<(), Error> {
    let log = Arc::new(Mutex::new(Vec::new()));

    // 1. Inverter / ForceSuccess / ForceFailure
    let mut inverter = TreeBuilder::new().build(inverter().child(always_success()))?;
    println!("Inverter(Success) => {:?}", inverter.tick_once()?);
    let mut force_success = TreeBuilder::new().build(force_success().child(always_failure()))?;
    println!("ForceSuccess(Failure) => {:?}", force_success.tick_once()?);
    let mut force_failure = TreeBuilder::new().build(force_failure().child(always_success()))?;
    println!("ForceFailure(Success) => {:?}", force_failure.tick_once()?);

    // 2. Repeat：同一 tick 内重复执行子节点直到达到次数。
    let repeat_calls = Arc::new(AtomicUsize::new(0));
    let mut repeat_tree = TreeBuilder::new().build(repeat(3).child(node(CountingAction::new(
        "repeat",
        &repeat_calls,
        &log,
    ))))?;
    println!(
        "Repeat(3) => {:?}, child ticks = {}",
        repeat_tree.tick_once()?,
        repeat_calls.load(Ordering::SeqCst)
    );

    // 3. RetryUntilSuccessful：失败后重试，直到成功或尝试耗尽。
    let attempts = Arc::new(AtomicUsize::new(0));
    let mut retry_tree =
        TreeBuilder::new().build(retry_until_successful(3).child(node(FlakyAction {
            failures_left: 1,
            attempts: Arc::clone(&attempts),
        })))?;
    println!(
        "RetryUntilSuccessful(3) => {:?}, attempts = {}",
        retry_tree.tick_once()?,
        attempts.load(Ordering::SeqCst)
    );

    // 4. RunOnce：首次完成后记住结果；then_skip=true 后续返回 Skipped，false 重放原结果。
    let once_calls = Arc::new(AtomicUsize::new(0));
    let mut run_once_skip = TreeBuilder::new()
        .build(run_once(true).child(node(CountingAction::new("once", &once_calls, &log))))?;
    println!(
        "RunOnce(then_skip=true) tick1={:?} tick2={:?} ticks={}",
        run_once_skip.tick_once()?,
        run_once_skip.tick_once()?,
        once_calls.load(Ordering::SeqCst)
    );

    let once_replay_calls = Arc::new(AtomicUsize::new(0));
    let mut run_once_replay = TreeBuilder::new().build(run_once(false).child(node(
        CountingAction::new("once_replay", &once_replay_calls, &log),
    )))?;
    println!(
        "RunOnce(then_skip=false) tick1={:?} tick2={:?} ticks={}",
        run_once_replay.tick_once()?,
        run_once_replay.tick_once()?,
        once_replay_calls.load(Ordering::SeqCst)
    );

    // 5. Timeout：基于注入时钟；超时后 halt 子节点并返回 Failure。
    let clock = ManualClock::new();
    let mut timeout_tree = TreeBuilder::new()
        .with_clock(Box::new(clock.clone()))
        .build(timeout(50).named("timeout").child(node(ForeverRunning)))?;
    let before = timeout_tree.tick_once()?;
    clock.advance(Duration::from_millis(50));
    let after = timeout_tree.tick_once()?;
    println!("Timeout(50ms): before={before:?}, after 50ms={after:?}");

    // 6. Delay：等待指定时间后才首次 tick 子节点。
    let delay_clock = ManualClock::new();
    let delay_calls = Arc::new(AtomicUsize::new(0));
    let mut delay_tree = TreeBuilder::new()
        .with_clock(Box::new(delay_clock.clone()))
        .build(delay(30).named("delay").child(node(CountingAction::new(
            "delayed",
            &delay_calls,
            &log,
        ))))?;
    let first = delay_tree.tick_once()?;
    delay_clock.advance(Duration::from_millis(30));
    let second = delay_tree.tick_once()?;
    println!(
        "Delay(30ms): tick1={first:?} tick2={second:?} child_ticks={}",
        delay_calls.load(Ordering::SeqCst)
    );

    // 7. Finally：无论主节点成功还是失败都执行清理子节点（第二个子节点）。
    let cleanup_log = Arc::new(Mutex::new(Vec::new()));
    let cleanup_calls = Arc::new(AtomicUsize::new(0));
    let mut finally_tree = TreeBuilder::new().build(
        finally()
            .named("finally")
            .child(always_failure().named("work"))
            .child(node(CountingAction::new(
                "cleanup",
                &cleanup_calls,
                &cleanup_log,
            ))),
    )?;
    println!(
        "Finally(main=Failure) => {:?}, cleanup log = {:?}",
        finally_tree.tick_once()?,
        cleanup_log.lock().unwrap()
    );

    // 8. ManualSelector：通过 selection 字面量/黑板指针选择子节点。
    let mut selector = TreeBuilder::new().build(
        manual_selector(false, "1")
            .named("selector")
            .child(always_failure().named("child0"))
            .child(always_success().named("child1")),
    )?;
    println!(
        "ManualSelector(selection=\"1\") => {:?}",
        selector.tick_once()?
    );

    println!("decorator action log: {:?}", log.lock().unwrap());
    Ok(())
}
