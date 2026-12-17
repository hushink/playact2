//! 审计日志的公共类型：时间戳类型与带耗时字段的审计日志行。

use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::{LogEvent, LogLine, LogReadError};

/// 时间戳语义。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TimestampType {
    /// 自树创建起的引擎时钟微秒数。
    #[default]
    Absolute,
    /// 相对日志器收到的第一条事件的时间（首条事件为 0）。
    Relative,
}

/// 带可选 tick 耗时的审计日志行。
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

/// 从任意 `BufRead` 读取审计日志行（兼容普通 JSONL 行，`tick_duration_us` 缺省为 `None`）。
pub fn read_audit_jsonl<R: BufRead>(reader: R) -> Result<Vec<AuditLogLine>, LogReadError> {
    let mut lines = Vec::new();
    for (index, line_result) in reader.lines().enumerate() {
        let line = line_result.map_err(LogReadError::Io)?;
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

/// 读取审计日志文件。
pub fn read_audit_jsonl_file(path: impl AsRef<Path>) -> Result<Vec<AuditLogLine>, LogReadError> {
    let file = File::open(path.as_ref()).map_err(LogReadError::Io)?;
    read_audit_jsonl(BufReader::new(file))
}
