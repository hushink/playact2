//! Optional loggers and statistics observer for playact2.
//!
//! - [`JsonlLogger`]: writes each `ObserverEvent` as JSON Lines (one `LogLine` per line)
//!   to any `Write + Send` target (file, stdout, test buffer).
//! - [`StatisticsObserver`]: counts tree ticks and per-node state transitions/errors,
//!   queryable after installation into `Tree` through a cloneable [`StatisticsHandle`].

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use playact2::{
    BlackboardChangeKind, EventMeta, NodeId, NodeState, Observer, ObserverEvent, TreeSnapshot,
    ValueView,
};
use serde::{Deserialize, Serialize};

mod audit;
mod btlog;
mod codec;
mod console;
mod minitrace;
mod replay;
#[cfg(feature = "sqlite")]
mod sqlite;
pub use audit::{AuditLogLine, TimestampType, read_audit_jsonl, read_audit_jsonl_file};
pub use btlog::{
    BTLOG_MAGIC, BtLogError, BtLogFile, BtLogTransition, FileLogger2, read_btlog, read_btlog_file,
};
pub use codec::{JsonLogValueCodec, LogValueCodec};
pub use console::StdCoutLogger;
pub use minitrace::MinitraceLogger;
pub use replay::{
    LogNodeError, LogReadError, LogReplay, LogReplayState, read_jsonl, read_jsonl_file,
};
#[cfg(feature = "sqlite")]
pub use sqlite::{SqliteExtraContext, SqliteLogError, SqliteLogger};

// ---------------------------------------------------------------------------
// JSON Lines event log
// ---------------------------------------------------------------------------

/// One log line (`elapsed_us` is microseconds since the logger was created).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LogLine {
    pub elapsed_us: u64,
    pub event: LogEvent,
}

/// Wire log event (one-to-one with core `ObserverEvent`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LogEvent {
    NodeStateChanged {
        node: u32,
        old: LogNodeState,
        new: LogNodeState,
        tick_seq: u64,
    },
    TreeTickStarted {
        sequence: u64,
    },
    TreeTickFinished {
        sequence: u64,
        root_state: LogNodeState,
    },
    BlackboardChanged {
        key: String,
        change: LogBlackboardChange,
    },
    NodeError {
        node: u32,
        message: String,
    },
}

/// Node state enum in the log.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogNodeState {
    #[default]
    Idle,
    Running,
    Success,
    Failure,
    Skipped,
}

impl From<NodeState> for LogNodeState {
    fn from(state: NodeState) -> Self {
        match state {
            NodeState::Idle => LogNodeState::Idle,
            NodeState::Running => LogNodeState::Running,
            NodeState::Success => LogNodeState::Success,
            NodeState::Failure => LogNodeState::Failure,
            NodeState::Skipped => LogNodeState::Skipped,
        }
    }
}

/// Blackboard change in the log.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LogBlackboardChange {
    Written { value: LogValue },
    Removed,
}

/// Log representation of a blackboard value: always includes the type name; primitives and strings include a JSON value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LogValue {
    pub type_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<serde_json::Value>,
}

impl LogValue {
    pub fn from_value_view(view: &ValueView) -> Self {
        Self::from_value_view_with(view, &[])
    }

    fn from_value_view_with(view: &ValueView, codecs: &[Box<dyn LogValueCodec>]) -> Self {
        let encoded = codecs.iter().find_map(|codec| codec.encode(view));
        Self {
            type_name: view.type_name().to_string(),
            value: encoded.or_else(|| primitive_json(view)),
        }
    }
}

fn primitive_json(view: &ValueView) -> Option<serde_json::Value> {
    macro_rules! check {
        ($($ty:ty),* $(,)?) => {
            $(
                if let Some(value) = view.downcast_ref::<$ty>() {
                    return serde_json::to_value(value).ok();
                }
            )*
        };
    }
    check!(bool, String, i8, i16, i32, i64, u8, u16, u32, u64, f32, f64);
    None
}

impl LogEvent {
    /// Converts a core observer event into a log event.
    pub fn from_event(event: &ObserverEvent) -> Self {
        Self::from_event_with(event, &[])
    }

    fn from_event_with(event: &ObserverEvent, codecs: &[Box<dyn LogValueCodec>]) -> Self {
        match event {
            ObserverEvent::NodeStateChanged(change) => LogEvent::NodeStateChanged {
                node: change.node.raw(),
                old: change.old.into(),
                new: change.new.into(),
                tick_seq: change.tick_seq,
            },
            ObserverEvent::TreeTickStarted { sequence } => LogEvent::TreeTickStarted {
                sequence: *sequence,
            },
            ObserverEvent::TreeTickFinished {
                sequence,
                root_state,
            } => LogEvent::TreeTickFinished {
                sequence: *sequence,
                root_state: (*root_state).into(),
            },
            ObserverEvent::BlackboardChanged(change) => LogEvent::BlackboardChanged {
                key: change.key.clone(),
                change: match &change.kind {
                    BlackboardChangeKind::Written(view) => LogBlackboardChange::Written {
                        value: LogValue::from_value_view_with(view, codecs),
                    },
                    BlackboardChangeKind::Removed => LogBlackboardChange::Removed,
                },
            },
            ObserverEvent::NodeError(error) => LogEvent::NodeError {
                node: error.node.raw(),
                message: error.message.clone(),
            },
        }
    }
}

#[derive(Debug, Clone)]
struct RotationState {
    path: PathBuf,
    max_bytes: u64,
    written: u64,
    max_backups: usize,
}

fn backup_path(path: &Path, index: usize) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(format!(".{index}"));
    PathBuf::from(name)
}

fn lock_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(".lock");
    PathBuf::from(name)
}

fn open_lock_file(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(lock_path(path))
}

fn open_file_writer(path: &Path, truncate: bool) -> io::Result<File> {
    if truncate {
        OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(path)?;
    }
    OpenOptions::new().create(true).append(true).open(path)
}

/// Truncates an incomplete trailing line left by a crash or partial write so later appends do not stick new records onto a corrupt line.
fn repair_partial_trailing_line(path: &Path) -> io::Result<()> {
    let meta = match std::fs::metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err),
    };
    let len = meta.len();
    if len == 0 {
        return Ok(());
    }
    let mut file = OpenOptions::new().read(true).write(true).open(path)?;
    file.seek(SeekFrom::End(-1))?;
    let mut last = [0u8; 1];
    file.read_exact(&mut last)?;
    if last[0] == b'\n' {
        return Ok(());
    }
    const CHUNK: u64 = 8192;
    let mut pos = len;
    let mut truncate = 0u64;
    while pos > 0 {
        let start = pos.saturating_sub(CHUNK);
        let mut buf = vec![0u8; (pos - start) as usize];
        file.seek(SeekFrom::Start(start))?;
        file.read_exact(&mut buf)?;
        if let Some(index) = buf.iter().rposition(|byte| *byte == b'\n') {
            truncate = start + index as u64 + 1;
            break;
        }
        pos = start;
    }
    file.set_len(truncate)?;
    Ok(())
}

/// JSON Lines log observer.
pub struct JsonlLogger {
    writer: Box<dyn Write + Send>,
    started: Instant,
    last_error: Option<String>,
    write_failed: bool,
    codecs: Vec<Box<dyn LogValueCodec>>,
    rotation: Option<RotationState>,
    lock_file: Option<File>,
    file_path: Option<PathBuf>,
    enabled: bool,
    show_transition_to_idle: bool,
    timestamp_type: TimestampType,
    audit_metadata: bool,
    first_elapsed: Option<Duration>,
}

impl JsonlLogger {
    /// Writes to any `Write + Send` target (flushes after every event).
    pub fn new<W: Write + Send + 'static>(writer: W) -> Self {
        Self {
            writer: Box::new(writer),
            started: Instant::now(),
            last_error: None,
            write_failed: false,
            codecs: Vec::new(),
            rotation: None,
            lock_file: None,
            file_path: None,
            enabled: true,
            show_transition_to_idle: true,
            timestamp_type: TimestampType::Absolute,
            audit_metadata: false,
            first_elapsed: None,
        }
    }

    /// Enables/disables logging (all events are ignored when disabled).
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// Sets timestamp semantics (defaults to `Absolute`: engine time since tree creation).
    pub fn set_timestamp_type(&mut self, timestamp_type: TimestampType) {
        self.timestamp_type = timestamp_type;
    }

    pub fn timestamp_type(&self) -> TimestampType {
        self.timestamp_type
    }

    /// Whether to log state transitions to `Idle` (defaults to `true`).
    pub fn enable_transition_to_idle(&mut self, enable: bool) {
        self.show_transition_to_idle = enable;
    }

    pub fn shows_transition_to_idle(&self) -> bool {
        self.show_transition_to_idle
    }

    /// Whether to include audit fields such as `tick_duration_us` on each line (defaults to `false`, keeping the existing JSONL line format).
    pub fn set_audit_metadata(&mut self, audit_metadata: bool) {
        self.audit_metadata = audit_metadata;
    }

    pub fn with_audit_metadata(mut self, audit_metadata: bool) -> Self {
        self.audit_metadata = audit_metadata;
        self
    }

    pub fn audit_metadata(&self) -> bool {
        self.audit_metadata
    }

    fn timestamp_us(&mut self, meta: &EventMeta) -> u64 {
        let elapsed = match self.timestamp_type {
            TimestampType::Absolute => meta.elapsed,
            TimestampType::Relative => {
                let first = *self.first_elapsed.get_or_insert(meta.elapsed);
                meta.elapsed.saturating_sub(first)
            }
        };
        elapsed.as_micros().min(u64::MAX as u128) as u64
    }

    /// Appends a custom blackboard value codec; codecs are called in registration order and the first one returning `Some` wins.
    pub fn with_value_codec<C>(mut self, codec: C) -> Self
    where
        C: LogValueCodec + 'static,
    {
        self.codecs.push(Box::new(codec));
        self
    }

    /// Registers a serde JSON-based codec for type `T`.
    pub fn with_json_value_codec<T>(self) -> Self
    where
        T: Send + Sync + 'static + Serialize,
    {
        self.with_value_codec(JsonLogValueCodec::<T>::new())
    }

    /// Writes to a file (creating/overwriting it if absent); uses a `<path>.lock` file for cross-process mutual exclusion.
    pub fn to_file(path: impl AsRef<Path>) -> io::Result<Self> {
        let path = path.as_ref();
        let lock_file = open_lock_file(path)?;
        lock_file.lock()?;
        let opened = open_file_writer(path, true);
        let unlocked = lock_file.unlock();
        let file = opened?;
        unlocked?;
        let mut logger = Self::new(file);
        logger.lock_file = Some(lock_file);
        logger.file_path = Some(path.to_path_buf());
        Ok(logger)
    }

    /// Appends to a file (creating it if absent), preserving existing log lines; uses a `<path>.lock` file for cross-process mutual exclusion.
    pub fn append_file(path: impl AsRef<Path>) -> io::Result<Self> {
        let path = path.as_ref();
        let lock_file = open_lock_file(path)?;
        lock_file.lock()?;
        let opened = repair_partial_trailing_line(path).and_then(|_| open_file_writer(path, false));
        let unlocked = lock_file.unlock();
        let file = opened?;
        unlocked?;
        let mut logger = Self::new(file);
        logger.lock_file = Some(lock_file);
        logger.file_path = Some(path.to_path_buf());
        Ok(logger)
    }

    /// Writes to a file that rotates by size keeping a single backup (`max_bytes` must be greater than 0; equivalent to `to_rotating_file_with_backups(..., 1)`).
    pub fn to_rotating_file(path: impl AsRef<Path>, max_bytes: u64) -> io::Result<Self> {
        Self::to_rotating_file_with_backups(path, max_bytes, 1)
    }

    /// Writes to a file that rotates by size (creating/overwriting it if absent; `max_bytes` and `max_backups` must be greater than 0).
    ///
    /// Rotates when appending the next line would exceed `max_bytes` and the current file is non-empty: the oldest backup `<path>.{max_backups}` is deleted,
    /// `<path>.{i}` is renamed to `<path>.{i+1}` in order, the current file is renamed to `<path>.1`, then `<path>` is recreated and the line is written to it;
    /// a single line over the limit is still written alone to an empty file and rotated on the next write.
    pub fn to_rotating_file_with_backups(
        path: impl AsRef<Path>,
        max_bytes: u64,
        max_backups: usize,
    ) -> io::Result<Self> {
        if max_bytes == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "max_bytes must be greater than 0",
            ));
        }
        if max_backups == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "max_backups must be greater than 0",
            ));
        }
        let path = path.as_ref().to_path_buf();
        let lock_file = open_lock_file(&path)?;
        lock_file.lock()?;
        let opened = open_file_writer(&path, true);
        let unlocked = lock_file.unlock();
        let file = opened?;
        unlocked?;
        let mut logger = Self::new(file);
        logger.rotation = Some(RotationState {
            path: path.clone(),
            max_bytes,
            written: 0,
            max_backups,
        });
        logger.lock_file = Some(lock_file);
        logger.file_path = Some(path);
        Ok(logger)
    }

    fn rotate(&mut self, rotation: &RotationState) -> io::Result<()> {
        self.writer.flush()?;
        let permissions = std::fs::metadata(&rotation.path)
            .ok()
            .map(|meta| meta.permissions());
        let oldest = backup_path(&rotation.path, rotation.max_backups);
        if oldest.exists() {
            std::fs::remove_file(&oldest)?;
        }
        for index in (1..rotation.max_backups).rev() {
            let from = backup_path(&rotation.path, index);
            if from.exists() {
                std::fs::rename(&from, backup_path(&rotation.path, index + 1))?;
            }
        }
        std::fs::rename(&rotation.path, backup_path(&rotation.path, 1))?;
        let file = open_file_writer(&rotation.path, true)?;
        if let Some(permissions) = permissions {
            let _ = std::fs::set_permissions(&rotation.path, permissions);
        }
        self.writer = Box::new(file);
        if let Some(state) = &mut self.rotation {
            state.written = 0;
        }
        Ok(())
    }

    fn reopen_file_path(&mut self) -> io::Result<()> {
        let Some(path) = self.file_path.clone() else {
            return Ok(());
        };
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        if let Some(rotation) = &mut self.rotation {
            rotation.written = file
                .metadata()
                .map(|meta| meta.len())
                .unwrap_or(rotation.written);
        }
        self.writer = Box::new(file);
        Ok(())
    }

    /// Writes to standard output.
    pub fn stdout() -> Self {
        Self::new(io::stdout())
    }

    /// Most recent write/serialization error (`Observer` callbacks cannot return errors, so it is recorded here).
    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    /// Manually flushes the underlying writer.
    pub fn flush(&mut self) -> io::Result<()> {
        let lock_result = match &self.lock_file {
            Some(file) => file.lock(),
            None => Ok(()),
        };
        lock_result?;
        let result = self.writer.flush();
        if let Some(file) = &self.lock_file {
            let _ = file.unlock();
        }
        result
    }

    fn write_line_locked(&mut self, text: &str, line_len: u64) -> io::Result<()> {
        if text.len() > replay::MAX_LOG_LINE_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "log line exceeds maximum length {} bytes",
                    replay::MAX_LOG_LINE_BYTES
                ),
            ));
        }
        self.reopen_file_path()?;
        if let Some(rotation) = self.rotation.clone()
            && rotation.written > 0
            && rotation.written.saturating_add(line_len) > rotation.max_bytes
        {
            self.rotate(&rotation)?;
        }
        let mut line = Vec::with_capacity(text.len() + 1);
        line.extend_from_slice(text.as_bytes());
        line.push(b'\n');
        self.writer.write_all(&line)?;
        self.writer.flush()?;
        if let Some(rotation) = &mut self.rotation {
            rotation.written = rotation.written.saturating_add(line_len);
        }
        Ok(())
    }
}

impl Observer for JsonlLogger {
    fn on_event(&mut self, event: &ObserverEvent) {
        let meta = EventMeta {
            timestamp: Instant::now(),
            elapsed: self.started.elapsed(),
            tick_duration: None,
        };
        self.on_event_with_meta(event, &meta);
    }

    fn on_event_with_meta(&mut self, event: &ObserverEvent, meta: &EventMeta) {
        if !self.enabled || self.write_failed {
            return;
        }
        if let ObserverEvent::NodeStateChanged(change) = event
            && change.new == NodeState::Idle
            && !self.show_transition_to_idle
        {
            return;
        }
        let elapsed_us = self.timestamp_us(meta);
        let tick_duration_us = meta
            .tick_duration
            .map(|duration| duration.as_micros().min(u64::MAX as u128) as u64);
        let event = LogEvent::from_event_with(event, &self.codecs);
        let text = if self.audit_metadata {
            let line = AuditLogLine {
                elapsed_us,
                tick_duration_us,
                event,
            };
            serde_json::to_string(&line)
        } else {
            let line = LogLine { elapsed_us, event };
            serde_json::to_string(&line)
        };
        let text = match text {
            Ok(text) => text,
            Err(err) => {
                self.last_error = Some(err.to_string());
                return;
            }
        };
        let line_len = text.len() as u64 + 1;
        let lock_result = match &self.lock_file {
            Some(file) => file.lock(),
            None => Ok(()),
        };
        if let Err(err) = lock_result {
            self.last_error = Some(err.to_string());
            return;
        }
        let result = self.write_line_locked(&text, line_len);
        if let Some(file) = &self.lock_file {
            let _ = file.unlock();
        }
        if let Err(err) = result {
            self.last_error = Some(err.to_string());
            self.write_failed = true;
        }
    }

    fn flush(&mut self) {
        if let Err(err) = JsonlLogger::flush(self) {
            self.last_error = Some(err.to_string());
        }
    }
}

// ---------------------------------------------------------------------------
// Statistics observer
// ---------------------------------------------------------------------------

/// Cumulative statistics for a single node.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeStatistics {
    pub running: u64,
    pub success: u64,
    pub failure: u64,
    pub skipped: u64,
    pub errors: u64,
    /// Status after the most recent state transition (including `Idle`).
    pub current_status: LogNodeState,
    /// Result of the most recent terminal state (updated only by `Success`/`Failure`; initially `Idle`).
    pub last_result: LogNodeState,
    /// Number of state transitions (excluding transitions to `Idle`).
    pub transitions_count: u64,
    /// Engine clock time at the most recent state transition (since tree creation).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_timestamp: Option<Duration>,
}

impl NodeStatistics {
    fn record_state(&mut self, state: NodeState, timestamp: Option<Duration>) {
        let state = LogNodeState::from(state);
        self.current_status = state;
        self.last_timestamp = timestamp;
        match state {
            LogNodeState::Idle => {}
            LogNodeState::Running => self.running += 1,
            LogNodeState::Success => self.success += 1,
            LogNodeState::Failure => self.failure += 1,
            LogNodeState::Skipped => self.skipped += 1,
        }
        if state != LogNodeState::Idle {
            self.transitions_count += 1;
        }
        if matches!(state, LogNodeState::Success | LogNodeState::Failure) {
            self.last_result = state;
        }
    }
}

/// Cumulative statistics for the whole tree (and all nodes seen so far).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TreeStatistics {
    pub ticks_started: u64,
    pub ticks_finished: u64,
    pub nodes: BTreeMap<u32, NodeStatistics>,
}

#[derive(Default)]
struct StatisticsState {
    stats: TreeStatistics,
    path_to_uid: BTreeMap<String, u32>,
    uid_to_path: BTreeMap<u32, String>,
}

impl StatisticsState {
    fn reset(&mut self) {
        self.stats = TreeStatistics::default();
    }

    fn get_by_path(&self, path: &str) -> Option<NodeStatistics> {
        let uid = self.path_to_uid.get(path)?;
        self.stats.nodes.get(uid).cloned()
    }

    fn get_by_uid(&self, uid: NodeId) -> Option<NodeStatistics> {
        self.stats.nodes.get(&uid.raw()).cloned()
    }
}

/// Handle for querying statistics across threads (cloneable).
#[derive(Clone)]
pub struct StatisticsHandle {
    inner: Arc<Mutex<StatisticsState>>,
}

impl StatisticsHandle {
    /// Current statistics snapshot.
    pub fn stats(&self) -> TreeStatistics {
        self.inner.lock().unwrap().stats.clone()
    }

    /// Current statistics snapshot (alias for `stats()`).
    pub fn statistics(&self) -> TreeStatistics {
        self.stats()
    }

    /// Resets statistics to zero (preserving node path mappings).
    pub fn reset(&self) {
        self.inner.lock().unwrap().reset();
    }

    /// Resets statistics to zero (alias for `reset()`).
    pub fn reset_statistics(&self) {
        self.reset();
    }

    pub fn path_to_uid(&self, path: &str) -> Option<NodeId> {
        self.inner
            .lock()
            .unwrap()
            .path_to_uid
            .get(path)
            .copied()
            .map(NodeId::new)
    }

    pub fn uid_to_path(&self, uid: NodeId) -> Option<String> {
        self.inner
            .lock()
            .unwrap()
            .uid_to_path
            .get(&uid.raw())
            .cloned()
    }

    pub fn get_statistics_by_path(&self, path: &str) -> Option<NodeStatistics> {
        self.inner.lock().unwrap().get_by_path(path)
    }

    pub fn get_statistics_by_uid(&self, uid: NodeId) -> Option<NodeStatistics> {
        self.inner.lock().unwrap().get_by_uid(uid)
    }
}

/// Statistics observer: accumulates tree tick counts and node state-transition/error counts.
#[derive(Clone)]
pub struct StatisticsObserver {
    inner: Arc<Mutex<StatisticsState>>,
}

impl StatisticsObserver {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(StatisticsState::default())),
        }
    }

    /// Gets a handle that can be queried across threads (still queryable after installation into `Tree`).
    pub fn handle(&self) -> StatisticsHandle {
        StatisticsHandle {
            inner: Arc::clone(&self.inner),
        }
    }

    /// Current statistics snapshot.
    pub fn stats(&self) -> TreeStatistics {
        self.inner.lock().unwrap().stats.clone()
    }

    /// Current statistics snapshot (alias for `stats()`).
    pub fn statistics(&self) -> TreeStatistics {
        self.stats()
    }

    /// Resets statistics to zero (preserving node path mappings).
    pub fn reset_statistics(&self) {
        self.inner.lock().unwrap().reset();
    }

    pub fn path_to_uid(&self, path: &str) -> Option<NodeId> {
        self.inner
            .lock()
            .unwrap()
            .path_to_uid
            .get(path)
            .copied()
            .map(NodeId::new)
    }

    pub fn uid_to_path(&self, uid: NodeId) -> Option<String> {
        self.inner
            .lock()
            .unwrap()
            .uid_to_path
            .get(&uid.raw())
            .cloned()
    }

    pub fn get_statistics_by_path(&self, path: &str) -> Option<NodeStatistics> {
        self.inner.lock().unwrap().get_by_path(path)
    }

    pub fn get_statistics_by_uid(&self, uid: NodeId) -> Option<NodeStatistics> {
        self.inner.lock().unwrap().get_by_uid(uid)
    }

    /// Consumes the observer to get statistics (returns a clone if handles still exist).
    pub fn into_stats(self) -> TreeStatistics {
        match Arc::try_unwrap(self.inner) {
            Ok(mutex) => mutex.into_inner().unwrap().stats,
            Err(inner) => inner.lock().unwrap().stats.clone(),
        }
    }
}

impl Default for StatisticsObserver {
    fn default() -> Self {
        Self::new()
    }
}

impl Observer for StatisticsObserver {
    fn on_event(&mut self, event: &ObserverEvent) {
        let meta = EventMeta {
            timestamp: Instant::now(),
            elapsed: Duration::ZERO,
            tick_duration: None,
        };
        self.on_event_with_meta(event, &meta);
    }

    fn on_event_with_meta(&mut self, event: &ObserverEvent, meta: &EventMeta) {
        let mut state = self.inner.lock().unwrap();
        match event {
            ObserverEvent::TreeTickStarted { .. } => state.stats.ticks_started += 1,
            ObserverEvent::TreeTickFinished { .. } => state.stats.ticks_finished += 1,
            ObserverEvent::NodeStateChanged(change) => {
                state
                    .stats
                    .nodes
                    .entry(change.node.raw())
                    .or_default()
                    .record_state(change.new, Some(meta.elapsed));
            }
            ObserverEvent::NodeError(error) => {
                state
                    .stats
                    .nodes
                    .entry(error.node.raw())
                    .or_default()
                    .errors += 1;
            }
            ObserverEvent::BlackboardChanged(_) => {}
        }
    }

    fn on_tree_snapshot(&mut self, snapshot: &TreeSnapshot) {
        let mut state = self.inner.lock().unwrap();
        state.path_to_uid.clear();
        state.uid_to_path.clear();
        for node in &snapshot.nodes {
            let uid = node.id.raw();
            state
                .path_to_uid
                .entry(node.full_path.clone())
                .or_insert(uid);
            state.uid_to_path.insert(uid, node.full_path.clone());
        }
    }
}
