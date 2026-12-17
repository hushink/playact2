//! 录制事件的离线回放与状态重建。

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

use crate::protocol::{MonitorBlackboardChange, MonitorEvent, MonitorNodeState, MonitorValue};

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
        let text = fs::read_to_string(path)?;
        Self::from_json(&text)
    }

    /// 将当前事件列表写入 JSON 文件（覆盖写入）。
    pub fn to_json_file(&self, path: impl AsRef<Path>) -> Result<(), io::Error> {
        fs::write(path, self.to_json()?)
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
