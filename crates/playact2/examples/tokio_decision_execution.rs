//! Safe tokio-based decision/execution separation example.
//!
//! Safety rules demonstrated:
//! - The host owns the tokio runtime and injects its `Handle`; the tick thread never relies on implicit runtime context.
//! - Background tasks never touch the blackboard; they only send generation-tagged messages over a channel.
//! - `start` creates a fresh activation (new channel + cancellation channel); `poll` drains non-blocking with `try_recv`
//!   and rejects stale generation messages; `cancel` signals + aborts the task and drops the old receiver.
//! - The host loop drives ticks with non-blocking async sleeps, so `tick_once()` stays fast and never awaits.
//!
//! Run: `cargo run -p playact2 --example tokio_decision_execution`

use std::time::Duration;

use playact2::*;
use tokio::runtime::Handle;
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

const PROGRESS_KEY: &str = "progress";
const LOADED_KEY: &str = "loaded";
const ABORT_KEY: &str = "abort";
const RESULT_KEY: &str = "result";

struct DownloadMessage {
    generation: u64,
    progress: u32,
    done: Option<Result<(), String>>,
}

struct ActiveTask {
    cancel: oneshot::Sender<()>,
    join: JoinHandle<()>,
    rx: mpsc::Receiver<DownloadMessage>,
}

/// Bridge node: owns a tokio task activation and exposes only non-blocking progress to the tree.
pub struct TokioDownload {
    handle: Handle,
    generation: u64,
    active: Option<ActiveTask>,
}

impl TokioDownload {
    pub fn new(handle: Handle) -> Self {
        Self {
            handle,
            generation: 0,
            active: None,
        }
    }

    fn cancel_active(&mut self) {
        if let Some(active) = self.active.take() {
            let _ = active.cancel.send(());
            active.join.abort();
            self.generation = self.generation.wrapping_add(1);
        }
    }
}

impl Drop for TokioDownload {
    fn drop(&mut self) {
        self.cancel_active();
    }
}

impl AsyncActionNode for TokioDownload {
    fn start(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.cancel_active();
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        let (tx, rx) = mpsc::channel(16);
        let (cancel_tx, mut cancel_rx) = oneshot::channel();

        let join = self.handle.spawn(async move {
            for step in 1..=5u32 {
                tokio::select! {
                    _ = &mut cancel_rx => return,
                    _ = tokio::time::sleep(Duration::from_millis(80)) => {}
                }
                let progress = step * 20;
                if tx
                    .send(DownloadMessage {
                        generation,
                        progress,
                        done: None,
                    })
                    .await
                    .is_err()
                {
                    return;
                }
            }
            let _ = tx
                .send(DownloadMessage {
                    generation,
                    progress: 100,
                    done: Some(Ok(())),
                })
                .await;
        });

        self.active = Some(ActiveTask {
            cancel: cancel_tx,
            join,
            rx,
        });
        ctx.blackboard_mut()
            .set(&Key::<u32>::new(PROGRESS_KEY), 0)?;
        Ok(())
    }

    fn poll(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let generation = self.generation;
        let mut finished = None;
        if let Some(active) = self.active.as_mut() {
            loop {
                match active.rx.try_recv() {
                    Ok(message) => {
                        if message.generation != generation {
                            continue; // stale result from an older activation
                        }
                        ctx.blackboard_mut()
                            .set(&Key::<u32>::new(PROGRESS_KEY), message.progress)?;
                        if let Some(outcome) = message.done {
                            finished = Some(outcome);
                            break;
                        }
                    }
                    Err(mpsc::error::TryRecvError::Empty) => break,
                    Err(mpsc::error::TryRecvError::Disconnected) => {
                        finished = Some(Err("tokio task ended without a result".to_string()));
                        break;
                    }
                }
            }
        }

        match finished {
            Some(Ok(())) => {
                self.active = None;
                ctx.blackboard_mut()
                    .set(&Key::<bool>::new(LOADED_KEY), true)?;
                Ok(Status::Success)
            }
            Some(Err(message)) => {
                self.active = None;
                Err(NodeError::new(message))
            }
            None => Ok(Status::Running),
        }
    }

    fn cancel(&mut self, ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.cancel_active();
        ctx.blackboard_mut()
            .set(&Key::<u32>::new(PROGRESS_KEY), 0)?;
        Ok(())
    }
}

/// Decision tree: higher-priority `urgent_abort` branch preempts the running download branch.
pub fn decision_tree(handle: Handle) -> NodeBuilder {
    reactive_fallback()
        .named("decide")
        .child(
            seq()
                .named("urgent_abort")
                .child(condition_fn("abort_requested", |ctx| {
                    let abort = ctx
                        .blackboard()
                        .get(&Key::<bool>::new(ABORT_KEY))?
                        .unwrap_or(false);
                    Ok(if abort {
                        Status::Success
                    } else {
                        Status::Failure
                    })
                }))
                .child(action_fn("apply_abort", |ctx| {
                    ctx.blackboard_mut()
                        .set(&Key::<String>::new(RESULT_KEY), "aborted".to_string())?;
                    Ok(Status::Success)
                })),
        )
        .child(
            seq()
                .named("fetch")
                .child(condition_fn("needs_download", |ctx| {
                    let loaded = ctx
                        .blackboard()
                        .get(&Key::<bool>::new(LOADED_KEY))?
                        .unwrap_or(false);
                    let abort = ctx
                        .blackboard()
                        .get(&Key::<bool>::new(ABORT_KEY))?
                        .unwrap_or(false);
                    Ok(if !loaded && !abort {
                        Status::Success
                    } else {
                        Status::Failure
                    })
                }))
                .child(
                    node(AsyncNodeAdapter::new(TokioDownload::new(handle))).named("tokio_download"),
                )
                .child(action_fn("apply_download", |ctx| {
                    let progress = ctx
                        .blackboard()
                        .get(&Key::<u32>::new(PROGRESS_KEY))?
                        .unwrap_or(0);
                    ctx.blackboard_mut().set(
                        &Key::<String>::new(RESULT_KEY),
                        format!("downloaded ({progress}%)"),
                    )?;
                    Ok(Status::Success)
                })),
        )
}

fn read_u32(tree: &Tree, key: &str) -> u32 {
    tree.blackboard()
        .get(&Key::<u32>::new(key.to_string()))
        .ok()
        .flatten()
        .unwrap_or(0)
}

fn read_string(tree: &Tree, key: &str) -> String {
    tree.blackboard()
        .get(&Key::<String>::new(key.to_string()))
        .ok()
        .flatten()
        .unwrap_or_default()
}

fn initial_blackboard() -> Blackboard {
    let mut bb = Blackboard::new();
    bb.set(&Key::<bool>::new(LOADED_KEY), false).unwrap();
    bb.set(&Key::<bool>::new(ABORT_KEY), false).unwrap();
    bb.set(&Key::<u32>::new(PROGRESS_KEY), 0).unwrap();
    bb.set(&Key::<String>::new(RESULT_KEY), String::new())
        .unwrap();
    bb
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()?;
    let handle = runtime.handle().clone();
    runtime.block_on(run_demo(handle))
}

async fn run_demo(handle: Handle) -> Result<(), Box<dyn std::error::Error>> {
    let mut tree = TreeBuilder::new()
        .with_blackboard(initial_blackboard())
        .build(decision_tree(handle))?;

    let mut tick = 0u32;
    let mut abort_sent = false;
    println!("phase 1: start background download, then preempt it with abort=true");
    loop {
        tick += 1;
        let state = tree.tick_once()?;
        let progress = read_u32(&tree, PROGRESS_KEY);
        println!(
            "tick {tick:>2}: state={state:?}, progress={progress:>3}%, result={:?}",
            read_string(&tree, RESULT_KEY)
        );
        if !abort_sent && progress >= 40 {
            tree.blackboard_mut()
                .set(&Key::<bool>::new(ABORT_KEY), true)?;
            println!("[host] abort=true (preempt running download)");
            abort_sent = true;
        }
        if abort_sent && state != NodeState::Running {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert_eq!(read_string(&tree, RESULT_KEY), "aborted");
    assert_eq!(read_u32(&tree, PROGRESS_KEY), 0);

    tokio::time::sleep(Duration::from_millis(150)).await;
    println!(
        "[host] waited 150ms; cancelled worker cannot write back: progress={} result={:?}",
        read_u32(&tree, PROGRESS_KEY),
        read_string(&tree, RESULT_KEY)
    );
    assert_eq!(read_string(&tree, RESULT_KEY), "aborted");
    assert_eq!(read_u32(&tree, PROGRESS_KEY), 0);

    tree.blackboard_mut()
        .set(&Key::<bool>::new(ABORT_KEY), false)?;
    println!("phase 2: clear abort, start a fresh activation and complete it");
    loop {
        tick += 1;
        let state = tree.tick_once()?;
        let progress = read_u32(&tree, PROGRESS_KEY);
        println!(
            "tick {tick:>2}: state={state:?}, progress={progress:>3}%, result={:?}",
            read_string(&tree, RESULT_KEY)
        );
        if state != NodeState::Running {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert_eq!(read_u32(&tree, PROGRESS_KEY), 100);
    assert_eq!(read_string(&tree, RESULT_KEY), "downloaded (100%)");
    println!("done: tokio task completed without blocking any tick");
    Ok(())
}
