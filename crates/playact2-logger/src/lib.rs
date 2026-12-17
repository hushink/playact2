//! playact2 可选日志器与统计观察者。
//!
//! - [`JsonlLogger`]：把 `ObserverEvent` 逐条写成 JSON Lines（每行一条 `LogLine`），
//!   可写入任意 `Write + Send` 目标（文件、stdout、测试缓冲）。
//! - [`StatisticsObserver`]：统计树 tick 次数与各节点状态转换/错误次数，
//!   通过可 Clone 的 [`StatisticsHandle`] 在安装进 `Tree` 后查询。

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use playact2::{BlackboardChangeKind, NodeState, Observer, ObserverEvent, ValueView};
use serde::{Deserialize, Serialize};

mod codec;
mod replay;
pub use codec::{JsonLogValueCodec, LogValueCodec};
pub use replay::{
    LogNodeError, LogReadError, LogReplay, LogReplayState, read_jsonl, read_jsonl_file,
};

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

/// JSON Lines 日志观察者。
pub struct JsonlLogger {
    writer: Box<dyn Write + Send>,
    started: Instant,
    last_error: Option<String>,
    codecs: Vec<Box<dyn LogValueCodec>>,
    rotation: Option<RotationState>,
    lock_file: Option<File>,
}

impl JsonlLogger {
    /// 写入任意 `Write + Send` 目标（每条事件立即 flush）。
    pub fn new<W: Write + Send + 'static>(writer: W) -> Self {
        Self {
            writer: Box::new(writer),
            started: Instant::now(),
            last_error: None,
            codecs: Vec::new(),
            rotation: None,
            lock_file: None,
        }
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
        let opened = File::create(path);
        let unlocked = lock_file.unlock();
        let file = opened?;
        unlocked?;
        let mut logger = Self::new(file);
        logger.lock_file = Some(lock_file);
        Ok(logger)
    }

    /// 追加写入文件（不存在则创建），保留已有日志行；通过 `<path>.lock` 文件做跨进程互斥。
    pub fn append_file(path: impl AsRef<Path>) -> io::Result<Self> {
        let path = path.as_ref();
        let lock_file = open_lock_file(path)?;
        lock_file.lock()?;
        let opened = OpenOptions::new().create(true).append(true).open(path);
        let unlocked = lock_file.unlock();
        let file = opened?;
        unlocked?;
        let mut logger = Self::new(file);
        logger.lock_file = Some(lock_file);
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
        let opened = File::create(&path);
        let unlocked = lock_file.unlock();
        let file = opened?;
        unlocked?;
        let mut logger = Self::new(file);
        logger.rotation = Some(RotationState {
            path,
            max_bytes,
            written: 0,
            max_backups,
        });
        logger.lock_file = Some(lock_file);
        Ok(logger)
    }

    fn rotate(&mut self, rotation: &RotationState) -> io::Result<()> {
        self.writer.flush()?;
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
        self.writer = Box::new(File::create(&rotation.path)?);
        if let Some(state) = &mut self.rotation {
            state.written = 0;
        }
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
        if let Some(rotation) = self.rotation.clone()
            && rotation.written > 0
            && rotation.written + line_len > rotation.max_bytes
        {
            self.rotate(&rotation)?;
        }
        self.writer.write_all(text.as_bytes())?;
        self.writer.write_all(b"\n")?;
        self.writer.flush()?;
        if let Some(rotation) = &mut self.rotation {
            rotation.written += line_len;
        }
        Ok(())
    }
}

impl Observer for JsonlLogger {
    fn on_event(&mut self, event: &ObserverEvent) {
        let elapsed = self.started.elapsed().as_micros().min(u64::MAX as u128) as u64;
        let line = LogLine {
            elapsed_us: elapsed,
            event: LogEvent::from_event_with(event, &self.codecs),
        };
        let text = match serde_json::to_string(&line) {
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
}

impl NodeStatistics {
    fn record_state(&mut self, state: NodeState) {
        let state = LogNodeState::from(state);
        self.current_status = state;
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

/// 可跨线程查询统计的句柄（可 Clone）。
#[derive(Clone)]
pub struct StatisticsHandle {
    inner: Arc<Mutex<TreeStatistics>>,
}

impl StatisticsHandle {
    /// 当前统计快照。
    pub fn stats(&self) -> TreeStatistics {
        self.inner.lock().unwrap().clone()
    }

    /// 清零统计。
    pub fn reset(&self) {
        *self.inner.lock().unwrap() = TreeStatistics::default();
    }
}

/// 统计观察者：累计树 tick 计数与节点状态转换/错误计数。
#[derive(Clone)]
pub struct StatisticsObserver {
    inner: Arc<Mutex<TreeStatistics>>,
}

impl StatisticsObserver {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(TreeStatistics::default())),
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
        self.inner.lock().unwrap().clone()
    }

    /// 消费观察者得到统计（若还有句柄存在则返回克隆）。
    pub fn into_stats(self) -> TreeStatistics {
        match Arc::try_unwrap(self.inner) {
            Ok(mutex) => mutex.into_inner().unwrap(),
            Err(inner) => inner.lock().unwrap().clone(),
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
        let mut stats = self.inner.lock().unwrap();
        match event {
            ObserverEvent::TreeTickStarted { .. } => stats.ticks_started += 1,
            ObserverEvent::TreeTickFinished { .. } => stats.ticks_finished += 1,
            ObserverEvent::NodeStateChanged(change) => {
                stats
                    .nodes
                    .entry(change.node.raw())
                    .or_default()
                    .record_state(change.new);
            }
            ObserverEvent::NodeError(error) => {
                stats.nodes.entry(error.node.raw()).or_default().errors += 1;
            }
            ObserverEvent::BlackboardChanged(_) => {}
        }
    }
}
