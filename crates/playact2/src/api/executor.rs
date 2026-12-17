//! 异步扩展点：`Executor`、`Task`、`CancelToken`、`ThreadExecutor`、`ManualExecutor`、`AsyncActionNode`。

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use crate::api::error::NodeError;
use crate::api::manifest::NodeKind;
use crate::api::node::{Node, NodeContext};
use crate::api::status::Status;

/// 协作式取消令牌。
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

    /// 请求取消。
    pub fn cancel(&self) {
        self.flag.store(true, Ordering::Release);
    }

    /// 是否已请求取消。
    pub fn is_cancelled(&self) -> bool {
        self.flag.load(Ordering::Acquire)
    }
}

impl Default for CancelToken {
    fn default() -> Self {
        Self::new()
    }
}

/// 后台任务句柄。
pub trait Task: Send + Sync {
    /// 请求取消（协作式，不强制中断）。
    fn cancel(&self);
    /// 任务是否已结束。
    fn is_finished(&self) -> bool;
}

/// 执行器抽象：把任务派发到后台执行。
pub trait Executor: Send + Sync {
    /// 派发任务；任务会拿到一个取消令牌用于协作式取消。
    fn spawn(
        &self,
        task: Box<dyn FnOnce(CancelToken) + Send + 'static>,
    ) -> Result<Box<dyn Task>, NodeError>;
}

/// 基于 `std::thread` 的默认执行器。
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
                // 用 guard 保证任务 panic 展开时也标记结束。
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

/// 手动执行的测试执行器：任务入队后由测试调用 `run_next` / `run_all` 同步运行。
/// Clone 共享同一队列与任务状态。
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

    /// 队列中尚未运行的任务数。
    pub fn pending(&self) -> usize {
        let state = self.inner.lock().unwrap_or_else(|err| err.into_inner());
        state.queue.len()
    }

    /// 运行队列中的下一个任务；队列为空返回 `false`。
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

    /// 依次运行队列中的全部任务，返回运行数量（任务中新派发的任务也会被运行）。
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

/// 异步动作节点由引擎适配层包装为普通 `Node`：
///
/// - 首次 tick 调用 [`AsyncActionNode::start`] 发起后台工作；
/// - 后续 tick 调用 [`AsyncActionNode::poll`] 返回 `Running` / `Success` / `Failure`；
/// - halt 时调用 [`AsyncActionNode::cancel`]。
pub trait AsyncActionNode: Send + 'static {
    /// 启动异步工作（通常通过 `ctx.executor()`）。
    fn start(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError>;

    /// 轮询异步工作是否完成。
    fn poll(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError>;

    /// 请求取消异步工作。
    fn cancel(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError>;
}

/// 把 [`AsyncActionNode`] 适配为普通 [`Node`] 的公开包装器。
///
/// - 首次 tick 调用 `start`，随后调用 `poll`；
/// - `poll` 返回 `Running` 时保持启动状态，后续 tick 直接 `poll`；
/// - `poll` 返回完成状态（`Success`/`Failure`/`Skipped`）或错误时清除启动状态，
///   下一次 tick 视为新激活并重新 `start`；
/// - `halt` 清除启动状态并调用 `cancel`（取消错误会原样返回，状态仍已重置）。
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
