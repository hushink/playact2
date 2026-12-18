use std::fs;
use std::io::ErrorKind;

use playact2::{Observer, ObserverEvent};
use playact2_logger::{JsonlLogger, LogEvent, read_jsonl_file};

fn temp_path(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "playact2_logger_rotate_multi_{}_{}_{}.jsonl",
        std::process::id(),
        name,
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ))
}

fn backup_path(path: &std::path::Path, index: usize) -> std::path::PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(format!(".{index}"));
    std::path::PathBuf::from(name)
}

fn sequences(path: &std::path::Path) -> Vec<u64> {
    read_jsonl_file(path)
        .unwrap()
        .into_iter()
        .map(|line| match line.event {
            LogEvent::TreeTickStarted { sequence } => sequence,
            other => panic!("unexpected event: {other:?}"),
        })
        .collect()
}

#[test]
fn rotating_file_keeps_configured_number_of_backups() {
    let path = temp_path("multi");
    let backups = [
        backup_path(&path, 1),
        backup_path(&path, 2),
        backup_path(&path, 3),
    ];
    let _ = fs::remove_file(&path);
    for backup in &backups {
        let _ = fs::remove_file(backup);
    }

    let mut logger = JsonlLogger::to_rotating_file_with_backups(&path, 200, 2).unwrap();
    for sequence in 1..=6 {
        logger.on_event(&ObserverEvent::TreeTickStarted { sequence });
    }
    assert_eq!(sequences(&path), vec![5, 6]);
    assert_eq!(sequences(&backups[0]), vec![3, 4]);
    assert_eq!(sequences(&backups[1]), vec![1, 2]);
    assert!(!backups[2].exists());

    // Rotating once more overwrites the oldest backup, keeping at most 2 backups.
    logger.on_event(&ObserverEvent::TreeTickStarted { sequence: 7 });
    logger.on_event(&ObserverEvent::TreeTickStarted { sequence: 8 });
    logger.on_event(&ObserverEvent::TreeTickStarted { sequence: 9 });
    assert_eq!(sequences(&path), vec![9]);
    assert_eq!(sequences(&backups[0]), vec![7, 8]);
    assert_eq!(sequences(&backups[1]), vec![5, 6]);
    assert!(!backups[2].exists());

    let _ = fs::remove_file(&path);
    for backup in &backups {
        let _ = fs::remove_file(backup);
    }
}

#[test]
fn rotating_file_rejects_zero_backups() {
    let path = temp_path("zero_backups");
    let err = match JsonlLogger::to_rotating_file_with_backups(&path, 200, 0) {
        Ok(_) => panic!("expected invalid input error"),
        Err(err) => err,
    };
    assert_eq!(err.kind(), ErrorKind::InvalidInput);
}
