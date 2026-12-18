mod common;

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::StubContext;
use playact2::*;

#[derive(Clone)]
struct FakeClock {
    base: Instant,
    elapsed: Arc<Mutex<Duration>>,
}

impl FakeClock {
    fn new() -> Self {
        Self {
            base: Instant::now(),
            elapsed: Arc::new(Mutex::new(Duration::ZERO)),
        }
    }

    fn advance(&self, delta: Duration) {
        *self.elapsed.lock().unwrap() += delta;
    }
}

impl Clock for FakeClock {
    fn now(&self) -> Instant {
        self.base + *self.elapsed.lock().unwrap()
    }
}

#[test]
fn fake_clock_injection_via_context() {
    let clock = FakeClock::new();
    let mut ctx = StubContext::new();
    ctx.clock = Box::new(clock.clone());

    let t0 = ctx.clock().now();
    clock.advance(Duration::from_millis(250));
    let t1 = ctx.clock().now();
    assert_eq!(t1.duration_since(t0), Duration::from_millis(250));
}

#[test]
fn system_clock_is_monotonic() {
    let clock = SystemClock::new();
    let t0 = clock.now();
    let t1 = clock.now();
    assert!(t1 >= t0);
}

struct Pending {
    task: Box<dyn FnOnce(CancelToken) + Send>,
    token: CancelToken,
    finished: Arc<AtomicBool>,
}

struct FakeExecutorState {
    queue: VecDeque<Pending>,
    spawned: usize,
}

#[derive(Clone)]
struct FakeExecutor {
    inner: Arc<Mutex<FakeExecutorState>>,
}

impl FakeExecutor {
    fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(FakeExecutorState {
                queue: VecDeque::new(),
                spawned: 0,
            })),
        }
    }

    fn pending(&self) -> usize {
        self.inner.lock().unwrap().queue.len()
    }

    fn spawned(&self) -> usize {
        self.inner.lock().unwrap().spawned
    }

    fn run_next(&self) -> bool {
        let pending = self.inner.lock().unwrap().queue.pop_front();
        match pending {
            Some(p) => {
                (p.task)(p.token);
                p.finished.store(true, Ordering::Release);
                true
            }
            None => false,
        }
    }
}

struct FakeTask {
    token: CancelToken,
    finished: Arc<AtomicBool>,
}

impl Task for FakeTask {
    fn cancel(&self) {
        self.token.cancel();
    }

    fn is_finished(&self) -> bool {
        self.finished.load(Ordering::Acquire)
    }
}

impl Executor for FakeExecutor {
    fn spawn(
        &self,
        task: Box<dyn FnOnce(CancelToken) + Send + 'static>,
    ) -> Result<Box<dyn Task>, NodeError> {
        let mut state = self.inner.lock().unwrap();
        let token = CancelToken::new();
        let finished = Arc::new(AtomicBool::new(false));
        state.queue.push_back(Pending {
            task,
            token: token.clone(),
            finished: Arc::clone(&finished),
        });
        state.spawned += 1;
        Ok(Box::new(FakeTask { token, finished }))
    }
}

#[test]
fn fake_executor_spawns_and_completes() {
    let exec = FakeExecutor::new();
    let ran = Arc::new(AtomicBool::new(false));
    let ran_for_task = Arc::clone(&ran);
    let handle = exec
        .spawn(Box::new(move |_token| {
            ran_for_task.store(true, Ordering::SeqCst);
        }))
        .unwrap();

    assert_eq!(exec.spawned(), 1);
    assert_eq!(exec.pending(), 1);
    assert!(!handle.is_finished());
    assert!(!ran.load(Ordering::SeqCst));

    assert!(exec.run_next());
    assert_eq!(exec.pending(), 0);
    assert!(handle.is_finished());
    assert!(ran.load(Ordering::SeqCst));
    assert!(!exec.run_next());
}

#[test]
fn fake_executor_cancel_token_is_observed_by_task() {
    let exec = FakeExecutor::new();
    let seen_cancel = Arc::new(AtomicBool::new(false));
    let seen_for_task = Arc::clone(&seen_cancel);
    let handle = exec
        .spawn(Box::new(move |token| {
            seen_for_task.store(token.is_cancelled(), Ordering::SeqCst);
        }))
        .unwrap();
    handle.cancel();
    exec.run_next();
    assert!(seen_cancel.load(Ordering::SeqCst));
}

fn wait_until(mut predicate: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if predicate() {
            return;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("condition not met before deadline");
}

#[test]
fn thread_executor_runs_task_and_marks_finished() {
    let exec = ThreadExecutor::new();
    let ran = Arc::new(AtomicBool::new(false));
    let ran_for_task = Arc::clone(&ran);
    let handle = exec
        .spawn(Box::new(move |_token| {
            std::thread::sleep(Duration::from_millis(5));
            ran_for_task.store(true, Ordering::SeqCst);
        }))
        .unwrap();

    wait_until(|| handle.is_finished());
    assert!(ran.load(Ordering::SeqCst));
}

#[test]
fn thread_executor_cooperative_cancel() {
    let exec = ThreadExecutor::new();
    let observed = Arc::new(AtomicBool::new(false));
    let observed_for_task = Arc::clone(&observed);
    let handle = exec
        .spawn(Box::new(move |token| {
            let deadline = Instant::now() + Duration::from_secs(2);
            while !token.is_cancelled() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(1));
            }
            observed_for_task.store(token.is_cancelled(), Ordering::SeqCst);
        }))
        .unwrap();

    handle.cancel();
    wait_until(|| handle.is_finished());
    assert!(observed.load(Ordering::SeqCst));
}

struct MockAsync {
    completed: Arc<AtomicBool>,
    cancelled_seen: Arc<AtomicBool>,
    polls: Arc<AtomicUsize>,
    cancels: Arc<AtomicUsize>,
    task: Option<Box<dyn Task>>,
    started: bool,
}

impl AsyncActionNode for MockAsync {
    fn start(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        assert!(!self.started, "start called twice");
        self.started = true;
        let completed = Arc::clone(&self.completed);
        let cancelled_seen = Arc::clone(&self.cancelled_seen);
        let task = ctx.executor().spawn(Box::new(move |token| {
            cancelled_seen.store(token.is_cancelled(), Ordering::SeqCst);
            completed.store(true, Ordering::SeqCst);
        }))?;
        self.task = Some(task);
        Ok(())
    }

    fn poll(&mut self, _ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        self.polls.fetch_add(1, Ordering::SeqCst);
        Ok(if self.completed.load(Ordering::SeqCst) {
            Status::Success
        } else {
            Status::Running
        })
    }

    fn cancel(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.cancels.fetch_add(1, Ordering::SeqCst);
        if let Some(task) = &self.task {
            task.cancel();
        }
        Ok(())
    }
}

struct AsyncAdapter<N: AsyncActionNode> {
    inner: N,
    started: bool,
}

impl<N: AsyncActionNode> Node for AsyncAdapter<N> {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        if !self.started {
            self.inner.start(ctx)?;
            self.started = true;
        }
        self.inner.poll(ctx)
    }

    fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.started = false;
        self.inner.cancel(ctx)
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

#[test]
fn async_action_node_adapter_contract() {
    let exec = FakeExecutor::new();
    let mut ctx = StubContext::new();
    ctx.executor = Box::new(exec.clone());

    let completed = Arc::new(AtomicBool::new(false));
    let cancelled_seen = Arc::new(AtomicBool::new(false));
    let polls = Arc::new(AtomicUsize::new(0));
    let cancels = Arc::new(AtomicUsize::new(0));
    let mut adapter = AsyncAdapter {
        started: false,
        inner: MockAsync {
            completed: Arc::clone(&completed),
            cancelled_seen: Arc::clone(&cancelled_seen),
            polls: Arc::clone(&polls),
            cancels: Arc::clone(&cancels),
            task: None,
            started: false,
        },
    };

    assert_eq!(adapter.tick(&mut ctx).unwrap(), Status::Running);
    assert_eq!(exec.spawned(), 1);
    assert_eq!(exec.pending(), 1);
    assert_eq!(polls.load(Ordering::SeqCst), 1);

    assert_eq!(adapter.tick(&mut ctx).unwrap(), Status::Running);
    assert_eq!(polls.load(Ordering::SeqCst), 2);

    assert!(exec.run_next());
    assert_eq!(adapter.tick(&mut ctx).unwrap(), Status::Success);
    assert!(!cancelled_seen.load(Ordering::SeqCst));

    // halt calls cancel and lets the task observe the cancellation token
    let completed = Arc::new(AtomicBool::new(false));
    let cancelled_seen = Arc::new(AtomicBool::new(false));
    let cancels = Arc::new(AtomicUsize::new(0));
    let mut adapter = AsyncAdapter {
        started: false,
        inner: MockAsync {
            completed: Arc::clone(&completed),
            cancelled_seen: Arc::clone(&cancelled_seen),
            polls: Arc::new(AtomicUsize::new(0)),
            cancels: Arc::clone(&cancels),
            task: None,
            started: false,
        },
    };
    assert_eq!(adapter.tick(&mut ctx).unwrap(), Status::Running);
    adapter.halt(&mut ctx).unwrap();
    assert_eq!(cancels.load(Ordering::SeqCst), 1);
    assert!(exec.run_next());
    assert!(cancelled_seen.load(Ordering::SeqCst));
}
