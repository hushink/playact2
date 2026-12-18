//! Chrome tracing / minitrace JSON export (corresponds to upstream `MinitraceLogger`).

use std::collections::{BTreeMap, VecDeque};
use std::fs::File;
use std::io::{self, Write};
use std::path::Path;
use std::time::{Duration, Instant};

use playact2::{EventMeta, NodeKind, NodeState, Observer, ObserverEvent, TreeSnapshot};
use serde_json::{Value, json};

use crate::TimestampType;

/// Observer that outputs Chrome Trace Event JSON.
pub struct MinitraceLogger {
    writer: Box<dyn Write + Send>,
    started: Instant,
    enabled: bool,
    show_transition_to_idle: bool,
    timestamp_type: TimestampType,
    first_elapsed: Option<Duration>,
    paths: BTreeMap<u32, (String, &'static str)>,
    pending: VecDeque<Value>,
    written_events: usize,
    header_written: bool,
    finished: bool,
    write_failed: bool,
    last_error: Option<String>,
}

fn category(kind: NodeKind) -> &'static str {
    match kind {
        NodeKind::Action => "Action",
        NodeKind::Condition => "Condition",
        NodeKind::Decorator => "Decorator",
        NodeKind::Control => "Control",
    }
}

impl MinitraceLogger {
    pub fn with_writer<W: Write + Send + 'static>(writer: W) -> Self {
        Self {
            writer: Box::new(writer),
            started: Instant::now(),
            enabled: true,
            show_transition_to_idle: true,
            timestamp_type: TimestampType::Absolute,
            first_elapsed: None,
            paths: BTreeMap::new(),
            pending: VecDeque::new(),
            written_events: 0,
            header_written: false,
            finished: false,
            write_failed: false,
            last_error: None,
        }
    }

    pub fn to_file(path: impl AsRef<Path>) -> io::Result<Self> {
        let file = File::create(path)?;
        Ok(Self::with_writer(file))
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

    fn terminal_error(&self) -> io::Error {
        io::Error::other(
            self.last_error
                .clone()
                .unwrap_or_else(|| "minitrace logger failed after a partial write".to_string()),
        )
    }

    /// Writes a complete chunk; once an error occurs after some bytes have been written, marks it as a terminal failure,
    /// avoiding retries appending the same chunk after a partial prefix.
    fn write_all_checked(&mut self, bytes: &[u8]) -> io::Result<()> {
        let mut written = 0usize;
        while written < bytes.len() {
            match self.writer.write(&bytes[written..]) {
                Ok(0) => {
                    self.write_failed = true;
                    let err = io::Error::new(io::ErrorKind::WriteZero, "write returned zero bytes");
                    self.last_error = Some(err.to_string());
                    return Err(err);
                }
                Ok(count) => written += count,
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(err) => {
                    if written > 0 {
                        self.write_failed = true;
                        self.last_error = Some(err.to_string());
                    }
                    return Err(err);
                }
            }
        }
        Ok(())
    }

    fn write_pending(&mut self) -> io::Result<()> {
        if self.finished {
            return Ok(());
        }
        if self.write_failed {
            return Err(self.terminal_error());
        }
        if !self.header_written {
            self.write_all_checked(b"{\"traceEvents\":[\n")?;
            self.header_written = true;
        }
        while let Some(event) = self.pending.front() {
            let text = serde_json::to_string(event).map_err(io::Error::other)?;
            let mut chunk = Vec::with_capacity(text.len() + 2);
            if self.written_events > 0 {
                chunk.extend_from_slice(b",\n");
            }
            chunk.extend_from_slice(text.as_bytes());
            self.write_all_checked(&chunk)?;
            self.pending.pop_front();
            self.written_events += 1;
        }
        self.writer.flush()
    }

    /// Writes buffered events (keeping the JSON open; call `finish` or drop when done).
    pub fn flush(&mut self) -> io::Result<()> {
        if self.finished {
            return Ok(());
        }
        if self.write_failed {
            return Err(self.terminal_error());
        }
        let result = self.write_pending();
        if let Err(err) = &result {
            self.last_error = Some(err.to_string());
        }
        result
    }

    /// Writes remaining events and closes the JSON document.
    pub fn finish(&mut self) -> io::Result<()> {
        if self.finished {
            return Ok(());
        }
        if self.write_failed {
            return Err(self.terminal_error());
        }
        let result = self.write_pending().and_then(|_| {
            self.write_all_checked(b"\n]}\n")?;
            self.writer.flush()
        });
        match &result {
            Ok(()) => self.finished = true,
            Err(err) => self.last_error = Some(err.to_string()),
        }
        result
    }

    fn elapsed_us(&mut self, meta: &EventMeta) -> u64 {
        let elapsed = match self.timestamp_type {
            TimestampType::Absolute => meta.elapsed,
            TimestampType::Relative => {
                let first = *self.first_elapsed.get_or_insert(meta.elapsed);
                meta.elapsed.saturating_sub(first)
            }
        };
        elapsed.as_micros().min(u64::MAX as u128) as u64
    }

    fn push_event(&mut self, category: &str, name: &str, phase: &str, ts_us: u64) {
        if self.finished {
            return;
        }
        self.pending.push_back(json!({
            "cat": category,
            "pid": std::process::id(),
            "tid": 0,
            "ts": ts_us,
            "ph": phase,
            "name": name,
        }));
    }
}

impl Drop for MinitraceLogger {
    fn drop(&mut self) {
        let _ = self.finish();
    }
}

impl Observer for MinitraceLogger {
    fn on_event(&mut self, event: &ObserverEvent) {
        let meta = EventMeta {
            timestamp: Instant::now(),
            elapsed: self.started.elapsed(),
            tick_duration: None,
        };
        self.on_event_with_meta(event, &meta);
    }

    fn on_event_with_meta(&mut self, event: &ObserverEvent, meta: &EventMeta) {
        if !self.enabled || self.finished {
            return;
        }
        let ObserverEvent::NodeStateChanged(change) = event else {
            return;
        };
        if change.new == NodeState::Idle && !self.show_transition_to_idle {
            return;
        }
        let ts_us = self.elapsed_us(meta);
        let (name, cat) = self
            .paths
            .get(&change.node.raw())
            .cloned()
            .unwrap_or_else(|| (format!("node_{}", change.node.raw()), "Undefined"));
        let completed = matches!(change.new, NodeState::Success | NodeState::Failure);
        if change.old == NodeState::Idle && completed {
            self.push_event(cat, &name, "I", ts_us);
        } else if change.new == NodeState::Running {
            self.push_event(cat, &name, "B", ts_us);
        } else if change.old == NodeState::Running && completed {
            self.push_event(cat, &name, "E", ts_us);
        }
    }

    fn on_tree_snapshot(&mut self, snapshot: &TreeSnapshot) {
        self.paths.clear();
        for node in &snapshot.nodes {
            self.paths
                .insert(node.id.raw(), (node.name.clone(), category(node.kind)));
        }
    }

    fn flush(&mut self) {
        if let Err(err) = MinitraceLogger::flush(self) {
            self.last_error = Some(err.to_string());
        }
    }
}
