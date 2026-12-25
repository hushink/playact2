//! Polling file watcher and hot-reload helper for `playact2` XML/config files.
//!
//! Uses only the standard library (no platform-specific watcher dependency). [`FileWatcher`]
//! emits initial content on the first successful poll, then emits only when the file bytes
//! change; repeated read errors are emitted once until the error changes. [`FileWatcher::spawn`]
//! runs polling on a background thread with a [`WatchHandle`] that stops and joins the thread
//! on drop.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// Result of one [`FileWatcher::poll`] call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PollResult {
    /// No change since the previous poll (or the same read error repeated).
    Unchanged,
    /// The file has new bytes since the last successful read (including the initial read).
    Changed(Vec<u8>),
    /// Reading the file failed with a new error message.
    Error(String),
}

/// Event delivered to the callback of [`FileWatcher::spawn`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WatchEvent {
    /// File content changed (also emitted for the initial read).
    Changed { path: PathBuf, content: Vec<u8> },
    /// Reading failed; repeated identical errors are deduplicated.
    Error { path: PathBuf, error: String },
}

/// Polling watcher for one file.
pub struct FileWatcher {
    path: PathBuf,
    last_content: Option<Vec<u8>>,
    last_error: Option<String>,
}

impl FileWatcher {
    /// Creates a watcher for `path`; no file access happens until [`FileWatcher::poll`] or [`FileWatcher::spawn`].
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            last_content: None,
            last_error: None,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Polls the file once and reports whether its content or error state changed.
    pub fn poll(&mut self) -> PollResult {
        match fs::read(&self.path) {
            Ok(content) => {
                self.last_error = None;
                if self.last_content.as_deref() == Some(content.as_slice()) {
                    PollResult::Unchanged
                } else {
                    self.last_content = Some(content.clone());
                    PollResult::Changed(content)
                }
            }
            Err(err) => {
                let message = err.to_string();
                if self.last_error.as_deref() == Some(message.as_str()) {
                    PollResult::Unchanged
                } else {
                    self.last_error = Some(message.clone());
                    PollResult::Error(message)
                }
            }
        }
    }

    /// Spawns a background polling thread delivering [`WatchEvent`]s to `callback`.
    ///
    /// The callback runs once immediately for the initial content/error, then every `interval`
    /// when something changes. Zero intervals are treated as 1 ms to avoid a busy loop.
    pub fn spawn(
        mut self,
        interval: Duration,
        mut callback: impl FnMut(WatchEvent) + Send + 'static,
    ) -> std::io::Result<WatchHandle> {
        let interval = if interval.is_zero() {
            Duration::from_millis(1)
        } else {
            interval
        };
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let join = thread::Builder::new()
            .name("playact2-watch".to_string())
            .spawn(move || {
                loop {
                    match self.poll() {
                        PollResult::Changed(content) => callback(WatchEvent::Changed {
                            path: self.path.clone(),
                            content,
                        }),
                        PollResult::Error(error) => callback(WatchEvent::Error {
                            path: self.path.clone(),
                            error,
                        }),
                        PollResult::Unchanged => {}
                    }
                    match stop_rx.recv_timeout(interval) {
                        Ok(()) | Err(RecvTimeoutError::Disconnected) => break,
                        Err(RecvTimeoutError::Timeout) => {}
                    }
                }
            })?;
        Ok(WatchHandle {
            stop_tx: Some(stop_tx),
            join: Some(join),
        })
    }
}

/// Handle to a background watcher thread; stopping or dropping joins the thread.
pub struct WatchHandle {
    stop_tx: Option<Sender<()>>,
    join: Option<JoinHandle<()>>,
}

impl WatchHandle {
    /// Whether the watcher thread is still running.
    pub fn is_running(&self) -> bool {
        self.join.as_ref().is_some_and(|join| !join.is_finished())
    }

    /// Signals the watcher thread to stop and waits for it to exit.
    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        self.stop_tx.take();
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

impl Drop for WatchHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}
