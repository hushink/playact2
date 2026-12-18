//! Common audit-log types: timestamp type and audit log lines with optional duration fields.

use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::{LogEvent, LogLine, LogReadError};

/// Timestamp semantics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TimestampType {
    /// Engine clock microseconds since tree creation.
    #[default]
    Absolute,
    /// Time relative to the first event received by the logger (the first event is 0).
    Relative,
}

/// Audit log line with optional tick duration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AuditLogLine {
    pub elapsed_us: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tick_duration_us: Option<u64>,
    pub event: LogEvent,
}

impl AuditLogLine {
    pub fn to_log_line(&self) -> LogLine {
        LogLine {
            elapsed_us: self.elapsed_us,
            event: self.event.clone(),
        }
    }
}

/// Reads audit log lines from any `BufRead` (compatible with regular JSONL lines; `tick_duration_us` defaults to `None`).
pub fn read_audit_jsonl<R: BufRead>(reader: R) -> Result<Vec<AuditLogLine>, LogReadError> {
    let mut lines = Vec::new();
    for (index, line) in crate::replay::read_bounded_lines(reader)?
        .into_iter()
        .enumerate()
    {
        if line.trim().is_empty() {
            continue;
        }
        let parsed: AuditLogLine =
            serde_json::from_str(&line).map_err(|error| LogReadError::Parse {
                line: index + 1,
                message: error.to_string(),
            })?;
        lines.push(parsed);
    }
    Ok(lines)
}

/// Reads an audit log file.
pub fn read_audit_jsonl_file(path: impl AsRef<Path>) -> Result<Vec<AuditLogLine>, LogReadError> {
    let file = File::open(path.as_ref()).map_err(LogReadError::Io)?;
    read_audit_jsonl(BufReader::new(file))
}
