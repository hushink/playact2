use std::sync::mpsc;
use std::time::Duration;

use playact2::{Observer, ObserverEvent};
use playact2_logger::JsonlLogger;

fn temp_path(name: &str) -> std::path::PathBuf {
    let unique = format!(
        "playact2-logger-lock-{}-{}-{}.jsonl",
        name,
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    std::env::temp_dir().join(unique)
}

fn lock_path(path: &std::path::Path) -> std::path::PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(".lock");
    std::path::PathBuf::from(name)
}

#[test]
fn append_file_waits_for_cross_process_lock_file() {
    let path = temp_path("append");
    drop(JsonlLogger::append_file(&path).unwrap());
    let lock_file = std::fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .open(lock_path(&path))
        .unwrap();
    lock_file.lock().unwrap();

    let (tx, rx) = mpsc::channel();
    let thread_path = path.clone();
    let handle = std::thread::spawn(move || {
        let logger = JsonlLogger::append_file(&thread_path);
        let _ = tx.send(logger.is_ok());
    });
    assert!(
        rx.recv_timeout(Duration::from_millis(100)).is_err(),
        "append_file should block while the lock file is held"
    );
    lock_file.unlock().unwrap();
    assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), true);
    handle.join().unwrap();

    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(lock_path(&path));
}

#[test]
fn observer_write_waits_for_cross_process_lock_file() {
    let path = temp_path("write");
    let mut logger = JsonlLogger::append_file(&path).unwrap();
    let lock_file = std::fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .open(lock_path(&path))
        .unwrap();
    lock_file.lock().unwrap();

    let (tx, rx) = mpsc::channel();
    let handle = std::thread::spawn(move || {
        Observer::on_event(&mut logger, &ObserverEvent::TreeTickStarted { sequence: 7 });
        let _ = tx.send(());
    });
    assert!(
        rx.recv_timeout(Duration::from_millis(100)).is_err(),
        "event write should block while the lock file is held"
    );
    lock_file.unlock().unwrap();
    rx.recv_timeout(Duration::from_secs(2)).unwrap();
    handle.join().unwrap();

    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("\"sequence\":7"), "{text}");
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(lock_path(&path));
}
