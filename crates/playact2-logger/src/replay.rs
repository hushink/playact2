//! JSON Lines log reading and offline replay/state reconstruction.

use std::collections::BTreeMap;
use std::fmt;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read};
use std::path::Path;

use crate::{LogBlackboardChange, LogEvent, LogLine, LogNodeState, LogValue};

/// Errors when reading JSON Lines logs.
#[derive(Debug)]
pub enum LogReadError {
    /// File/stream read error.
    Io(io::Error),
    /// Failed to parse JSON on a line (`line` is the 1-based line number, counting empty lines).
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

/// Reads JSON Lines logs from any `BufRead` (skipping empty/whitespace-only lines).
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

/// Reads a JSON Lines log file.
pub fn read_jsonl_file(path: impl AsRef<Path>) -> Result<Vec<LogLine>, LogReadError> {
    let file = File::open(path.as_ref()).map_err(LogReadError::Io)?;
    read_jsonl(BufReader::new(file))
}

/// Node errors accumulated during log replay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogNodeError {
    pub node: u32,
    pub message: String,
}

/// State reconstructed after applying log events.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LogReplayState {
    pub tick_sequence: u64,
    pub root_state: Option<LogNodeState>,
    pub nodes: BTreeMap<u32, LogNodeState>,
    pub blackboard: BTreeMap<String, LogValue>,
    pub errors: Vec<LogNodeError>,
    pub events_applied: usize,
    /// `elapsed_us` of the most recently applied log line.
    pub elapsed_us: u64,
}

impl LogReplayState {
    /// Applies a single log event and updates the state (does not change `elapsed_us`).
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

    /// Applies one log line (updates timestamp, event, and applied count).
    pub fn apply_line(&mut self, line: &LogLine) {
        self.elapsed_us = line.elapsed_us;
        self.apply_event(&line.event);
    }

    /// Reconstructs state from a sequence of events (`elapsed_us` is 0 unless updated via `apply_line`).
    pub fn from_events(events: &[LogEvent]) -> Self {
        let mut state = Self::default();
        for event in events {
            state.apply_event(event);
        }
        state
    }

    /// Fully reconstructs state from log lines (including the last line's `elapsed_us`).
    pub fn from_lines(lines: &[LogLine]) -> Self {
        let mut state = Self::default();
        for line in lines {
            state.apply_line(line);
        }
        state
    }
}

/// Line-by-line log replay session: maintains a cursor and the `LogReplayState` applied up to the cursor.
#[derive(Debug, Clone, Default)]
pub struct LogReplay {
    lines: Vec<LogLine>,
    cursor: usize,
    state: LogReplayState,
}

impl LogReplay {
    /// Creates a replay session over log lines with the cursor at the start (no lines applied).
    pub fn new(lines: Vec<LogLine>) -> Self {
        Self {
            lines,
            cursor: 0,
            state: LogReplayState::default(),
        }
    }

    /// Creates a replay session by copying a slice of log lines.
    pub fn from_slice(lines: &[LogLine]) -> Self {
        Self::new(lines.to_vec())
    }

    /// Total number of log lines.
    pub fn event_count(&self) -> usize {
        self.lines.len()
    }

    /// Full list of log lines.
    pub fn lines(&self) -> &[LogLine] {
        &self.lines
    }

    /// Number of applied log lines (0..=event_count).
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// Current reconstructed state.
    pub fn state(&self) -> &LogReplayState {
        &self.state
    }

    /// Most recently applied log line; `None` if no line has been applied yet.
    pub fn current_line(&self) -> Option<&LogLine> {
        self.cursor
            .checked_sub(1)
            .and_then(|index| self.lines.get(index))
    }

    /// Next log line to apply; `None` when at the end.
    pub fn next_line(&self) -> Option<&LogLine> {
        self.lines.get(self.cursor)
    }

    /// Whether all log lines have been applied.
    pub fn is_finished(&self) -> bool {
        self.cursor == self.lines.len()
    }

    /// Applies and returns the next log line; returns `None` and leaves state unchanged when there are no more lines.
    pub fn step(&mut self) -> Option<&LogLine> {
        if self.cursor >= self.lines.len() {
            return None;
        }
        let index = self.cursor;
        self.state.apply_line(&self.lines[index]);
        self.cursor += 1;
        Some(&self.lines[index])
    }

    /// Applies all remaining log lines.
    pub fn finish(&mut self) -> &LogReplayState {
        while self.step().is_some() {}
        &self.state
    }

    /// Returns to the beginning and clears the reconstructed state.
    pub fn rewind(&mut self) {
        self.cursor = 0;
        self.state = LogReplayState::default();
    }

    /// Seeks to the position after `applied_lines` lines and reconstructs state; returns `false` and leaves state unchanged if out of bounds.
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
