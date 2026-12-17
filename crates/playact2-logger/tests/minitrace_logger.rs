use std::io::{self, Write};
use std::sync::{Arc, Mutex};

use playact2::*;
use playact2_logger::MinitraceLogger;
use serde_json::Value;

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

struct RunningThenSuccess {
    calls: u32,
}

impl Node for RunningThenSuccess {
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

#[test]
fn minitrace_logger_writes_chrome_trace_begin_end_and_instant_events() {
    let buffer = SharedBuffer::default();
    let logger = MinitraceLogger::with_writer(buffer.clone());
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(logger))
        .build(
            seq()
                .named("root")
                .child(node(RunningThenSuccess { calls: 0 }).named("worker"))
                .child(always_success().named("done")),
        )
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    tree.halt().unwrap();
    drop(tree);

    let trace: Value = serde_json::from_slice(&buffer.bytes()).unwrap();
    let events = trace["traceEvents"].as_array().unwrap();
    let phases: Vec<&str> = events
        .iter()
        .filter_map(|event| event["ph"].as_str())
        .collect();
    assert!(phases.contains(&"B"), "{trace}");
    assert!(phases.contains(&"E"), "{trace}");
    assert!(phases.contains(&"I"), "{trace}");
    let worker_begin = events
        .iter()
        .find(|event| event["ph"] == "B" && event["name"] == "worker");
    assert!(worker_begin.is_some(), "{trace}");
    assert_eq!(worker_begin.unwrap()["cat"], "Action");
    assert!(events.iter().any(|event| {
        event["ph"] == "I" && event["name"] == "done" && event["cat"] == "Action"
    }));
}
