use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use playact2::*;
use playact2_monitor::*;

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_path(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "playact2_monitor_replay_{}_{}_{}",
        std::process::id(),
        tag,
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir.join("recording.json")
}

#[test]
fn replay_json_text_roundtrip_and_invalid_json_error() {
    let monitor = Monitor::new();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(always_success())
        .unwrap();
    monitor.start_recording();
    tree.tick_once().unwrap();
    monitor.stop_recording();

    let replay = monitor.replay_recording();
    let json = replay.to_json().unwrap();
    let mut loaded = Replay::from_json(&json).unwrap();
    assert_eq!(loaded.event_count(), replay.event_count());
    loaded.finish();
    let mut expected = replay.clone();
    expected.finish();
    assert_eq!(loaded.state(), expected.state());

    let err = Replay::from_json("{not json").unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
}

#[test]
fn replay_json_file_roundtrip() {
    let monitor = Monitor::new();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(monitor.observer()))
        .build(always_success())
        .unwrap();
    monitor.start_recording();
    tree.tick_once().unwrap();
    monitor.stop_recording();

    let replay = monitor.replay_recording();
    let path = temp_path("file");
    replay.to_json_file(&path).unwrap();
    let loaded = Replay::from_json_file(&path).unwrap();
    assert_eq!(loaded.events(), replay.events());

    let missing = Replay::from_json_file(path.with_file_name("missing.json")).unwrap_err();
    assert_eq!(missing.kind(), std::io::ErrorKind::NotFound);
}
