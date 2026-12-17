use std::collections::BTreeMap;
use std::io::{self, Cursor, Write};
use std::sync::{Arc, Mutex};

use playact2::{AlwaysSuccess, NodeState, SetBlackboard, TreeBuilder, node, seq};
use playact2_logger::{
    JsonlLogger, LogBlackboardChange, LogEvent, LogLine, LogNodeError, LogNodeState, LogReadError,
    LogReplay, LogReplayState, LogValue, read_jsonl, read_jsonl_file,
};
use serde_json::json;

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

fn sample_lines() -> Vec<LogLine> {
    vec![
        LogLine {
            elapsed_us: 10,
            event: LogEvent::TreeTickStarted { sequence: 1 },
        },
        LogLine {
            elapsed_us: 20,
            event: LogEvent::NodeStateChanged {
                node: 0,
                old: LogNodeState::Idle,
                new: LogNodeState::Running,
                tick_seq: 1,
            },
        },
        LogLine {
            elapsed_us: 30,
            event: LogEvent::BlackboardChanged {
                key: "x".into(),
                change: LogBlackboardChange::Written {
                    value: LogValue {
                        type_name: "i64".into(),
                        value: Some(json!(1)),
                    },
                },
            },
        },
        LogLine {
            elapsed_us: 40,
            event: LogEvent::NodeError {
                node: 0,
                message: "boom".into(),
            },
        },
        LogLine {
            elapsed_us: 50,
            event: LogEvent::TreeTickFinished {
                sequence: 1,
                root_state: LogNodeState::Success,
            },
        },
        LogLine {
            elapsed_us: 60,
            event: LogEvent::BlackboardChanged {
                key: "x".into(),
                change: LogBlackboardChange::Removed,
            },
        },
    ]
}

#[test]
fn log_replay_state_reconstructs_from_lines() {
    let lines = sample_lines();
    let mut state = LogReplayState::default();

    state.apply_line(&lines[0]);
    assert_eq!(state.tick_sequence, 1);
    assert_eq!(state.elapsed_us, 10);
    assert_eq!(state.events_applied, 1);

    state.apply_line(&lines[1]);
    assert_eq!(state.nodes.get(&0), Some(&LogNodeState::Running));

    state.apply_line(&lines[2]);
    assert_eq!(state.blackboard.get("x"), lines[2].blackboard_value());

    state.apply_line(&lines[3]);
    assert_eq!(
        state.errors,
        vec![LogNodeError {
            node: 0,
            message: "boom".into()
        }]
    );

    state.apply_line(&lines[4]);
    assert_eq!(state.root_state, Some(LogNodeState::Success));
    assert_eq!(state.tick_sequence, 1);

    state.apply_line(&lines[5]);
    assert!(!state.blackboard.contains_key("x"));
    assert_eq!(state.elapsed_us, 60);
    assert_eq!(state.events_applied, 6);
    assert_eq!(state, LogReplayState::from_lines(&lines));
}

trait LineHelper {
    fn blackboard_value(&self) -> Option<&LogValue>;
}

impl LineHelper for LogLine {
    fn blackboard_value(&self) -> Option<&LogValue> {
        match &self.event {
            LogEvent::BlackboardChanged {
                change: LogBlackboardChange::Written { value },
                ..
            } => Some(value),
            _ => None,
        }
    }
}

#[test]
fn log_replay_cursor_seek_rewind_and_finish() {
    let lines = sample_lines();
    let mut replay = LogReplay::new(lines.clone());
    assert_eq!(replay.event_count(), lines.len());
    assert_eq!(replay.lines(), lines.as_slice());
    assert_eq!(replay.cursor(), 0);
    assert_eq!(replay.state(), &LogReplayState::default());
    assert_eq!(replay.current_line(), None);
    assert_eq!(replay.next_line(), Some(&lines[0]));
    assert!(!replay.is_finished());

    assert_eq!(replay.step(), Some(&lines[0]));
    assert_eq!(replay.cursor(), 1);
    assert_eq!(replay.state().elapsed_us, 10);
    assert_eq!(replay.current_line(), Some(&lines[0]));
    assert_eq!(replay.next_line(), Some(&lines[1]));

    assert!(replay.seek(4));
    assert_eq!(replay.cursor(), 4);
    assert_eq!(replay.state(), &LogReplayState::from_lines(&lines[..4]));
    assert_eq!(replay.state().root_state, None);

    let before = replay.state().clone();
    assert!(!replay.seek(lines.len() + 1));
    assert_eq!(replay.cursor(), 4);
    assert_eq!(replay.state(), &before);

    assert!(replay.seek(0));
    assert_eq!(replay.state(), &LogReplayState::default());

    replay.finish();
    assert_eq!(replay.cursor(), lines.len());
    assert_eq!(replay.state(), &LogReplayState::from_lines(&lines));
    assert!(replay.is_finished());
    assert_eq!(replay.next_line(), None);
    assert_eq!(replay.step(), None);

    replay.rewind();
    assert_eq!(replay.cursor(), 0);
    assert_eq!(replay.state(), &LogReplayState::default());
    assert_eq!(replay.state().nodes, BTreeMap::new());
}

#[test]
fn jsonl_logger_output_reads_back_and_replays_live_tree() {
    let buffer = SharedBuffer::default();
    let logger = JsonlLogger::new(buffer.clone());
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(logger))
        .build(
            seq()
                .child(node(AlwaysSuccess::new()))
                .child(node(SetBlackboard::new("result", "value"))),
        )
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);

    let bytes = buffer.bytes();
    let lines = read_jsonl(Cursor::new(&bytes)).unwrap();
    assert!(!lines.is_empty());

    let mut replay = LogReplay::new(lines.clone());
    replay.finish();
    let state = replay.state();
    assert_eq!(state.root_state, Some(LogNodeState::Success));
    assert_eq!(state.tick_sequence, 1);
    assert_eq!(
        state.blackboard.get("result"),
        Some(&LogValue::from_value_view(
            tree.blackboard().get_view("result").unwrap()
        ))
    );
    let snapshot = tree.tree_snapshot();
    for node_snapshot in &snapshot.nodes {
        assert_eq!(
            state.nodes.get(&node_snapshot.id.raw()),
            Some(&LogNodeState::from(node_snapshot.state)),
            "node {}",
            node_snapshot.full_path
        );
    }
    assert!(state.errors.is_empty());
    assert_eq!(state.events_applied, lines.len());

    let dir = std::env::temp_dir().join(format!("playact2-log-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("run.jsonl");
    std::fs::write(&path, &bytes).unwrap();
    assert_eq!(read_jsonl_file(&path).unwrap(), lines);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn read_jsonl_reports_io_and_parse_errors_with_line_numbers() {
    let lines = read_jsonl(Cursor::new(
        b"\n{\"elapsed_us\":1,\"event\":{\"type\":\"tree_tick_started\",\"sequence\":2}}\n\n",
    ))
    .unwrap();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].elapsed_us, 1);

    let err = read_jsonl(Cursor::new(
        b"{\"elapsed_us\":1,\"event\":{\"type\":\"tree_tick_started\",\"sequence\":1}}\nnot json\n",
    ))
    .unwrap_err();
    match err {
        LogReadError::Parse { line, message } => {
            assert_eq!(line, 2);
            assert!(!message.is_empty());
        }
        other => panic!("unexpected error: {other:?}"),
    }

    let err = read_jsonl_file("definitely-missing-playact2-log.jsonl").unwrap_err();
    assert!(matches!(err, LogReadError::Io(_)), "{err}");
}
