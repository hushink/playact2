//! playact2 可选日志器与统计观察者。
//!
//! - [`JsonlLogger`]：把 `ObserverEvent` 逐条写成 JSON Lines（每行一条 `LogLine`），
//!   可写入任意 `Write + Send` 目标（文件、stdout、测试缓冲）。
//! - [`StatisticsObserver`]：统计树 tick 次数与各节点状态转换/错误次数，
//!   通过可 Clone 的 [`StatisticsHandle`] 在安装进 `Tree` 后查询。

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
// JSON Lines 事件日志
// ---------------------------------------------------------------------------

/// 一行日志（`elapsed_us` 为自 logger 创建以来的微秒数）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LogLine {
    pub elapsed_us: u64,
    pub event: LogEvent,
}

/// 线上日志事件（与核心 `ObserverEvent` 一一对应）。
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

/// 日志中的节点状态枚举。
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

/// 日志中的黑板变更。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LogBlackboardChange {
    Written { value: LogValue },
    Removed,
}

/// 黑板值的日志表示：始终带类型名；原始类型与字符串附带 JSON 值。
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
    /// 将核心观察者事件转换为日志事件。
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

/// 丢弃崩溃或部分写入留下的不完整尾行，避免后续追加把新记录粘在坏行后面。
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

/// JSON Lines 日志观察者。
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
    /// 写入任意 `Write + Send` 目标（每条事件立即 flush）。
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

    /// 启用/禁用日志记录（禁用后忽略所有事件）。
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// 设置时间戳语义（默认 `Absolute`：自树创建起的引擎耗时）。
    pub fn set_timestamp_type(&mut self, timestamp_type: TimestampType) {
        self.timestamp_type = timestamp_type;
    }

    pub fn timestamp_type(&self) -> TimestampType {
        self.timestamp_type
    }

    /// 是否记录转换到 `Idle` 的状态事件（默认 `true`）。
    pub fn enable_transition_to_idle(&mut self, enable: bool) {
        self.show_transition_to_idle = enable;
    }

    pub fn shows_transition_to_idle(&self) -> bool {
        self.show_transition_to_idle
    }

    /// 是否在每行附带 `tick_duration_us` 等审计字段（默认 `false`，保持既有 JSONL 行格式）。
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

    /// 追加自定义黑板值编码器；按注册顺序调用，首个返回 `Some` 的 codec 生效。
    pub fn with_value_codec<C>(mut self, codec: C) -> Self
    where
        C: LogValueCodec + 'static,
    {
        self.codecs.push(Box::new(codec));
        self
    }

    /// 为类型 `T` 注册基于 serde JSON 的编码器。
    pub fn with_json_value_codec<T>(self) -> Self
    where
        T: Send + Sync + 'static + Serialize,
    {
        self.with_value_codec(JsonLogValueCodec::<T>::new())
    }

    /// 写入文件（不存在则创建/覆盖）；通过 `<path>.lock` 文件做跨进程互斥。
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

    /// 追加写入文件（不存在则创建），保留已有日志行；通过 `<path>.lock` 文件做跨进程互斥。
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

    /// 写入按大小单备份轮转的文件（`max_bytes` 必须大于 0；等价于 `to_rotating_file_with_backups(..., 1)`）。
    pub fn to_rotating_file(path: impl AsRef<Path>, max_bytes: u64) -> io::Result<Self> {
        Self::to_rotating_file_with_backups(path, max_bytes, 1)
    }

    /// 写入按大小轮转的文件（不存在则创建/覆盖；`max_bytes` 与 `max_backups` 必须大于 0）。
    ///
    /// 当追加下一行会超过 `max_bytes` 且当前文件非空时轮转：最旧备份 `<path>.{max_backups}` 被删除，
    /// `<path>.{i}` 依次改名到 `<path>.{i+1}`，当前文件改名为 `<path>.1`，再重建 `<path>` 写入该行；
    /// 单行超过上限时仍单独写入空文件后下次轮转。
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

    /// 写入标准输出。
    pub fn stdout() -> Self {
        Self::new(io::stdout())
    }

    /// 最近一次写入/序列化错误（`Observer` 回调不能返回错误，因此在此记录）。
    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    /// 手动 flush 底层 writer。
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
// 统计观察者
// ---------------------------------------------------------------------------

/// 单个节点的累计统计。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeStatistics {
    pub running: u64,
    pub success: u64,
    pub failure: u64,
    pub skipped: u64,
    pub errors: u64,
    /// 最近一次状态转换后的状态（含 `Idle`）。
    pub current_status: LogNodeState,
    /// 最近一次终态结果（仅 `Success`/`Failure` 更新；初始为 `Idle`）。
    pub last_result: LogNodeState,
    /// 状态转换次数（不含转换到 `Idle`）。
    pub transitions_count: u64,
    /// 最近一次状态转换时的引擎时钟时间（自树创建起）。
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

/// 整棵树（及所有已出现节点）的累计统计。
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

/// 可跨线程查询统计的句柄（可 Clone）。
#[derive(Clone)]
pub struct StatisticsHandle {
    inner: Arc<Mutex<StatisticsState>>,
}

impl StatisticsHandle {
    /// 当前统计快照。
    pub fn stats(&self) -> TreeStatistics {
        self.inner.lock().unwrap().stats.clone()
    }

    /// 当前统计快照（`stats()` 的别名）。
    pub fn statistics(&self) -> TreeStatistics {
        self.stats()
    }

    /// 清零统计（保留节点路径映射）。
    pub fn reset(&self) {
        self.inner.lock().unwrap().reset();
    }

    /// 清零统计（`reset()` 的别名）。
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

/// 统计观察者：累计树 tick 计数与节点状态转换/错误计数。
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

    /// 获取可跨线程查询的句柄（安装进 `Tree` 后仍可查询）。
    pub fn handle(&self) -> StatisticsHandle {
        StatisticsHandle {
            inner: Arc::clone(&self.inner),
        }
    }

    /// 当前统计快照。
    pub fn stats(&self) -> TreeStatistics {
        self.inner.lock().unwrap().stats.clone()
    }

    /// 当前统计快照（`stats()` 的别名）。
    pub fn statistics(&self) -> TreeStatistics {
        self.stats()
    }

    /// 清零统计（保留节点路径映射）。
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

    /// 消费观察者得到统计（若还有句柄存在则返回克隆）。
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
