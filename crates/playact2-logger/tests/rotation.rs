use std::fs;
use std::io::ErrorKind;

use playact2::{Observer, ObserverEvent};
use playact2_logger::{JsonlLogger, read_jsonl_file};

fn temp_path(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "playact2_logger_rotate_{}_{}_{}.jsonl",
        std::process::id(),
        name,
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ))
}

fn backup_path(path: &std::path::Path) -> std::path::PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(".1");
    std::path::PathBuf::from(name)
}

#[test]
fn rotating_file_rotates_to_backup_when_line_exceeds_limit() {
    let path = temp_path("rotate");
    let backup = backup_path(&path);
    let _ = fs::remove_file(&path);
    let _ = fs::remove_file(&backup);

    let mut logger = JsonlLogger::to_rotating_file(&path, 200).unwrap();
    for sequence in 1..=2 {
        logger.on_event(&ObserverEvent::TreeTickStarted { sequence });
    }
    assert_eq!(read_jsonl_file(&path).unwrap().len(), 2);
    assert!(!backup.exists());

    logger.on_event(&ObserverEvent::TreeTickStarted { sequence: 3 });
    let current = read_jsonl_file(&path).unwrap();
    let rotated = read_jsonl_file(&backup).unwrap();
    assert_eq!(current.len(), 1);
    assert_eq!(rotated.len(), 2);
    assert!(matches!(
        current[0].event,
        playact2_logger::LogEvent::TreeTickStarted { sequence: 3 }
    ));

    logger.on_event(&ObserverEvent::TreeTickStarted { sequence: 4 });
    let current = read_jsonl_file(&path).unwrap();
    assert_eq!(current.len(), 2);
    assert!(matches!(
        current[1].event,
        playact2_logger::LogEvent::TreeTickStarted { sequence: 4 }
    ));

    let _ = fs::remove_file(&path);
    let _ = fs::remove_file(&backup);
}

#[test]
fn rotating_file_rejects_zero_max_bytes() {
    let path = temp_path("zero");
    let err = match JsonlLogger::to_rotating_file(&path, 0) {
        Ok(_) => panic!("expected invalid input error"),
        Err(err) => err,
    };
    assert_eq!(err.kind(), ErrorKind::InvalidInput);
}
