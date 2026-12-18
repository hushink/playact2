use std::io::{self, Write};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use playact2::*;
use playact2_logger::*;

#[derive(Clone, Default)]
struct SharedBuffer(Arc<Mutex<Vec<u8>>>);

impl SharedBuffer {
    fn lines(&self) -> Vec<String> {
        String::from_utf8(self.0.lock().unwrap().clone())
            .unwrap()
            .lines()
            .map(ToString::to_string)
            .collect()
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

struct SlowNode {
    clock: ManualClock,
    duration: Duration,
}

impl Node for SlowNode {
    fn tick(&mut self, _ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        self.clock.advance(self.duration);
        Ok(Status::Success)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

fn transition(node: u32, old: NodeState, new: NodeState) -> ObserverEvent {
    ObserverEvent::NodeStateChanged(NodeStateChange {
        node: NodeId::new(node),
        old,
        new,
        tick_seq: 1,
    })
}

fn meta(elapsed_ms: u64, tick_duration_ms: Option<u64>) -> EventMeta {
    let base = std::time::Instant::now();
    EventMeta {
        timestamp: base,
        elapsed: Duration::from_millis(elapsed_ms),
        tick_duration: tick_duration_ms.map(Duration::from_millis),
    }
}

#[test]
fn jsonl_logger_enabled_and_idle_transition_controls() {
    let buffer = SharedBuffer::default();
    let mut logger = JsonlLogger::new(buffer.clone());
    assert!(logger.enabled());
    assert!(logger.shows_transition_to_idle());
    assert_eq!(logger.timestamp_type(), TimestampType::Absolute);

    logger.on_event(&transition(0, NodeState::Running, NodeState::Idle));
    assert_eq!(buffer.lines().len(), 1);

    logger.enable_transition_to_idle(false);
    assert!(!logger.shows_transition_to_idle());
    logger.on_event(&transition(0, NodeState::Running, NodeState::Idle));
    assert_eq!(buffer.lines().len(), 1);
    logger.on_event(&transition(0, NodeState::Idle, NodeState::Success));
    assert_eq!(buffer.lines().len(), 2);

    logger.set_enabled(false);
    assert!(!logger.enabled());
    logger.on_event(&transition(0, NodeState::Running, NodeState::Success));
    assert_eq!(buffer.lines().len(), 2);

    logger.set_enabled(true);
    logger.on_event(&transition(0, NodeState::Running, NodeState::Success));
    assert_eq!(buffer.lines().len(), 3);
}

#[test]
fn jsonl_logger_records_engine_timestamps_and_tick_duration_in_audit_mode() {
    let clock = ManualClock::new();
    let buffer = SharedBuffer::default();
    let mut logger = JsonlLogger::new(buffer.clone());
    logger.set_audit_metadata(true);
    logger.set_timestamp_type(TimestampType::Absolute);
    assert!(logger.audit_metadata());

    let mut tree = TreeBuilder::new()
        .with_clock(Box::new(clock.clone()))
        .with_observer(Box::new(logger))
        .build(node(SlowNode {
            clock: clock.clone(),
            duration: Duration::from_millis(20),
        }))
        .unwrap();
    tree.tick_once().unwrap();

    let bytes = buffer.0.lock().unwrap().clone();
    let lines = read_audit_jsonl(io::Cursor::new(&bytes)).unwrap();
    assert_eq!(lines.len(), 3, "{lines:?}");
    assert_eq!(lines[0].elapsed_us, 0);
    assert_eq!(lines[0].tick_duration_us, None);
    assert!(matches!(
        lines[0].event,
        LogEvent::TreeTickStarted { sequence: 1 }
    ));
    assert_eq!(lines[1].elapsed_us, 20_000);
    assert_eq!(lines[1].tick_duration_us, None);
    assert_eq!(lines[2].elapsed_us, 20_000);
    assert_eq!(lines[2].tick_duration_us, Some(20_000));
    assert!(matches!(
        lines[2].event,
        LogEvent::TreeTickFinished {
            sequence: 1,
            root_state: LogNodeState::Success
        }
    ));
    // A plain read_jsonl can still read audit fields (extra fields are ignored).
    assert_eq!(
        read_jsonl(io::Cursor::new(&bytes)).unwrap().len(),
        lines.len()
    );
}

#[test]
fn jsonl_logger_relative_timestamps_start_at_first_event() {
    let buffer = SharedBuffer::default();
    let mut logger = JsonlLogger::new(buffer.clone());
    logger.set_timestamp_type(TimestampType::Relative);

    Observer::on_event_with_meta(
        &mut logger,
        &transition(0, NodeState::Idle, NodeState::Running),
        &meta(5, None),
    );
    Observer::on_event_with_meta(
        &mut logger,
        &transition(0, NodeState::Running, NodeState::Success),
        &meta(12, None),
    );
    Observer::on_event_with_meta(
        &mut logger,
        &transition(0, NodeState::Success, NodeState::Idle),
        &meta(30, None),
    );

    let bytes = buffer.0.lock().unwrap().clone();
    let lines = read_audit_jsonl(io::Cursor::new(&bytes)).unwrap();
    assert_eq!(lines[0].elapsed_us, 0);
    assert_eq!(lines[1].elapsed_us, 7_000);
    assert_eq!(lines[2].elapsed_us, 25_000);
}
