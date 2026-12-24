//! Optional tokio bridge components for `playact2`.
//!
//! The core `playact2` crate stays synchronous and has no tokio dependency. This crate packages
//! the safe bridge pattern for running long tasks on a host-owned tokio runtime:
//!
//! - the host injects a runtime [`Handle`] explicitly; the tick thread never needs runtime context;
//! - background tasks never touch the blackboard; they send typed progress messages through
//!   [`TokioTaskReporter`] and the tree writes state on the tick thread in `on_message`;
//! - every activation gets a fresh channel and generation; `poll` drains messages non-blockingly
//!   and ignores stale generations;
//! - `halt`/`cancel`/`Drop` signal cancellation and abort the tokio task without awaiting.

use std::future::Future;
use std::pin::Pin;

use playact2::{AsyncActionNode, AsyncNodeAdapter, NodeContext, NodeError, Status};
use tokio::runtime::Handle;
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

const REPORT_CHANNEL_CAPACITY: usize = 64;

type BoxedTask<T> = Box<
    dyn FnMut(
            TokioTaskReporter<T>,
            oneshot::Receiver<()>,
        ) -> Pin<Box<dyn Future<Output = Result<Status, NodeError>> + Send>>
        + Send,
>;
type BoxedMessageHandler<T> =
    Box<dyn FnMut(&mut dyn NodeContext, T) -> Result<(), NodeError> + Send>;

enum BridgeMessage<T> {
    Report {
        generation: u64,
        payload: T,
    },
    Done {
        generation: u64,
        result: Result<Status, NodeError>,
    },
}

/// Sender used by a tokio task to report progress messages to its node.
///
/// Messages are drained by [`TokioTaskNode::poll`] on the tick thread; the task never touches the
/// blackboard directly.
pub struct TokioTaskReporter<T> {
    tx: mpsc::Sender<BridgeMessage<T>>,
    generation: u64,
}

impl<T: Send + 'static> TokioTaskReporter<T> {
    /// Sends one progress message; returns `false` if the activation was cancelled.
    pub async fn report(&self, payload: T) -> bool {
        self.tx
            .send(BridgeMessage::Report {
                generation: self.generation,
                payload,
            })
            .await
            .is_ok()
    }
}

struct ActiveTask<T> {
    cancel: Option<oneshot::Sender<()>>,
    join: JoinHandle<()>,
    rx: mpsc::Receiver<BridgeMessage<T>>,
}

/// Async action node that runs a future on a tokio runtime, with generation-guarded progress
/// reporting and cancellation.
///
/// Wrap it in [`AsyncNodeAdapter`] (or use [`tokio_task`] / [`tokio_action`]) when adding it to a
/// `TreeBuilder` via `node(...)`.
pub struct TokioTaskNode<T: Send + 'static> {
    handle: Handle,
    task: BoxedTask<T>,
    on_message: BoxedMessageHandler<T>,
    generation: u64,
    active: Option<ActiveTask<T>>,
}

impl<T: Send + 'static> TokioTaskNode<T> {
    /// Creates a bridge node.
    ///
    /// The task factory receives a [`TokioTaskReporter`] and a `oneshot::Receiver<()>` that
    /// resolves when the activation is cancelled (halt/drop); use `tokio::select!` with
    /// `&mut cancel_receiver` so cancellation stops the task early. The future's `Ok(status)` must
    /// be a terminal `Success`/`Failure`/`Skipped` (returning `Running` is rejected).
    pub fn new<F, Fut, M>(handle: Handle, mut task: F, on_message: M) -> Self
    where
        F: FnMut(TokioTaskReporter<T>, oneshot::Receiver<()>) -> Fut + Send + 'static,
        Fut: Future<Output = Result<Status, NodeError>> + Send + 'static,
        M: FnMut(&mut dyn NodeContext, T) -> Result<(), NodeError> + Send + 'static,
    {
        Self {
            handle,
            task: Box::new(move |reporter, cancel| Box::pin(task(reporter, cancel))),
            on_message: Box::new(on_message),
            generation: 0,
            active: None,
        }
    }

    fn cancel_active(&mut self) {
        if let Some(active) = self.active.take() {
            if let Some(cancel) = active.cancel {
                let _ = cancel.send(());
            }
            active.join.abort();
            self.generation = self.generation.wrapping_add(1);
        }
    }
}

impl<T: Send + 'static> Drop for TokioTaskNode<T> {
    fn drop(&mut self) {
        self.cancel_active();
    }
}

impl<T: Send + 'static> AsyncActionNode for TokioTaskNode<T> {
    fn start(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.cancel_active();
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        let (tx, rx) = mpsc::channel(REPORT_CHANNEL_CAPACITY);
        let (cancel_tx, cancel_rx) = oneshot::channel();
        let reporter = TokioTaskReporter {
            tx: tx.clone(),
            generation,
        };
        let mut task_future = (self.task)(reporter, cancel_rx);
        let join = self.handle.spawn(async move {
            let result = task_future.as_mut().await;
            let _ = tx.send(BridgeMessage::Done { generation, result }).await;
        });
        self.active = Some(ActiveTask {
            cancel: Some(cancel_tx),
            join,
            rx,
        });
        Ok(())
    }

    fn poll(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let generation = self.generation;
        let mut done: Option<Result<Status, NodeError>> = None;
        let mut callback_error: Option<NodeError> = None;
        if let Some(active) = self.active.as_mut() {
            loop {
                match active.rx.try_recv() {
                    Ok(BridgeMessage::Report {
                        generation: message_generation,
                        payload,
                    }) => {
                        if message_generation != generation {
                            continue;
                        }
                        if let Err(err) = (self.on_message)(ctx, payload) {
                            callback_error = Some(err);
                            break;
                        }
                    }
                    Ok(BridgeMessage::Done {
                        generation: message_generation,
                        result,
                    }) => {
                        if message_generation != generation {
                            continue;
                        }
                        done = Some(result);
                        break;
                    }
                    Err(mpsc::error::TryRecvError::Empty) => break,
                    Err(mpsc::error::TryRecvError::Disconnected) => {
                        done = Some(Err(NodeError::new("tokio task ended without a result")));
                        break;
                    }
                }
            }
        }

        if let Some(err) = callback_error {
            self.cancel_active();
            return Err(err);
        }
        if let Some(result) = done {
            self.active = None;
            return match result {
                Ok(Status::Running) => Err(NodeError::new(
                    "tokio task future returned Running; return Success, Failure, or Skipped",
                )),
                other => other,
            };
        }
        Ok(Status::Running)
    }

    fn cancel(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.cancel_active();
        Ok(())
    }
}

/// Builds an [`AsyncNodeAdapter`] wrapping a tokio task node with progress messages.
///
/// The returned adapter implements `playact2::Node`; attach it with `node(...)`.
pub fn tokio_task<T, F, Fut, M>(
    handle: Handle,
    task: F,
    on_message: M,
) -> AsyncNodeAdapter<TokioTaskNode<T>>
where
    T: Send + 'static,
    F: FnMut(TokioTaskReporter<T>, oneshot::Receiver<()>) -> Fut + Send + 'static,
    Fut: Future<Output = Result<Status, NodeError>> + Send + 'static,
    M: FnMut(&mut dyn NodeContext, T) -> Result<(), NodeError> + Send + 'static,
{
    AsyncNodeAdapter::new(TokioTaskNode::new(handle, task, on_message))
}

/// Builds an [`AsyncNodeAdapter`] wrapping a tokio task node without progress messages.
pub fn tokio_action<F, Fut>(handle: Handle, mut task: F) -> AsyncNodeAdapter<TokioTaskNode<()>>
where
    F: FnMut(oneshot::Receiver<()>) -> Fut + Send + 'static,
    Fut: Future<Output = Result<Status, NodeError>> + Send + 'static,
{
    tokio_task(
        handle,
        move |_reporter, cancel| task(cancel),
        |_, ()| Ok(()),
    )
}
