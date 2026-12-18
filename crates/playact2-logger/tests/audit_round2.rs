use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use playact2::NodeErrorEvent;
use playact2::{EventMeta, NodeId, NodeState, NodeStateChange, Observer, ObserverEvent};
use playact2_logger::{FileLogger2, JsonlLogger, MinitraceLogger, StdCoutLogger, read_jsonl_file};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "playact2_logger_round2_{}_{}_{}",
        std::process::id(),
        tag,
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn state_event(node: u32, old: NodeState, new: NodeState) -> ObserverEvent {
    ObserverEvent::NodeStateChanged(NodeStateChange {
        node: NodeId::new(node),
        old,
        new,
        tick_seq: 1,
    })
}

#[test]
fn jsonl_writer_rejects_lines_larger_than_reader_limit() {
    let buffer = SharedBuffer::default();
    let mut logger = JsonlLogger::new(buffer.clone());
    let event = ObserverEvent::NodeError(NodeErrorEvent {
        node: NodeId::new(0),
        message: "x".repeat(4 * 1024 * 1024 + 1024),
    });
    Observer::on_event(&mut logger, &event);
    assert!(
        logger.last_error().is_some(),
        "oversized line must be rejected"
    );
    assert!(
        buffer.bytes().is_empty(),
        "no partial oversized line is written"
    );
}

#[test]
fn stdout_logger_stops_after_partial_write_failure() {
    let buffer = SharedBuffer::default();
    let mut logger = StdCoutLogger::with_writer(PartialThenFailWriter {
        buffer: buffer.clone(),
        calls: 0,
    });
    Observer::on_event(
        &mut logger,
        &state_event(0, NodeState::Idle, NodeState::Success),
    );
    assert!(logger.last_error().is_some());
    let after_failure = buffer.bytes();
    Observer::on_event(
        &mut logger,
        &state_event(0, NodeState::Success, NodeState::Failure),
    );
    assert_eq!(
        buffer.bytes(),
        after_failure,
        "must not keep writing after failure"
    );
}

#[test]
fn jsonl_append_repairs_a_partial_trailing_line() {
    let dir = temp_dir("partial_tail");
    let path = dir.join("log.jsonl");
    {
        let logger = JsonlLogger::to_file(&path).unwrap();
        let mut tree = playact2::TreeBuilder::new()
            .with_observer(Box::new(logger))
            .build(playact2::always_success())
            .unwrap();
        tree.tick_once().unwrap();
    }
    {
        let mut file = OpenOptions::new().append(true).open(&path).unwrap();
        file.write_all(b"{\"elapsed_us\":0,\"event\":").unwrap();
        file.flush().unwrap();
    }
    {
        let logger = JsonlLogger::append_file(&path).unwrap();
        let mut tree = playact2::TreeBuilder::new()
            .with_observer(Box::new(logger))
            .build(playact2::always_failure())
            .unwrap();
        tree.tick_once().unwrap();
    }
    let lines = read_jsonl_file(&path).unwrap();
    assert_eq!(
        lines.len(),
        6,
        "partial tail must be discarded before appending"
    );
    let _ = fs::remove_dir_all(&dir);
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

struct PartialThenFailWriter {
    buffer: SharedBuffer,
    calls: usize,
}

impl Write for PartialThenFailWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.calls += 1;
        match self.calls {
            1 => {
                let part = buf.len().min(4);
                self.buffer
                    .0
                    .lock()
                    .unwrap()
                    .extend_from_slice(&buf[..part]);
                Ok(part)
            }
            2 => Err(io::Error::other("partial failure")),
            _ => {
                self.buffer.0.lock().unwrap().extend_from_slice(buf);
                Ok(buf.len())
            }
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn minitrace_partial_write_failure_is_terminal() {
    let buffer = SharedBuffer::default();
    let mut logger = MinitraceLogger::with_writer(PartialThenFailWriter {
        buffer: buffer.clone(),
        calls: 0,
    });
    Observer::on_event(
        &mut logger,
        &state_event(0, NodeState::Idle, NodeState::Success),
    );
    assert!(logger.flush().is_err());
    let after_partial = buffer.bytes();
    assert!(!after_partial.is_empty());
    assert!(
        logger.flush().is_err(),
        "a partial write must not be retried"
    );
    assert_eq!(buffer.bytes(), after_partial);
    assert!(logger.finish().is_err());
    assert_eq!(buffer.bytes(), after_partial);
}

#[test]
fn btlog_to_file_rejects_oversized_xml_without_truncating() {
    let dir = temp_dir("btlog_limit");
    let path = dir.join("tree.btlog");
    fs::write(&path, b"keep").unwrap();
    let huge = "x".repeat(16 * 1024 * 1024 + 1);
    let err = match FileLogger2::to_file(&path, huge) {
        Ok(_) => panic!("oversized XML must be rejected"),
        Err(err) => err,
    };
    assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
    assert_eq!(fs::read(&path).unwrap(), b"keep");
    let _ = fs::remove_dir_all(&dir);
}

#[cfg(feature = "sqlite")]
mod sqlite_tests {
    use super::*;
    use playact2::{
        Blackboard, NodeState, Observer, ObserverEvent, TreeBuilder, always_success, seq,
    };
    use playact2_logger::{SqliteExtraContext, SqliteLogger};
    use std::sync::atomic::AtomicUsize;

    fn meta(elapsed_us: u64) -> EventMeta {
        EventMeta {
            timestamp: std::time::Instant::now(),
            elapsed: Duration::from_micros(elapsed_us),
            tick_duration: None,
        }
    }

    #[test]
    fn sqlite_failed_transition_keeps_prior_timestamp_and_callback() {
        let dir = temp_dir("sqlite_fail");
        let path = dir.join("log.db3");
        let mut logger = SqliteLogger::to_file(&path, "<root/>", false).unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_ref = Arc::clone(&calls);
        logger.set_additional_callback(move |ctx: &SqliteExtraContext<'_>| {
            calls_ref.fetch_add(1, Ordering::SeqCst);
            format!("{}:{:?}->{:?}", ctx.path, ctx.old, ctx.new)
        });
        logger
            .exec_sql_statement(
                "CREATE TRIGGER fail_running BEFORE INSERT ON Transitions \
                 WHEN NEW.node_uid = 0 AND NEW.state = 1 \
                 BEGIN SELECT RAISE(ABORT, 'boom'); END;",
            )
            .unwrap();

        let running = state_event(0, NodeState::Idle, NodeState::Running);
        Observer::on_event_with_meta(&mut logger, &running, &meta(10));
        assert!(logger.last_error().is_some());
        assert_eq!(calls.load(Ordering::SeqCst), 0);

        let success = state_event(0, NodeState::Running, NodeState::Success);
        Observer::on_event_with_meta(&mut logger, &success, &meta(40));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        drop(logger);

        let conn = rusqlite::Connection::open(&path).unwrap();
        let rows: Vec<(Option<i64>, Option<String>)> = conn
            .prepare("SELECT duration, extra_data FROM Transitions WHERE node_uid = 0")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].0, None, "failed transition must not set duration");
        assert!(rows[0].1.is_some());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sqlite_tree_snapshot_rolls_back_on_insert_error() {
        let dir = temp_dir("sqlite_snapshot");
        let path = dir.join("log.db3");
        let tree = TreeBuilder::new()
            .build(seq().named("root").child(always_success().named("leaf")))
            .unwrap();
        let snapshot = tree.tree_snapshot();
        let mut logger = SqliteLogger::to_file(&path, "<root/>", false).unwrap();
        Observer::on_tree_snapshot(&mut logger, &snapshot);
        assert!(logger.last_error().is_none());

        logger
            .exec_sql_statement(
                "CREATE TRIGGER fail_leaf BEFORE INSERT ON Nodes \
                 WHEN NEW.node_uid = 1 \
                 BEGIN SELECT RAISE(ABORT, 'boom'); END;",
            )
            .unwrap();
        Observer::on_tree_snapshot(&mut logger, &snapshot);
        assert!(logger.last_error().is_some());
        drop(logger);

        let conn = rusqlite::Connection::open(&path).unwrap();
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM Nodes", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 2, "failed snapshot must preserve previous rows");
        let _ = fs::remove_dir_all(&dir);
    }
}
