//! Decision/execution separation use case: the behavior tree decides "what to do next", while the background executor handles "getting it done".
//!
//! Scenario: a warehouse robot completes a restocking mission.
//! - **Decision layer (behavior tree)**: `ReactiveFallback` + condition nodes read blackboard state to choose the highest-priority command;
//! - **Execution layer (background tasks)**: `AsyncNodeAdapter` action nodes use `ctx.executor()` to hand long-running/delayed tasks
//!   to background threads of `ThreadExecutor`; tree ticks only perform non-blocking polling;
//! - **Bridge layer (AsyncActionNode)**: handles start/poll/cancel and writes execution results and progress back to the blackboard;
//! - Long-running tasks (charging, cargo handling) can be preempted by higher-priority decisions (emergency abort) during execution; `halt` triggers cooperative cancellation;
//! - Delayed tasks start after a delay via the `delay()` decorator, then finish on the background executor.
//!
//! Run: `cargo run -p playact2 --example decision_execution_split`

use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use playact2::*;

type EventLog = Arc<Mutex<Vec<String>>>;

fn log_event(log: &EventLog, line: impl Into<String>) {
    log.lock().unwrap().push(line.into());
}

// ---------------------------------------------------------------------------
// Decision layer: pure condition nodes (read-only blackboard, no blocking/long-running work)
// ---------------------------------------------------------------------------

struct FlagIs {
    key: &'static str,
    expected: bool,
}

impl FlagIs {
    fn new(key: &'static str, expected: bool) -> Self {
        Self { key, expected }
    }
}

impl Node for FlagIs {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let value = ctx
            .blackboard()
            .get(&Key::<bool>::new(self.key))?
            .unwrap_or(false);
        Ok(if value == self.expected {
            Status::Success
        } else {
            Status::Failure
        })
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Condition
    }
}

// ---------------------------------------------------------------------------
// Execution layer: background task descriptions and results
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CommandKind {
    ChargeBattery,
    CollectCargo,
    DeliverCargo,
    EmergencyAbort,
}

impl CommandKind {
    fn name(self) -> &'static str {
        match self {
            CommandKind::ChargeBattery => "charge_battery",
            CommandKind::CollectCargo => "collect_cargo",
            CommandKind::DeliverCargo => "deliver_cargo",
            CommandKind::EmergencyAbort => "emergency_abort",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum JobOutcome {
    Done,
    Cancelled,
}

// ---------------------------------------------------------------------------
// Bridge layer: adapts background tasks into async action nodes tickable by the behavior tree
// ---------------------------------------------------------------------------

struct AsyncCommand {
    kind: CommandKind,
    duration: Duration,
    log: EventLog,
    progress: Arc<AtomicI32>,
    outcome: Arc<Mutex<Option<JobOutcome>>>,
}

impl AsyncCommand {
    fn new(kind: CommandKind, duration: Duration, log: EventLog) -> Self {
        Self {
            kind,
            duration,
            log,
            progress: Arc::new(AtomicI32::new(0)),
            outcome: Arc::new(Mutex::new(None)),
        }
    }

    fn clear_active_if_owned(&self, ctx: &mut dyn NodeContext) {
        let active = ctx
            .blackboard()
            .get(&Key::<String>::new("active_job"))
            .ok()
            .flatten();
        if active.as_deref() == Some(self.kind.name()) {
            let _ = ctx
                .blackboard_mut()
                .set(&Key::<String>::new("active_job"), String::new());
            let _ = ctx
                .blackboard_mut()
                .set(&Key::<i32>::new("job_progress"), 0);
        }
    }

    fn apply_success(&self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        match self.kind {
            CommandKind::ChargeBattery => {
                ctx.blackboard_mut().set(&Key::<i32>::new("battery"), 100)?;
                ctx.blackboard_mut()
                    .set(&Key::<bool>::new("charge_ready"), true)?;
            }
            CommandKind::CollectCargo => {
                ctx.blackboard_mut().set(&Key::<i32>::new("cargo"), 3)?;
                ctx.blackboard_mut()
                    .set(&Key::<bool>::new("cargo_ready"), true)?;
            }
            CommandKind::DeliverCargo => {
                ctx.blackboard_mut().set(&Key::<i32>::new("cargo"), 0)?;
                ctx.blackboard_mut()
                    .set(&Key::<bool>::new("delivered"), true)?;
            }
            CommandKind::EmergencyAbort => {
                // After an emergency abort completes, clears the alarm; the decision layer automatically resumes unfinished tasks.
                ctx.blackboard_mut()
                    .set(&Key::<bool>::new("emergency"), false)?;
            }
        }
        Ok(())
    }
}

impl AsyncCommand {
    fn begin(&mut self, ctx: &mut dyn NodeContext) -> Result<Box<dyn Task>, NodeError> {
        let progress = Arc::new(AtomicI32::new(0));
        let outcome = Arc::new(Mutex::new(None));
        let progress_for_task = Arc::clone(&progress);
        let outcome_for_task = Arc::clone(&outcome);
        let duration = self.duration;
        let name = self.kind.name();

        log_event(
            &self.log,
            format!("[executor] dispatch {name} (~{duration:?})"),
        );
        let task = ctx.executor().spawn(Box::new(move |cancel: CancelToken| {
            let started = Instant::now();
            loop {
                if cancel.is_cancelled() {
                    *outcome_for_task.lock().unwrap() = Some(JobOutcome::Cancelled);
                    return;
                }
                let elapsed = started.elapsed();
                if elapsed >= duration {
                    progress_for_task.store(100, Ordering::SeqCst);
                    *outcome_for_task.lock().unwrap() = Some(JobOutcome::Done);
                    return;
                }
                let pct = (elapsed.as_micros() * 100 / duration.as_micros().max(1)) as i32;
                progress_for_task.store(pct.clamp(0, 100), Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(10));
            }
        }))?;

        self.progress = progress;
        self.outcome = outcome;
        ctx.blackboard_mut()
            .set(&Key::<String>::new("active_job"), name.to_string())?;
        ctx.blackboard_mut()
            .set(&Key::<i32>::new("job_progress"), 0)?;
        Ok(task)
    }

    fn poll(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let active = ctx
            .blackboard()
            .get(&Key::<String>::new("active_job"))?
            .unwrap_or_default();
        if active == self.kind.name() {
            let pct = self.progress.load(Ordering::SeqCst);
            ctx.blackboard_mut()
                .set(&Key::<i32>::new("job_progress"), pct)?;
        }

        let outcome = *self.outcome.lock().unwrap();
        match outcome {
            Some(JobOutcome::Done) => {
                log_event(
                    &self.log,
                    format!("[executor] completed {}", self.kind.name()),
                );
                self.apply_success(ctx)?;
                self.clear_active_if_owned(ctx);
                Ok(Status::Success)
            }
            Some(JobOutcome::Cancelled) => {
                log_event(
                    &self.log,
                    format!("[executor] cancelled {}", self.kind.name()),
                );
                self.clear_active_if_owned(ctx);
                Ok(Status::Failure)
            }
            None => Ok(Status::Running),
        }
    }

    fn cancel_cleanup(&self, ctx: &mut dyn NodeContext) {
        self.clear_active_if_owned(ctx);
    }
}

/// `AsyncCommand` wrapper with a cancellation handle (demonstrates that halt really notifies the background task to cancel).
struct CancellableAsyncCommand {
    inner: AsyncCommand,
    running_task: Option<Box<dyn Task>>,
    log: EventLog,
}

impl AsyncActionNode for CancellableAsyncCommand {
    fn start(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        let task = self.inner.begin(ctx)?;
        self.running_task = Some(task);
        log_event(
            &self.log,
            format!("[bridge] {} started", self.inner.kind.name()),
        );
        Ok(())
    }

    fn poll(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let status = self.inner.poll(ctx)?;
        if status != Status::Running {
            self.running_task = None;
        }
        Ok(status)
    }

    fn cancel(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        if let Some(task) = self.running_task.take() {
            task.cancel();
            log_event(
                &self.log,
                format!("[bridge] {} cancel requested", self.inner.kind.name()),
            );
        }
        // The background thread exits on its own after observing the CancelToken; clear the current active task display.
        self.inner.cancel_cleanup(ctx);
        Ok(())
    }
}

fn command(kind: CommandKind, duration: Duration, log: &EventLog) -> NodeBuilder {
    node(AsyncNodeAdapter::new(CancellableAsyncCommand {
        inner: AsyncCommand::new(kind, duration, Arc::clone(log)),
        running_task: None,
        log: Arc::clone(log),
    }))
    .named(kind.name())
}

fn read_i32(tree: &Tree, key: &str) -> i32 {
    tree.blackboard()
        .get(&Key::<i32>::new(key.to_string()))
        .ok()
        .flatten()
        .unwrap_or(0)
}

fn read_bool(tree: &Tree, key: &str) -> bool {
    tree.blackboard()
        .get(&Key::<bool>::new(key.to_string()))
        .ok()
        .flatten()
        .unwrap_or(false)
}

fn read_job(tree: &Tree) -> String {
    tree.blackboard()
        .get(&Key::<String>::new("active_job"))
        .ok()
        .flatten()
        .unwrap_or_default()
}

fn main() -> Result<(), Error> {
    let log: EventLog = Arc::new(Mutex::new(Vec::new()));

    // Decision layer: ReactiveFallback re-evaluates priorities on every tick.
    // Note: the tree contains no sleep/blocking logic; it only submits/polls/cancels commands.
    let decision_tree = reactive_fallback()
        .named("mission_decision")
        .child(
            seq()
                .named("emergency")
                .child(node(FlagIs::new("emergency", true)))
                .child(command(
                    CommandKind::EmergencyAbort,
                    Duration::from_millis(50),
                    &log,
                )),
        )
        .child(
            seq()
                .named("charge")
                .child(node(FlagIs::new("charge_ready", false)))
                .child(command(
                    CommandKind::ChargeBattery,
                    Duration::from_millis(100),
                    &log,
                )),
        )
        .child(
            seq()
                .named("collect")
                .child(node(FlagIs::new("charge_ready", true)))
                .child(node(FlagIs::new("cargo_ready", false)))
                .child(command(
                    CommandKind::CollectCargo,
                    Duration::from_millis(160),
                    &log,
                )),
        )
        .child(
            seq()
                .named("deliver")
                .child(node(FlagIs::new("charge_ready", true)))
                .child(node(FlagIs::new("cargo_ready", true)))
                .child(node(FlagIs::new("delivered", false)))
                // Delayed start: the decision layer waits 40ms first, then submits to the background executor for 100ms.
                .child(delay(40).named("delivery_delay").child(command(
                    CommandKind::DeliverCargo,
                    Duration::from_millis(100),
                    &log,
                ))),
        )
        .child(
            seq()
                .named("mission_complete")
                .child(node(FlagIs::new("delivered", true)))
                .child(always_success().named("done")),
        );

    let mut initial = Blackboard::new();
    initial.set(&Key::<i32>::new("battery"), 25)?;
    initial.set(&Key::<bool>::new("charge_ready"), false)?;
    initial.set(&Key::<bool>::new("cargo_ready"), false)?;
    initial.set(&Key::<i32>::new("cargo"), 0)?;
    initial.set(&Key::<bool>::new("delivered"), false)?;
    initial.set(&Key::<bool>::new("emergency"), false)?;
    initial.set(&Key::<String>::new("active_job"), String::new())?;
    initial.set(&Key::<i32>::new("job_progress"), 0)?;

    let mut tree = TreeBuilder::new()
        .with_blackboard(initial)
        .with_executor(Box::new(ThreadExecutor::new()))
        .build(decision_tree)?;

    println!("=== 决策/执行分离演示：仓储机器人补给任务 ===");
    println!("决策层：ReactiveFallback 行为树；执行层：ThreadExecutor 后台线程\n");

    let mut print_cursor = 0usize;
    let mut collect_ticks = 0u32;
    let mut emergency_sent = false;
    let mut tick = 0u32;

    loop {
        tick += 1;
        let state = tree.tick_once()?;
        let job = read_job(&tree);
        let progress = read_i32(&tree, "job_progress");
        let battery = read_i32(&tree, "battery");
        let cargo = read_i32(&tree, "cargo");
        let delivered = read_bool(&tree, "delivered");
        let emergency = read_bool(&tree, "emergency");
        println!(
            "[host tick {tick:>3}] state={state:?} job={:>15} progress={progress:>3}% battery={battery:>3} cargo={cargo} emergency={emergency} delivered={delivered}",
            if job.is_empty() { "-" } else { job.as_str() }
        );

        // Print new logs produced by the execution/bridge layers this round
        {
            let entries = log.lock().unwrap();
            for line in &entries[print_cursor..] {
                println!("  {line}");
            }
            print_cursor = entries.len();
        }

        if delivered {
            println!("\n🏆 任务完成：货物已送达，决策层停止调度。");
            break;
        }
        if tick > 400 {
            return Err(Error::from(NodeError::new(
                "mission did not finish in time",
            )));
        }

        // External event injection: while the long "collect cargo" task is running, trigger an emergency alarm,
        // and observe how the decision layer preempts and cancels the running long task on the next tick.
        if job == "collect_cargo" {
            collect_ticks += 1;
            if collect_ticks == 2 && !emergency_sent {
                emergency_sent = true;
                tree.set_blackboard(&Key::<bool>::new("emergency"), true)?;
                println!("  >>> 外部告警：emergency=true（在 collect_cargo 执行中触发）");
            }
        }

        // Host polling interval: long tasks progress on background threads, keeping tree ticks lightweight and non-blocking.
        std::thread::sleep(Duration::from_millis(10));
    }

    assert!(read_bool(&tree, "delivered"));
    assert!(
        log.lock()
            .unwrap()
            .iter()
            .any(|line| line.contains("cancel requested"))
    );
    Ok(())
}
