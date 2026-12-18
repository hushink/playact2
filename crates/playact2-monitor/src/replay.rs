//! 录制事件的离线回放与状态重建。

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::protocol::{
    BreakpointCondition, MonitorBlackboardChange, MonitorBlackboardSnapshot, MonitorEvent,
    MonitorNodeState, MonitorTreeSnapshot, MonitorValue,
};

const MAX_REPLAY_JSON_BYTES: usize = 64 * 1024 * 1024;
static TEMP_FILE_COUNTER: AtomicU64 = AtomicU64::new(0);

fn read_json_file_bounded(path: &Path) -> io::Result<String> {
    let meta = fs::metadata(path)?;
    if meta.len() > MAX_REPLAY_JSON_BYTES as u64 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("recording file exceeds maximum size {MAX_REPLAY_JSON_BYTES} bytes"),
        ));
    }
    let file = fs::File::open(path)?;
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take(MAX_REPLAY_JSON_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_REPLAY_JSON_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("recording file exceeds maximum size {MAX_REPLAY_JSON_BYTES} bytes"),
        ));
    }
    String::from_utf8(bytes).map_err(|err| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("recording file is not valid UTF-8: {err}"),
        )
    })
}

fn write_json_file_atomic(path: &Path, contents: &str) -> io::Result<()> {
    let file_name = path.file_name().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "recording path has no file name",
        )
    })?;
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let counter = TEMP_FILE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut temp_name = OsString::from(".");
    temp_name.push(file_name);
    temp_name.push(format!(".tmp.{}.{}", std::process::id(), counter));
    let temp_path = parent.join(temp_name);
    let result = (|| {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)?;
        file.write_all(contents.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp_path, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp_path);
    }
    result
}

/// 回放中累计的节点错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplayNodeError {
    pub node: u32,
    pub message: String,
}

/// 应用一段事件序列后的重建状态。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ReplayState {
    /// 最近一次 `TreeTickStarted` / `TreeTickFinished` 的 tick 序号。
    pub tick_sequence: u64,
    /// 最近一次 `TreeTickFinished` 的根节点状态。
    pub root_state: Option<MonitorNodeState>,
    /// 每个节点最近的状态。
    pub nodes: BTreeMap<u32, MonitorNodeState>,
    /// 黑板当前值（`Written` 覆盖，`Removed` 删除）。
    pub blackboard: BTreeMap<String, MonitorValue>,
    /// 按发生顺序记录的所有节点错误。
    pub errors: Vec<ReplayNodeError>,
    /// 已应用的事件数量。
    pub events_applied: usize,
}

impl ReplayState {
    /// 应用单个事件并更新重建状态。
    pub fn apply(&mut self, event: &MonitorEvent) {
        match event {
            MonitorEvent::NodeStateChanged { node, new, .. } => {
                self.nodes.insert(*node, *new);
            }
            MonitorEvent::TreeTickStarted { sequence } => {
                self.tick_sequence = *sequence;
            }
            MonitorEvent::TreeTickFinished {
                sequence,
                root_state,
            } => {
                self.tick_sequence = *sequence;
                self.root_state = Some(*root_state);
            }
            MonitorEvent::BlackboardChanged { key, change } => match change {
                MonitorBlackboardChange::Written { value } => {
                    self.blackboard.insert(key.clone(), value.clone());
                }
                MonitorBlackboardChange::Removed => {
                    self.blackboard.remove(key);
                }
            },
            MonitorEvent::NodeError { node, message } => {
                self.errors.push(ReplayNodeError {
                    node: *node,
                    message: message.clone(),
                });
            }
        }
        self.events_applied += 1;
    }

    /// 从事件序列完整重建状态。
    pub fn from_events(events: &[MonitorEvent]) -> Self {
        let mut state = Self::default();
        for event in events {
            state.apply(event);
        }
        state
    }
}

/// 带时间戳/tick 耗时的录制事件记录。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RecordedMonitorEvent {
    pub elapsed_us: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tick_duration_us: Option<u64>,
    pub event: MonitorEvent,
}

/// 控制面操作的审计动作。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ControlAuditAction {
    Pause,
    Resume,
    Step,
    AddBreakpoint {
        id: String,
        condition: BreakpointCondition,
    },
    RemoveBreakpoint {
        id: String,
        removed: bool,
    },
    SetBlackboard {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        request_id: Option<String>,
        key: String,
        value: Value,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value_type: Option<String>,
    },
    UnsetBlackboard {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        request_id: Option<String>,
        key: String,
    },
    ClearBlackboard {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        request_id: Option<String>,
    },
    Halt {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        request_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        node: Option<u32>,
    },
    StopRecording,
}

/// 带时间戳的控制面审计记录。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ControlAuditRecord {
    pub elapsed_us: u64,
    pub action: ControlAuditAction,
}

/// 完整审计录制文档：初始树/黑板快照 + 带时间戳事件 + 控制命令审计。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AuditRecording {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initial_tree: Option<MonitorTreeSnapshot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initial_blackboard: Option<MonitorBlackboardSnapshot>,
    #[serde(default)]
    pub events: Vec<RecordedMonitorEvent>,
    #[serde(default)]
    pub commands: Vec<ControlAuditRecord>,
}

impl AuditRecording {
    pub fn to_json(&self) -> Result<String, io::Error> {
        serde_json::to_string(self)
            .map_err(|err| io::Error::other(format!("failed to serialize audit recording: {err}")))
    }

    pub fn from_json(json: &str) -> Result<Self, io::Error> {
        serde_json::from_str(json).map_err(|err| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("invalid audit recording JSON: {err}"),
            )
        })
    }

    pub fn to_json_file(&self, path: impl AsRef<Path>) -> Result<(), io::Error> {
        let path = path.as_ref();
        write_json_file_atomic(path, &self.to_json()?)
    }

    pub fn from_json_file(path: impl AsRef<Path>) -> Result<Self, io::Error> {
        let text = read_json_file_bounded(path.as_ref())?;
        Self::from_json(&text)
    }
}

/// 审计回放状态（包含初始树/黑板快照与控制审计）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AuditReplayState {
    pub tree: Option<MonitorTreeSnapshot>,
    pub tick_sequence: u64,
    pub root_state: Option<MonitorNodeState>,
    pub nodes: BTreeMap<u32, MonitorNodeState>,
    pub blackboard: BTreeMap<String, MonitorValue>,
    pub errors: Vec<ReplayNodeError>,
    pub events_applied: usize,
    pub elapsed_us: u64,
    pub tick_duration_us: Option<u64>,
    pub commands: Vec<ControlAuditRecord>,
}

impl AuditReplayState {
    fn from_recording(recording: &AuditRecording) -> Self {
        let mut state = Self {
            tree: recording.initial_tree.clone(),
            commands: recording.commands.clone(),
            ..Self::default()
        };
        if let Some(tree) = &recording.initial_tree {
            for node in &tree.nodes {
                state.nodes.insert(node.id, node.state);
            }
        }
        if let Some(blackboard) = &recording.initial_blackboard {
            for entry in &blackboard.entries {
                state
                    .blackboard
                    .insert(entry.key.clone(), entry.value.clone());
            }
        }
        state
    }

    pub fn apply(&mut self, record: &RecordedMonitorEvent) {
        self.elapsed_us = record.elapsed_us;
        if let Some(duration) = record.tick_duration_us {
            self.tick_duration_us = Some(duration);
        }
        match &record.event {
            MonitorEvent::NodeStateChanged { node, new, .. } => {
                self.nodes.insert(*node, *new);
                if let Some(tree) = &mut self.tree
                    && let Some(entry) = tree.nodes.iter_mut().find(|entry| entry.id == *node)
                {
                    entry.state = *new;
                }
            }
            MonitorEvent::TreeTickStarted { sequence } => {
                self.tick_sequence = *sequence;
            }
            MonitorEvent::TreeTickFinished {
                sequence,
                root_state,
            } => {
                self.tick_sequence = *sequence;
                self.root_state = Some(*root_state);
            }
            MonitorEvent::BlackboardChanged { key, change } => match change {
                MonitorBlackboardChange::Written { value } => {
                    self.blackboard.insert(key.clone(), value.clone());
                }
                MonitorBlackboardChange::Removed => {
                    self.blackboard.remove(key);
                }
            },
            MonitorEvent::NodeError { node, message } => {
                self.errors.push(ReplayNodeError {
                    node: *node,
                    message: message.clone(),
                });
            }
        }
        self.events_applied += 1;
    }
}

/// 审计录制回放会话。
#[derive(Debug, Clone)]
pub struct AuditReplay {
    recording: AuditRecording,
    cursor: usize,
    state: AuditReplayState,
}

impl AuditReplay {
    pub fn new(recording: AuditRecording) -> Self {
        let state = AuditReplayState::from_recording(&recording);
        Self {
            recording,
            cursor: 0,
            state,
        }
    }

    pub fn from_json(json: &str) -> Result<Self, io::Error> {
        AuditRecording::from_json(json).map(Self::new)
    }

    pub fn from_json_file(path: impl AsRef<Path>) -> Result<Self, io::Error> {
        AuditRecording::from_json_file(path).map(Self::new)
    }

    pub fn to_json(&self) -> Result<String, io::Error> {
        self.recording.to_json()
    }

    pub fn to_json_file(&self, path: impl AsRef<Path>) -> Result<(), io::Error> {
        self.recording.to_json_file(path)
    }

    pub fn recording(&self) -> &AuditRecording {
        &self.recording
    }

    pub fn event_count(&self) -> usize {
        self.recording.events.len()
    }

    pub fn events(&self) -> &[RecordedMonitorEvent] {
        &self.recording.events
    }

    pub fn commands(&self) -> &[ControlAuditRecord] {
        &self.recording.commands
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn state(&self) -> &AuditReplayState {
        &self.state
    }

    pub fn current_event(&self) -> Option<&RecordedMonitorEvent> {
        self.cursor
            .checked_sub(1)
            .and_then(|index| self.recording.events.get(index))
    }

    pub fn next_event(&self) -> Option<&RecordedMonitorEvent> {
        self.recording.events.get(self.cursor)
    }

    pub fn is_finished(&self) -> bool {
        self.cursor == self.recording.events.len()
    }

    pub fn step(&mut self) -> Option<&RecordedMonitorEvent> {
        if self.cursor >= self.recording.events.len() {
            return None;
        }
        let index = self.cursor;
        self.state.apply(&self.recording.events[index]);
        self.cursor += 1;
        Some(&self.recording.events[index])
    }

    pub fn finish(&mut self) -> &AuditReplayState {
        while self.step().is_some() {}
        &self.state
    }

    pub fn rewind(&mut self) {
        self.cursor = 0;
        self.state = AuditReplayState::from_recording(&self.recording);
    }

    pub fn seek(&mut self, applied_events: usize) -> bool {
        if applied_events > self.recording.events.len() {
            return false;
        }
        self.rewind();
        while self.cursor < applied_events {
            self.step();
        }
        true
    }
}

/// 逐事件回放会话：维护游标与应用到游标处的 `ReplayState`。
#[derive(Debug, Clone, Default)]
pub struct Replay {
    events: Vec<MonitorEvent>,
    cursor: usize,
    state: ReplayState,
}

impl Replay {
    /// 以给定事件序列创建游标位于开头（未应用任何事件）的回放会话。
    pub fn new(events: Vec<MonitorEvent>) -> Self {
        Self {
            events,
            cursor: 0,
            state: ReplayState::default(),
        }
    }

    /// 从事件切片拷贝创建回放会话。
    pub fn from_slice(events: &[MonitorEvent]) -> Self {
        Self::new(events.to_vec())
    }

    /// 从 JSON 文本（`MonitorEvent` 数组）创建回放会话；解析失败返回 `InvalidData`。
    pub fn from_json(json: &str) -> Result<Self, io::Error> {
        let events: Vec<MonitorEvent> = serde_json::from_str(json).map_err(|err| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("invalid recording JSON: {err}"),
            )
        })?;
        Ok(Self::new(events))
    }

    /// 将事件列表序列化为 JSON 数组文本。
    pub fn to_json(&self) -> Result<String, io::Error> {
        serde_json::to_string(&self.events)
            .map_err(|err| io::Error::other(format!("failed to serialize recording: {err}")))
    }

    /// 从 JSON 文件读取录制事件创建回放会话。
    pub fn from_json_file(path: impl AsRef<Path>) -> Result<Self, io::Error> {
        let text = read_json_file_bounded(path.as_ref())?;
        Self::from_json(&text)
    }

    /// 将当前事件列表写入 JSON 文件（通过同目录临时文件原子替换）。
    pub fn to_json_file(&self, path: impl AsRef<Path>) -> Result<(), io::Error> {
        let path = path.as_ref();
        write_json_file_atomic(path, &self.to_json()?)
    }

    /// 事件总数。
    pub fn event_count(&self) -> usize {
        self.events.len()
    }

    /// 完整事件列表。
    pub fn events(&self) -> &[MonitorEvent] {
        &self.events
    }

    /// 已应用的事件数量（0..=event_count）。
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// 当前重建状态。
    pub fn state(&self) -> &ReplayState {
        &self.state
    }

    /// 最近一个已应用事件；尚未应用任何事件时为 `None`。
    pub fn current_event(&self) -> Option<&MonitorEvent> {
        self.cursor
            .checked_sub(1)
            .and_then(|index| self.events.get(index))
    }

    /// 下一个待应用事件；已到末尾时为 `None`。
    pub fn next_event(&self) -> Option<&MonitorEvent> {
        self.events.get(self.cursor)
    }

    /// 是否已应用全部事件。
    pub fn is_finished(&self) -> bool {
        self.cursor == self.events.len()
    }

    /// 应用下一个事件并返回它；没有更多事件时返回 `None` 且状态不变。
    pub fn step(&mut self) -> Option<&MonitorEvent> {
        if self.cursor >= self.events.len() {
            return None;
        }
        let index = self.cursor;
        self.state.apply(&self.events[index]);
        self.cursor += 1;
        Some(&self.events[index])
    }

    /// 应用剩余全部事件。
    pub fn finish(&mut self) -> &ReplayState {
        while self.step().is_some() {}
        &self.state
    }

    /// 回到开头清空重建状态。
    pub fn rewind(&mut self) {
        self.cursor = 0;
        self.state = ReplayState::default();
    }

    /// 跳转到已应用 `applied_events` 个事件的位置并重建状态；
    /// 越界时返回 `false` 且不改变当前状态。
    pub fn seek(&mut self, applied_events: usize) -> bool {
        if applied_events > self.events.len() {
            return false;
        }
        self.cursor = 0;
        self.state = ReplayState::default();
        while self.cursor < applied_events {
            self.step();
        }
        true
    }
}
