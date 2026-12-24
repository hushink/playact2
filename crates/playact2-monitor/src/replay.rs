//! Offline replay and state reconstruction of recorded events.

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
    MonitorNodeState, MonitorResolvedPort, MonitorTreeSnapshot, MonitorValue,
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

/// Node errors accumulated during replay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplayNodeError {
    pub node: u32,
    pub message: String,
}

/// State reconstructed after applying a sequence of events.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ReplayState {
    /// Tick sequence of the most recent `TreeTickStarted` / `TreeTickFinished`.
    pub tick_sequence: u64,
    /// Root state of the most recent `TreeTickFinished`.
    pub root_state: Option<MonitorNodeState>,
    /// Most recent state of each node.
    pub nodes: BTreeMap<u32, MonitorNodeState>,
    /// Current blackboard values (`Written` overwrites, `Removed` deletes).
    pub blackboard: BTreeMap<String, MonitorValue>,
    /// All node errors recorded in occurrence order.
    pub errors: Vec<ReplayNodeError>,
    /// Number of applied events.
    pub events_applied: usize,
}

impl ReplayState {
    /// Applies a single event and updates the reconstructed state.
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

    /// Fully reconstructs state from a sequence of events.
    pub fn from_events(events: &[MonitorEvent]) -> Self {
        let mut state = Self::default();
        for event in events {
            state.apply(event);
        }
        state
    }
}

/// Recorded event record with timestamp/tick duration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RecordedMonitorEvent {
    pub elapsed_us: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tick_duration_us: Option<u64>,
    pub event: MonitorEvent,
}

/// Recorded resolved port values from one tree tick.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RecordedPortValues {
    pub elapsed_us: u64,
    pub tick_seq: u64,
    pub values: Vec<MonitorResolvedPort>,
}

/// State reconstructed by replaying recorded port value updates.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PortValuesReplayState {
    pub tick_sequence: u64,
    pub elapsed_us: u64,
    pub values: BTreeMap<(u32, String), MonitorResolvedPort>,
    pub records_applied: usize,
}

impl PortValuesReplayState {
    /// Applies one recorded port value update (last resolution per `(node, port)` wins).
    pub fn apply(&mut self, record: &RecordedPortValues) {
        self.tick_sequence = record.tick_seq;
        self.elapsed_us = record.elapsed_us;
        for value in &record.values {
            self.values
                .insert((value.node, value.port.clone()), value.clone());
        }
        self.records_applied += 1;
    }

    /// Builds state after applying all recorded updates in order.
    pub fn from_records(records: &[RecordedPortValues]) -> Self {
        let mut state = Self::default();
        for record in records {
            state.apply(record);
        }
        state
    }

    /// Seeks to a prefix containing the first `applied` records.
    pub fn seek(&mut self, records: &[RecordedPortValues], applied: usize) {
        *self = Self::default();
        for record in records.iter().take(applied) {
            self.apply(record);
        }
    }
}

/// Audit action of a control-plane operation.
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
    ReplaceTree {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        request_id: Option<String>,
        xml: String,
        #[serde(default)]
        preserve_blackboard: bool,
    },
    StopRecording,
}

/// Timestamped control-plane audit record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ControlAuditRecord {
    pub elapsed_us: u64,
    pub action: ControlAuditAction,
}

/// Full audit recording document: initial tree/blackboard snapshots + timestamped events + control command audits.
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

/// Audit replay state (including initial tree/blackboard snapshots and control audits).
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

/// Audit recording replay session.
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

/// Event-by-event replay session: maintains a cursor and the `ReplayState` applied up to the cursor.
#[derive(Debug, Clone, Default)]
pub struct Replay {
    events: Vec<MonitorEvent>,
    cursor: usize,
    state: ReplayState,
}

impl Replay {
    /// Creates a replay session over the given event sequence with the cursor at the start (no events applied).
    pub fn new(events: Vec<MonitorEvent>) -> Self {
        Self {
            events,
            cursor: 0,
            state: ReplayState::default(),
        }
    }

    /// Creates a replay session by copying a slice of events.
    pub fn from_slice(events: &[MonitorEvent]) -> Self {
        Self::new(events.to_vec())
    }

    /// Creates a replay session from JSON text (an array of `MonitorEvent`); returns `InvalidData` on parse failure.
    pub fn from_json(json: &str) -> Result<Self, io::Error> {
        let events: Vec<MonitorEvent> = serde_json::from_str(json).map_err(|err| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("invalid recording JSON: {err}"),
            )
        })?;
        Ok(Self::new(events))
    }

    /// Serializes the event list into JSON array text.
    pub fn to_json(&self) -> Result<String, io::Error> {
        serde_json::to_string(&self.events)
            .map_err(|err| io::Error::other(format!("failed to serialize recording: {err}")))
    }

    /// Creates a replay session by reading recorded events from a JSON file.
    pub fn from_json_file(path: impl AsRef<Path>) -> Result<Self, io::Error> {
        let text = read_json_file_bounded(path.as_ref())?;
        Self::from_json(&text)
    }

    /// Writes the current event list to a JSON file (atomic replace via a temp file in the same directory).
    pub fn to_json_file(&self, path: impl AsRef<Path>) -> Result<(), io::Error> {
        let path = path.as_ref();
        write_json_file_atomic(path, &self.to_json()?)
    }

    /// Total number of events.
    pub fn event_count(&self) -> usize {
        self.events.len()
    }

    /// Full event list.
    pub fn events(&self) -> &[MonitorEvent] {
        &self.events
    }

    /// Number of applied events (0..=event_count).
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// Current reconstructed state.
    pub fn state(&self) -> &ReplayState {
        &self.state
    }

    /// Most recently applied event; `None` if no event has been applied yet.
    pub fn current_event(&self) -> Option<&MonitorEvent> {
        self.cursor
            .checked_sub(1)
            .and_then(|index| self.events.get(index))
    }

    /// Next event to apply; `None` when at the end.
    pub fn next_event(&self) -> Option<&MonitorEvent> {
        self.events.get(self.cursor)
    }

    /// Whether all events have been applied.
    pub fn is_finished(&self) -> bool {
        self.cursor == self.events.len()
    }

    /// Applies and returns the next event; returns `None` and leaves state unchanged when there are no more events.
    pub fn step(&mut self) -> Option<&MonitorEvent> {
        if self.cursor >= self.events.len() {
            return None;
        }
        let index = self.cursor;
        self.state.apply(&self.events[index]);
        self.cursor += 1;
        Some(&self.events[index])
    }

    /// Applies all remaining events.
    pub fn finish(&mut self) -> &ReplayState {
        while self.step().is_some() {}
        &self.state
    }

    /// Returns to the beginning and clears the reconstructed state.
    pub fn rewind(&mut self) {
        self.cursor = 0;
        self.state = ReplayState::default();
    }

    /// Seeks to the position after `applied_events` events and reconstructs state;
    /// returns `false` and leaves current state unchanged if out of bounds.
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
