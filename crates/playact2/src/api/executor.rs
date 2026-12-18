//! Async extension points: `Executor`, `Task`, `CancelToken`, `ThreadExecutor`, `ManualExecutor`, `AsyncActionNode`.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use crate::api::error::NodeError;
use crate::api::manifest::NodeKind;
use crate::api::node::{Node, NodeContext};
use crate::api::status::Status;

/// Cooperative cancellation token.
#[derive(Debug, Clone)]
pub struct CancelToken {
    flag: Arc<AtomicBool>,
}

impl CancelToken {
    pub fn new() -> Self {
        Self {
            flag: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Requests cancellation.
    pub fn cancel(&self) {
        self.flag.store(true, Ordering::Release);
    }

    /// Whether cancellation has been requested.
    pub fn is_cancelled(&self) -> bool {
        self.flag.load(Ordering::Acquire)
    }
}

impl Default for CancelToken {
    fn default() -> Self {
        Self::new()
    }
}

/// Background task handle.
pub trait Task: Send + Sync {
    /// Requests cancellation (cooperative, not a forced interruption).
    fn cancel(&self);
    /// Whether the task has finished.
    fn is_finished(&self) -> bool;
}

/// Executor abstraction: dispatches tasks for background execution.
pub trait Executor: Send + Sync {
    /// Spawns a task; the task receives a cancellation token for cooperative cancellation.
    fn spawn(
        &self,
        task: Box<dyn FnOnce(CancelToken) + Send + 'static>,
    ) -> Result<Box<dyn Task>, NodeError>;
}

/// Default executor based on `std::thread`.
#[derive(Debug, Default, Clone, Copy)]
pub struct ThreadExecutor;

impl ThreadExecutor {
    pub const fn new() -> Self {
        Self
    }
}

struct ThreadTask {
    token: CancelToken,
    finished: Arc<AtomicBool>,
}

impl Task for ThreadTask {
    fn cancel(&self) {
        self.token.cancel();
    }

    fn is_finished(&self) -> bool {
        self.finished.load(Ordering::Acquire)
    }
}

struct FinishGuard(Arc<AtomicBool>);

impl Drop for FinishGuard {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

impl Executor for ThreadExecutor {
    fn spawn(
        &self,
        task: Box<dyn FnOnce(CancelToken) + Send + 'static>,
    ) -> Result<Box<dyn Task>, NodeError> {
        let token = CancelToken::new();
        let task_token = token.clone();
        let finished = Arc::new(AtomicBool::new(false));
        let finished_for_thread = Arc::clone(&finished);

        std::thread::Builder::new()
            .name("playact2-executor".to_string())
            .spawn(move || {
                // Use a guard so the task is marked finished even if it unwinds on panic.
                let _guard = FinishGuard(finished_for_thread);
                task(task_token);
            })
            .map_err(|err| NodeError::new(format!("failed to spawn task: {err}")))?;

        Ok(Box::new(ThreadTask { token, finished }))
    }
}

type ManualTaskFn = Box<dyn FnOnce(CancelToken) + Send + 'static>;

#[derive(Default)]
struct ManualExecutorState {
    next_id: usize,
    queue: VecDeque<(usize, ManualTaskFn)>,
    tokens: HashMap<usize, CancelToken>,
    finished: HashSet<usize>,
}

/// Manual test executor: tasks are enqueued and run synchronously by the test via `run_next` / `run_all`.
/// Clones share the same queue and task state.
#[derive(Default, Clone)]
pub struct ManualExecutor {
    inner: Arc<Mutex<ManualExecutorState>>,
}

impl std::fmt::Debug for ManualExecutor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ManualExecutor")
            .field("pending", &self.pending())
            .finish()
    }
}

impl ManualExecutor {
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of tasks in the queue that have not run yet.
    pub fn pending(&self) -> usize {
        let state = self.inner.lock().unwrap_or_else(|err| err.into_inner());
        state.queue.len()
    }

    /// Runs the next task in the queue; returns `false` if the queue is empty.
    pub fn run_next(&self) -> bool {
        let (id, task, token) = {
            let mut state = self.inner.lock().unwrap_or_else(|err| err.into_inner());
            let Some((id, task)) = state.queue.pop_front() else {
                return false;
            };
            let token = state.tokens.get(&id).cloned().unwrap_or_default();
            (id, task, token)
        };
        struct ManualFinishGuard {
            inner: Arc<Mutex<ManualExecutorState>>,
            id: usize,
        }
        impl Drop for ManualFinishGuard {
            fn drop(&mut self) {
                let mut state = self.inner.lock().unwrap_or_else(|err| err.into_inner());
                state.finished.insert(self.id);
                state.tokens.remove(&self.id);
            }
        }
        let _guard = ManualFinishGuard {
            inner: Arc::clone(&self.inner),
            id,
        };
        task(token);
        true
    }

    /// Runs all tasks in the queue in order and returns the number run (tasks spawned by running tasks are also run).
    pub fn run_all(&self) -> usize {
        let mut count = 0;
        while self.run_next() {
            count += 1;
        }
        count
    }
}

struct ManualTask {
    inner: Arc<Mutex<ManualExecutorState>>,
    id: usize,
}

impl Task for ManualTask {
    fn cancel(&self) {
        let state = self.inner.lock().unwrap_or_else(|err| err.into_inner());
        if let Some(token) = state.tokens.get(&self.id) {
            token.cancel();
        }
    }

    fn is_finished(&self) -> bool {
        let state = self.inner.lock().unwrap_or_else(|err| err.into_inner());
        state.finished.contains(&self.id)
    }
}

impl Executor for ManualExecutor {
    fn spawn(
        &self,
        task: Box<dyn FnOnce(CancelToken) + Send + 'static>,
    ) -> Result<Box<dyn Task>, NodeError> {
        let mut state = self.inner.lock().unwrap_or_else(|err| err.into_inner());
        state.next_id += 1;
        let id = state.next_id;
        state.tokens.insert(id, CancelToken::new());
        state.queue.push_back((id, task));
        drop(state);
        Ok(Box::new(ManualTask {
            inner: Arc::clone(&self.inner),
            id,
        }))
    }
}

impl std::fmt::Debug for ManualTask {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ManualTask").field("id", &self.id).finish()
    }
}

/// An async action node is wrapped as a regular `Node` by the engine adapter layer:
///
/// - the first tick calls [`AsyncActionNode::start`] to start background work;
/// - subsequent ticks call [`AsyncActionNode::poll`], returning `Running` / `Success` / `Failure`;
/// - halting calls [`AsyncActionNode::cancel`].
pub trait AsyncActionNode: Send + 'static {
    /// Starts asynchronous work (usually via `ctx.executor()`).
    fn start(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError>;

    /// Polls whether the asynchronous work is complete.
    fn poll(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError>;

    /// Requests cancellation of the asynchronous work.
    fn cancel(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError>;
}

/// Public wrapper that adapts an [`AsyncActionNode`] into a regular [`Node`].
///
/// - The first tick calls `start`, then `poll`;
/// - While `poll` returns `Running`, the started state is kept and subsequent ticks call `poll` directly;
/// - When `poll` returns a terminal state (`Success`/`Failure`/`Skipped`) or an error, the started state
///   is cleared, and the next tick is treated as a new activation and calls `start` again;
/// - `halt` clears the started state and calls `cancel` (cancellation errors are returned as-is, with
///   the state already reset).
pub struct AsyncNodeAdapter<N: AsyncActionNode> {
    inner: N,
    started: bool,
}

impl<N: AsyncActionNode> AsyncNodeAdapter<N> {
    pub fn new(inner: N) -> Self {
        Self {
            inner,
            started: false,
        }
    }
}

impl<N: AsyncActionNode> Node for AsyncNodeAdapter<N> {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        if !self.started {
            self.inner.start(ctx)?;
            self.started = true;
        }
        match self.inner.poll(ctx) {
            Ok(status) => {
                if status != Status::Running {
                    self.started = false;
                }
                Ok(status)
            }
            Err(err) => {
                self.started = false;
                Err(err)
            }
        }
    }

    fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.started = false;
        self.inner.cancel(ctx)
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}
