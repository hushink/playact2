use std::fs;

use playact2::*;
use playact2_logger::{JsonlLogger, read_jsonl_file};

fn temp_log(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "playact2_logger_append_{}_{}_{}.jsonl",
        std::process::id(),
        name,
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ))
}

#[test]
fn append_file_preserves_previous_log_lines() {
    let path = temp_log("append");
    let _ = fs::remove_file(&path);

    let logger = JsonlLogger::to_file(&path).unwrap();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(logger))
        .build(always_success())
        .unwrap();
    tree.tick_once().unwrap();
    drop(tree);

    let logger = JsonlLogger::append_file(&path).unwrap();
    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(logger))
        .build(always_failure())
        .unwrap();
    tree.tick_once().unwrap();
    drop(tree);

    let lines = read_jsonl_file(&path).unwrap();
    assert_eq!(lines.len(), 6, "{lines:?}");
    let _ = fs::remove_file(&path);
}
