//! Human-readable console state-transition log (corresponds to upstream `StdCoutLogger`).

use std::collections::BTreeMap;
use std::io::{self, Write};
use std::time::{Duration, Instant};

use playact2::{EventMeta, NodeState, Observer, ObserverEvent, TreeSnapshot};

use crate::{LogNodeState, TimestampType};

/// Observer that prints state transitions as readable text.
pub struct StdCoutLogger {
    writer: Box<dyn Write + Send>,
    started: Instant,
    enabled: bool,
    show_transition_to_idle: bool,
    timestamp_type: TimestampType,
    first_elapsed: Option<Duration>,
    paths: BTreeMap<u32, String>,
    last_error: Option<String>,
    write_failed: bool,
}

impl StdCoutLogger {
    pub fn new() -> Self {
        Self::with_writer(io::stdout())
    }

    pub fn with_writer<W: Write + Send + 'static>(writer: W) -> Self {
        Self {
            writer: Box::new(writer),
            started: Instant::now(),
            enabled: true,
            show_transition_to_idle: true,
            timestamp_type: TimestampType::Absolute,
            first_elapsed: None,
            paths: BTreeMap::new(),
            last_error: None,
            write_failed: false,
        }
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn set_timestamp_type(&mut self, timestamp_type: TimestampType) {
        self.timestamp_type = timestamp_type;
    }

    pub fn timestamp_type(&self) -> TimestampType {
        self.timestamp_type
    }

    pub fn enable_transition_to_idle(&mut self, enable: bool) {
        self.show_transition_to_idle = enable;
    }

    pub fn shows_transition_to_idle(&self) -> bool {
        self.show_transition_to_idle
    }

    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    pub fn flush(&mut self) -> io::Result<()> {
        self.writer.flush()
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
}

impl Default for StdCoutLogger {
    fn default() -> Self {
        Self::new()
    }
}

fn state_name(state: NodeState) -> &'static str {
    match LogNodeState::from(state) {
        LogNodeState::Idle => "IDLE",
        LogNodeState::Running => "RUNNING",
        LogNodeState::Success => "SUCCESS",
        LogNodeState::Failure => "FAILURE",
        LogNodeState::Skipped => "SKIPPED",
    }
}

impl Observer for StdCoutLogger {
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
        let ObserverEvent::NodeStateChanged(change) = event else {
            return;
        };
        if change.new == NodeState::Idle && !self.show_transition_to_idle {
            return;
        }
        let ts = self.timestamp_us(meta);
        let path = self
            .paths
            .get(&change.node.raw())
            .cloned()
            .unwrap_or_else(|| format!("#{}", change.node.raw()));
        let line = format!(
            "[{:>10.6}] [{}] {} -> {}\n",
            ts as f64 / 1_000_000.0,
            path,
            state_name(change.old),
            state_name(change.new)
        );
        if let Err(err) = self
            .writer
            .write_all(line.as_bytes())
            .and_then(|_| self.writer.flush())
        {
            self.last_error = Some(err.to_string());
            self.write_failed = true;
        }
    }

    fn on_tree_snapshot(&mut self, snapshot: &TreeSnapshot) {
        self.paths.clear();
        for node in &snapshot.nodes {
            self.paths.insert(node.id.raw(), node.full_path.clone());
        }
    }

    fn flush(&mut self) {
        if let Err(err) = self.writer.flush() {
            self.last_error = Some(err.to_string());
        }
    }
}
