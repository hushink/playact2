//! JSON Lines 日志读取与离线回放/状态重建。

use std::collections::BTreeMap;
use std::fmt;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read};
use std::path::Path;

use crate::{LogBlackboardChange, LogEvent, LogLine, LogNodeState, LogValue};

/// 读取 JSON Lines 日志时的错误。
#[derive(Debug)]
pub enum LogReadError {
    /// 文件/流读取错误。
    Io(io::Error),
    /// 某一行 JSON 解析失败（`line` 为 1 起始行号，包含空行计数）。
    Parse { line: usize, message: String },
}

impl fmt::Display for LogReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LogReadError::Io(error) => write!(f, "failed to read log: {error}"),
            LogReadError::Parse { line, message } => {
                write!(f, "invalid log line {line}: {message}")
            }
        }
    }
}

impl std::error::Error for LogReadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            LogReadError::Io(error) => Some(error),
            LogReadError::Parse { .. } => None,
        }
    }
}

pub(crate) const MAX_LOG_LINE_BYTES: usize = 4 * 1024 * 1024;

pub(crate) fn read_bounded_lines<R: BufRead>(mut reader: R) -> Result<Vec<String>, LogReadError> {
    let mut lines = Vec::new();
    let mut line_number = 0usize;
    loop {
        let mut buf = Vec::new();
        let read = {
            let mut limited = (&mut reader).take((MAX_LOG_LINE_BYTES + 1) as u64);
            limited
                .read_until(b'\n', &mut buf)
                .map_err(LogReadError::Io)?
        };
        if read == 0 {
            break;
        }
        line_number += 1;
        if buf.ends_with(b"\n") {
            buf.pop();
            if buf.ends_with(b"\r") {
                buf.pop();
            }
        }
        if buf.len() > MAX_LOG_LINE_BYTES {
            return Err(LogReadError::Parse {
                line: line_number,
                message: format!("line exceeds maximum length {MAX_LOG_LINE_BYTES} bytes"),
            });
        }
        let line = String::from_utf8(buf).map_err(|error| LogReadError::Parse {
            line: line_number,
            message: format!("line is not valid UTF-8: {error}"),
        })?;
        lines.push(line);
    }
    Ok(lines)
}

/// 从任意 `BufRead` 读取 JSON Lines 日志（跳过空行/纯空白行）。
pub fn read_jsonl<R: BufRead>(reader: R) -> Result<Vec<LogLine>, LogReadError> {
    let mut lines = Vec::new();
    for (index, line) in read_bounded_lines(reader)?.into_iter().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let parsed: LogLine = serde_json::from_str(&line).map_err(|error| LogReadError::Parse {
            line: index + 1,
            message: error.to_string(),
        })?;
        lines.push(parsed);
    }
    Ok(lines)
}

/// 读取 JSON Lines 日志文件。
pub fn read_jsonl_file(path: impl AsRef<Path>) -> Result<Vec<LogLine>, LogReadError> {
    let file = File::open(path.as_ref()).map_err(LogReadError::Io)?;
    read_jsonl(BufReader::new(file))
}

/// 日志回放中累计的节点错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogNodeError {
    pub node: u32,
    pub message: String,
}

/// 应用日志事件后重建的状态。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LogReplayState {
    pub tick_sequence: u64,
    pub root_state: Option<LogNodeState>,
    pub nodes: BTreeMap<u32, LogNodeState>,
    pub blackboard: BTreeMap<String, LogValue>,
    pub errors: Vec<LogNodeError>,
    pub events_applied: usize,
    /// 最近一条应用日志的 `elapsed_us`。
    pub elapsed_us: u64,
}

impl LogReplayState {
    /// 应用单个日志事件并更新状态（不改变 `elapsed_us`）。
    pub fn apply_event(&mut self, event: &LogEvent) {
        match event {
            LogEvent::NodeStateChanged { node, new, .. } => {
                self.nodes.insert(*node, *new);
            }
            LogEvent::TreeTickStarted { sequence } => {
                self.tick_sequence = *sequence;
            }
            LogEvent::TreeTickFinished {
                sequence,
                root_state,
            } => {
                self.tick_sequence = *sequence;
                self.root_state = Some(*root_state);
            }
            LogEvent::BlackboardChanged { key, change } => match change {
                LogBlackboardChange::Written { value } => {
                    self.blackboard.insert(key.clone(), value.clone());
                }
                LogBlackboardChange::Removed => {
                    self.blackboard.remove(key);
                }
            },
            LogEvent::NodeError { node, message } => {
                self.errors.push(LogNodeError {
                    node: *node,
                    message: message.clone(),
                });
            }
        }
        self.events_applied += 1;
    }

    /// 应用一行日志（更新时间戳、事件与已应用计数）。
    pub fn apply_line(&mut self, line: &LogLine) {
        self.elapsed_us = line.elapsed_us;
        self.apply_event(&line.event);
    }

    /// 从事件序列重建状态（`elapsed_us` 为 0 除非另经 `apply_line` 更新）。
    pub fn from_events(events: &[LogEvent]) -> Self {
        let mut state = Self::default();
        for event in events {
            state.apply_event(event);
        }
        state
    }

    /// 从日志行完整重建状态（包含最后一行 `elapsed_us`）。
    pub fn from_lines(lines: &[LogLine]) -> Self {
        let mut state = Self::default();
        for line in lines {
            state.apply_line(line);
        }
        state
    }
}

/// 逐行日志回放会话：维护游标与应用到游标处的 `LogReplayState`。
#[derive(Debug, Clone, Default)]
pub struct LogReplay {
    lines: Vec<LogLine>,
    cursor: usize,
    state: LogReplayState,
}

impl LogReplay {
    /// 以日志行创建游标位于开头（未应用任何行）的回放会话。
    pub fn new(lines: Vec<LogLine>) -> Self {
        Self {
            lines,
            cursor: 0,
            state: LogReplayState::default(),
        }
    }

    /// 从日志行切片拷贝创建回放会话。
    pub fn from_slice(lines: &[LogLine]) -> Self {
        Self::new(lines.to_vec())
    }

    /// 日志行总数。
    pub fn event_count(&self) -> usize {
        self.lines.len()
    }

    /// 完整日志行列表。
    pub fn lines(&self) -> &[LogLine] {
        &self.lines
    }

    /// 已应用的日志行数量（0..=event_count）。
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// 当前重建状态。
    pub fn state(&self) -> &LogReplayState {
        &self.state
    }

    /// 最近一个已应用日志行；尚未应用任何行时为 `None`。
    pub fn current_line(&self) -> Option<&LogLine> {
        self.cursor
            .checked_sub(1)
            .and_then(|index| self.lines.get(index))
    }

    /// 下一个待应用日志行；已到末尾时为 `None`。
    pub fn next_line(&self) -> Option<&LogLine> {
        self.lines.get(self.cursor)
    }

    /// 是否已应用全部日志行。
    pub fn is_finished(&self) -> bool {
        self.cursor == self.lines.len()
    }

    /// 应用下一行日志并返回它；没有更多行时返回 `None` 且状态不变。
    pub fn step(&mut self) -> Option<&LogLine> {
        if self.cursor >= self.lines.len() {
            return None;
        }
        let index = self.cursor;
        self.state.apply_line(&self.lines[index]);
        self.cursor += 1;
        Some(&self.lines[index])
    }

    /// 应用剩余全部日志行。
    pub fn finish(&mut self) -> &LogReplayState {
        while self.step().is_some() {}
        &self.state
    }

    /// 回到开头清空重建状态。
    pub fn rewind(&mut self) {
        self.cursor = 0;
        self.state = LogReplayState::default();
    }

    /// 跳转到已应用 `applied_lines` 行的位置并重建状态；越界返回 `false` 且不改变状态。
    pub fn seek(&mut self, applied_lines: usize) -> bool {
        if applied_lines > self.lines.len() {
            return false;
        }
        self.cursor = 0;
        self.state = LogReplayState::default();
        while self.cursor < applied_lines {
            self.step();
        }
        true
    }
}
