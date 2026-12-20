use std::io::{self, Cursor, Write};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use playact2::*;
use playact2_logger::{BTLOG_MAGIC, BtLogError, FileLogger2, LogNodeState, read_btlog};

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

fn transition(node: u32, old: NodeState, new: NodeState, tick_seq: u64) -> ObserverEvent {
    ObserverEvent::NodeStateChanged(NodeStateChange {
        node: NodeId::new(node),
        old,
        new,
        tick_seq,
    })
}

fn meta(elapsed_ms: u64) -> EventMeta {
    EventMeta {
        timestamp: std::time::Instant::now(),
        elapsed: Duration::from_millis(elapsed_ms),
        tick_duration: None,
    }
}

#[test]
fn file_logger2_writes_btlog_header_and_transitions_roundtrip() {
    let xml =
        "<root PLAYACT_format=\"1\"><BehaviorTree ID=\"Main\"><AlwaysSuccess/></BehaviorTree></root>";
    let buffer = SharedBuffer::default();
    let mut logger = FileLogger2::new(buffer.clone(), xml);
    Observer::on_event_with_meta(
        &mut logger,
        &transition(0, NodeState::Idle, NodeState::Running, 1),
        &meta(0),
    );
    Observer::on_event_with_meta(
        &mut logger,
        &transition(0, NodeState::Running, NodeState::Success, 1),
        &meta(15),
    );
    Observer::on_event_with_meta(
        &mut logger,
        &transition(0, NodeState::Success, NodeState::Idle, 2),
        &meta(30),
    );
    logger.flush().unwrap();

    let bytes = buffer.bytes();
    assert!(bytes.starts_with(BTLOG_MAGIC));
    let parsed = read_btlog(Cursor::new(bytes)).unwrap();
    assert_eq!(parsed.xml, xml);
    assert_eq!(parsed.transitions.len(), 3);
    assert_eq!(parsed.transitions[0].timestamp_us, 0);
    assert_eq!(parsed.transitions[0].node_uid, 0);
    assert_eq!(parsed.transitions[0].status, LogNodeState::Running);
    assert_eq!(parsed.transitions[1].timestamp_us, 15_000);
    assert_eq!(parsed.transitions[1].status, LogNodeState::Success);
    assert_eq!(parsed.transitions[2].timestamp_us, 30_000);
    assert_eq!(parsed.transitions[2].status, LogNodeState::Idle);
}

#[test]
fn file_logger2_controls_and_idle_filter() {
    let buffer = SharedBuffer::default();
    let mut logger = FileLogger2::new(buffer.clone(), "<root/>");
    logger.enable_transition_to_idle(false);
    Observer::on_event_with_meta(
        &mut logger,
        &transition(0, NodeState::Running, NodeState::Idle, 1),
        &meta(0),
    );
    logger.set_enabled(false);
    Observer::on_event_with_meta(
        &mut logger,
        &transition(0, NodeState::Idle, NodeState::Success, 1),
        &meta(10),
    );
    logger.set_enabled(true);
    Observer::on_event_with_meta(
        &mut logger,
        &transition(0, NodeState::Idle, NodeState::Failure, 2),
        &meta(20),
    );
    logger.flush().unwrap();

    let parsed = read_btlog(Cursor::new(buffer.bytes())).unwrap();
    assert_eq!(parsed.transitions.len(), 1);
    assert_eq!(parsed.transitions[0].status, LogNodeState::Failure);
}

#[test]
fn file_logger2_rejects_wrong_extension_and_malformed_btlog() {
    let path = std::env::temp_dir().join(format!(
        "playact2-logger2-{}-wrong.jsonl",
        std::process::id()
    ));
    let err = match FileLogger2::to_file(&path, "<root/>") {
        Ok(_) => panic!("expected extension error"),
        Err(err) => err,
    };
    assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
    assert!(!path.exists());

    let err = read_btlog(Cursor::new(b"not-a-btlog".to_vec())).unwrap_err();
    assert!(matches!(err, BtLogError::InvalidFormat(_)), "{err}");

    let mut bytes = Vec::new();
    bytes.extend_from_slice(BTLOG_MAGIC);
    bytes.push(2);
    bytes.extend_from_slice(&0i32.to_le_bytes());
    bytes.extend_from_slice(&0i64.to_le_bytes());
    let err = read_btlog(Cursor::new(bytes)).unwrap_err();
    assert!(matches!(err, BtLogError::UnsupportedVersion(2)), "{err}");
}
