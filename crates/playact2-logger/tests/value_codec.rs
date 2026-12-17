use std::io::{self, Write};
use std::sync::{Arc, Mutex};

use playact2::*;
use playact2_logger::*;
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Clone, Default)]
struct SharedBuffer(Arc<Mutex<Vec<u8>>>);

impl SharedBuffer {
    fn text(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Position {
    x: i32,
    y: i32,
}

#[test]
fn jsonl_logger_with_json_codec_encodes_custom_blackboard_values() {
    let type_name = std::any::type_name::<Position>();
    let buffer = SharedBuffer::default();
    let logger = JsonlLogger::new(buffer.clone()).with_json_value_codec::<Position>();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(logger))
        .build(always_success())
        .unwrap();
    tree.set_blackboard(&Key::<Position>::new("pos"), Position { x: 5, y: 6 })
        .unwrap();
    tree.set_blackboard(&Key::<u32>::new("count"), 9).unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);

    let lines = read_jsonl(buffer.text().as_bytes()).unwrap();
    let events: Vec<&LogEvent> = lines.iter().map(|line| &line.event).collect();
    let pos = events
        .iter()
        .find_map(|event| match event {
            LogEvent::BlackboardChanged { key, change } if key == "pos" => Some(change),
            _ => None,
        })
        .expect("pos blackboard change logged");
    match pos {
        LogBlackboardChange::Written { value } => {
            assert_eq!(value.type_name, type_name);
            assert_eq!(value.value, Some(json!({"x": 5, "y": 6})));
        }
        other => panic!("unexpected change: {other:?}"),
    }
    let count = events
        .iter()
        .find_map(|event| match event {
            LogEvent::BlackboardChanged { key, change } if key == "count" => Some(change),
            _ => None,
        })
        .expect("count blackboard change logged");
    match count {
        LogBlackboardChange::Written { value } => {
            assert_eq!(value.value, Some(json!(9)));
        }
        other => panic!("unexpected change: {other:?}"),
    }

    let mut replay = LogReplay::from_slice(&lines);
    replay.finish();
    let state = replay.state();
    assert_eq!(state.blackboard["pos"].value, Some(json!({"x": 5, "y": 6})));
}

#[test]
fn jsonl_logger_without_codec_keeps_custom_value_type_name_only() {
    let buffer = SharedBuffer::default();
    let logger = JsonlLogger::new(buffer.clone());
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(logger))
        .build(always_success())
        .unwrap();
    tree.set_blackboard(&Key::<Position>::new("pos"), Position { x: 1, y: 2 })
        .unwrap();
    drop(tree);

    let lines = read_jsonl(buffer.text().as_bytes()).unwrap();
    let value = lines
        .iter()
        .find_map(|line| match &line.event {
            LogEvent::BlackboardChanged {
                key,
                change: LogBlackboardChange::Written { value },
            } if key == "pos" => Some(value),
            _ => None,
        })
        .expect("pos blackboard change logged");
    assert_eq!(value.type_name, std::any::type_name::<Position>());
    assert_eq!(value.value, None);
}
