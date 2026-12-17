use std::io::{self, Write};
use std::sync::{Arc, Mutex};

use playact2::*;
use playact2_logger::*;
use serde_json::json;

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

#[derive(Debug, Clone, PartialEq)]
struct Custom(u8);

struct WriterNode {
    out: Output<u32>,
}

impl Node for WriterNode {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        self.out.set(ctx, 7)?;
        Ok(Status::Success)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

#[test]
fn jsonl_logger_writes_one_line_per_observer_event() {
    let buffer = SharedBuffer::default();
    let logger = JsonlLogger::new(buffer.clone());
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(logger))
        .build(
            node(WriterNode {
                out: Output::new(Key::new("out")),
            })
            .named("writer"),
        )
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);

    let lines = buffer.lines();
    assert_eq!(lines.len(), 4, "{lines:?}");
    let parsed: Vec<LogLine> = lines
        .iter()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let mut events = parsed.into_iter().map(|line| line.event);

    assert_eq!(
        events.next(),
        Some(LogEvent::TreeTickStarted { sequence: 1 })
    );
    match events.next().unwrap() {
        LogEvent::BlackboardChanged { key, change } => {
            assert_eq!(key, "out");
            match change {
                LogBlackboardChange::Written { value } => {
                    assert_eq!(value.value, Some(json!(7)));
                    assert!(value.type_name.contains("u32"));
                }
                other => panic!("unexpected change: {other:?}"),
            }
        }
        other => panic!("unexpected event: {other:?}"),
    }
    assert_eq!(
        events.next(),
        Some(LogEvent::NodeStateChanged {
            node: 0,
            old: LogNodeState::Idle,
            new: LogNodeState::Success,
            tick_seq: 1,
        })
    );
    assert_eq!(
        events.next(),
        Some(LogEvent::TreeTickFinished {
            sequence: 1,
            root_state: LogNodeState::Success,
        })
    );
    assert!(events.next().is_none());
}

#[test]
fn jsonl_logger_serializes_error_removed_and_unserializable_values() {
    let buffer = SharedBuffer::default();
    let mut logger = JsonlLogger::new(buffer.clone());

    logger.on_event(&ObserverEvent::BlackboardChanged(
        BlackboardChange::removed("gone"),
    ));
    logger.on_event(&ObserverEvent::BlackboardChanged(
        BlackboardChange::written("custom", ValueView::new(Custom(1))),
    ));
    logger.on_event(&ObserverEvent::NodeError(NodeErrorEvent {
        node: NodeId::new(2),
        message: "boom".into(),
    }));
    logger.on_event(&ObserverEvent::NodeStateChanged(NodeStateChange {
        node: NodeId::new(1),
        old: NodeState::Idle,
        new: NodeState::Running,
        tick_seq: 3,
    }));

    let parsed: Vec<LogLine> = buffer
        .lines()
        .iter()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let mut events = parsed.into_iter().map(|line| line.event);

    assert_eq!(
        events.next(),
        Some(LogEvent::BlackboardChanged {
            key: "gone".into(),
            change: LogBlackboardChange::Removed,
        })
    );
    match events.next().unwrap() {
        LogEvent::BlackboardChanged { key, change } => {
            assert_eq!(key, "custom");
            match change {
                LogBlackboardChange::Written { value } => {
                    assert_eq!(value.value, None);
                    assert!(value.type_name.contains("Custom"));
                }
                other => panic!("unexpected change: {other:?}"),
            }
        }
        other => panic!("unexpected event: {other:?}"),
    }
    assert_eq!(
        events.next(),
        Some(LogEvent::NodeError {
            node: 2,
            message: "boom".into(),
        })
    );
    assert_eq!(
        events.next(),
        Some(LogEvent::NodeStateChanged {
            node: 1,
            old: LogNodeState::Idle,
            new: LogNodeState::Running,
            tick_seq: 3,
        })
    );
}

#[test]
fn jsonl_logger_to_file_writes_lines() {
    let path =
        std::env::temp_dir().join(format!("playact2_logger_test_{}.jsonl", std::process::id()));
    let mut logger = JsonlLogger::to_file(&path).unwrap();
    logger.on_event(&ObserverEvent::TreeTickStarted { sequence: 5 });
    logger.flush().unwrap();
    drop(logger);

    let text = std::fs::read_to_string(&path).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 1);
    let line: LogLine = serde_json::from_str(lines[0]).unwrap();
    assert_eq!(line.event, LogEvent::TreeTickStarted { sequence: 5 });
    let _ = std::fs::remove_file(&path);
}

struct FailingWriter;

impl Write for FailingWriter {
    fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
        Err(io::Error::other("disk full"))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn jsonl_logger_records_write_errors() {
    let mut logger = JsonlLogger::new(FailingWriter);
    assert!(logger.last_error().is_none());
    logger.on_event(&ObserverEvent::TreeTickStarted { sequence: 1 });
    let error = logger.last_error().expect("write error recorded");
    assert!(error.contains("disk full"), "{error}");
}

struct FlipNode {
    calls: u32,
}

impl Node for FlipNode {
    fn tick(&mut self, _ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        self.calls += 1;
        Ok(if self.calls == 1 {
            Status::Running
        } else {
            Status::Success
        })
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

struct FailNode;

impl Node for FailNode {
    fn tick(&mut self, _ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        Err(NodeError::new("boom"))
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

#[test]
fn statistics_observer_counts_tree_and_node_transitions() {
    let observer = StatisticsObserver::new();
    let handle = observer.handle();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(observer))
        .build(node(FlipNode { calls: 0 }))
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    let stats = handle.stats();
    assert_eq!(stats.ticks_started, 1);
    assert_eq!(stats.ticks_finished, 1);
    assert_eq!(stats.nodes[&0].running, 1);
    assert_eq!(stats.nodes[&0].success, 0);

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    let stats = handle.stats();
    assert_eq!(stats.ticks_started, 2);
    assert_eq!(stats.ticks_finished, 2);
    assert_eq!(stats.nodes[&0].running, 1);
    assert_eq!(stats.nodes[&0].success, 1);

    handle.reset();
    let stats = handle.stats();
    assert_eq!(stats.ticks_started, 0);
    assert!(stats.nodes.is_empty());
}

#[test]
fn statistics_observer_counts_node_errors_without_finished_tick() {
    let observer = StatisticsObserver::new();
    let handle = observer.handle();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(observer))
        .build(node(FailNode))
        .unwrap();

    assert!(tree.tick_once().is_err());
    let stats = handle.stats();
    assert_eq!(stats.ticks_started, 1);
    assert_eq!(stats.ticks_finished, 0);
    assert_eq!(stats.nodes[&0].errors, 1);
    assert_eq!(stats.nodes[&0].failure, 0);
}

#[test]
fn statistics_handle_is_cloneable_and_serializable() {
    let observer = StatisticsObserver::new();
    let handle = observer.handle();
    let cloned = handle.clone();
    let mut observer = observer;
    observer.on_event(&ObserverEvent::NodeStateChanged(NodeStateChange {
        node: NodeId::new(0),
        old: NodeState::Idle,
        new: NodeState::Skipped,
        tick_seq: 1,
    }));
    let stats = cloned.stats();
    assert_eq!(stats.nodes[&0].skipped, 1);
    let json = serde_json::to_value(&stats).unwrap();
    assert_eq!(json["nodes"]["0"]["skipped"], 1);
}
