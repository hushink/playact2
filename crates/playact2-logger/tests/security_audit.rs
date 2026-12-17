use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use playact2::{NodeId, NodeState, NodeStateChange, Observer, ObserverEvent};
use playact2_logger::{
    BTLOG_MAGIC, FileLogger2, JsonlLogger, MinitraceLogger, read_btlog, read_jsonl,
};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

fn temp_path(name: &str) -> PathBuf {
    let id = NEXT_ID.fetch_add(1, Ordering::SeqCst);
    std::env::temp_dir().join(format!(
        "playact2-logger-audit-{name}-{}-{id}",
        std::process::id()
    ))
}

fn state_event(node: u32, old: NodeState, new: NodeState) -> ObserverEvent {
    ObserverEvent::NodeStateChanged(NodeStateChange {
        node: NodeId::new(node),
        old,
        new,
        tick_seq: 1,
    })
}

#[derive(Clone, Default)]
struct SharedBuffer(Arc<Mutex<Vec<u8>>>);

impl SharedBuffer {
    fn bytes(&self) -> Vec<u8> {
        self.0.lock().unwrap().clone()
    }
}

impl Write for SharedBuffer {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct FailAfterCallsWriter {
    buffer: SharedBuffer,
    calls: usize,
    fail_on_call: usize,
    partial: bool,
}

impl Write for FailAfterCallsWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.calls += 1;
        if self.calls == self.fail_on_call {
            if self.partial {
                let part = buf.len().min(3);
                self.buffer.0.lock().unwrap().extend_from_slice(&buf[..part]);
            }
            return Err(io::Error::other("disk full"));
        }
        self.buffer.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn jsonl_reader_rejects_oversized_lines() {
    let huge = format!("{}\n", "x".repeat(4 * 1024 * 1024 + 1));
    let err = read_jsonl(std::io::Cursor::new(huge.as_bytes())).unwrap_err();
    assert!(
        err.to_string().contains("exceeds maximum"),
        "unexpected error: {err}"
    );
}

#[test]
fn btlog_rejects_oversized_xml_length_header() {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(BTLOG_MAGIC);
    bytes.push(1);
    bytes.extend_from_slice(&(16 * 1024 * 1024i32 + 1).to_le_bytes());
    let err = read_btlog(bytes.as_slice()).unwrap_err();
    let message = err.to_string();
    assert!(
        message.contains("invalid xml length") || message.contains("too large"),
        "unexpected error: {message}"
    );
}

#[test]
fn jsonl_logger_stops_after_partial_write_error() {
    let buffer = SharedBuffer::default();
    let writer = FailAfterCallsWriter {
        buffer: buffer.clone(),
        calls: 0,
        fail_on_call: 1,
        partial: true,
    };
    let mut logger = JsonlLogger::new(writer);
    Observer::on_event(&mut logger, &ObserverEvent::TreeTickStarted { sequence: 1 });
    let after_error = buffer.bytes();
    assert!(!after_error.is_empty());
    assert!(logger.last_error().is_some());
    Observer::on_event(&mut logger, &ObserverEvent::TreeTickStarted { sequence: 2 });
    assert_eq!(buffer.bytes(), after_error, "no bytes may follow a framing error");
}

#[test]
fn file_logger2_stops_after_partial_record_error() {
    let buffer = SharedBuffer::default();
    // Header writes: magic, version+len? FileLogger2 uses a single write_all for header first.
    let writer = FailAfterCallsWriter {
        buffer: buffer.clone(),
        calls: 0,
        fail_on_call: 2,
        partial: true,
    };
    let mut logger = FileLogger2::new(writer, "<root/>");
    Observer::on_event(&mut logger, &state_event(0, NodeState::Idle, NodeState::Success));
    let after_error = buffer.bytes();
    assert!(logger.last_error().is_some());
    Observer::on_event(&mut logger, &state_event(0, NodeState::Success, NodeState::Failure));
    assert_eq!(buffer.bytes(), after_error, "no bytes may follow a framing error");
}

#[test]
fn minitrace_retains_event_after_transient_write_error() {
    let buffer = SharedBuffer::default();
    let writer = FailAfterCallsWriter {
        buffer: buffer.clone(),
        calls: 0,
        fail_on_call: 2,
        partial: false,
    };
    let mut logger = MinitraceLogger::with_writer(writer);
    Observer::on_event(&mut logger, &state_event(0, NodeState::Idle, NodeState::Success));
    assert!(logger.flush().is_err());
    logger.flush().unwrap();
    logger.finish().unwrap();
    let text = String::from_utf8(buffer.bytes()).unwrap();
    let trace: serde_json::Value = serde_json::from_str(&text).unwrap();
    let events = trace["traceEvents"].as_array().unwrap();
    assert!(!events.is_empty(), "event should be written on retry: {text}");
}

#[test]
fn rotating_jsonl_logger_reopens_replaced_file_from_stale_handle() {
    let path = temp_path("rotate.jsonl");
    let mut rotating =
        JsonlLogger::to_rotating_file_with_backups(&path, 1, 2).unwrap();
    let mut stale = JsonlLogger::append_file(&path).unwrap();
    Observer::on_event(&mut rotating, &ObserverEvent::TreeTickStarted { sequence: 1 });
    Observer::on_event(&mut rotating, &ObserverEvent::TreeTickStarted { sequence: 2 });
    Observer::on_event(&mut stale, &ObserverEvent::TreeTickStarted { sequence: 3 });
    let current = std::fs::read_to_string(&path).unwrap();
    assert!(
        current.contains("\"sequence\":3"),
        "stale handle should append to the current file: {current}"
    );
    for suffix in ["", ".1", ".2", ".lock"] {
        let mut p = path.as_os_str().to_os_string();
        p.push(suffix);
        let _ = std::fs::remove_file(PathBuf::from(p));
    }
}

#[cfg(feature = "sqlite")]
mod sqlite_tests {
    use super::*;
    use playact2::{TreeBuilder, always_success};
    use playact2_logger::SqliteLogger;

    #[test]
    fn sqlite_append_session_timestamps_stay_after_existing_rows() {
        let path = temp_path("append").with_extension("db3");
        {
            let logger = SqliteLogger::to_file(&path, "<root>A</root>", false).unwrap();
            logger
                .exec_sql_statement(
                    "INSERT INTO Transitions (timestamp, session_id, node_uid, duration, state, extra_data) \
                     VALUES (9000000000000000, 1, 0, NULL, 2, NULL);",
                )
                .unwrap();
        }
        {
            let logger = SqliteLogger::to_file(&path, "<root>B</root>", true).unwrap();
            let mut tree = TreeBuilder::new()
                .with_observer(Box::new(logger))
                .build(always_success())
                .unwrap();
            tree.tick_once().unwrap();
        }
        let conn = rusqlite::Connection::open(&path).unwrap();
        let max_ts: i64 = conn
            .query_row(
                "SELECT MAX(timestamp) FROM Transitions WHERE session_id = 2",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert!(max_ts > 9000000000000000, "timestamp {max_ts} collided with existing rows");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn sqlite_overwrite_removes_stale_sidecars() {
        let path = temp_path("sidecar").with_extension("db3");
        for suffix in ["-wal", "-shm", "-journal"] {
            let mut p = path.as_os_str().to_os_string();
            p.push(suffix);
            std::fs::write(PathBuf::from(p), b"stale").unwrap();
        }
        let logger = SqliteLogger::to_file(&path, "<root/>", false).unwrap();
        drop(logger);
        for suffix in ["-wal", "-shm", "-journal"] {
            let mut p = path.as_os_str().to_os_string();
            p.push(suffix);
            assert!(
                !PathBuf::from(&p).exists(),
                "stale sidecar {suffix} should be removed"
            );
        }
        let _ = std::fs::remove_file(&path);
    }
}
