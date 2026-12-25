use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use playact2_watch::{FileWatcher, PollResult, WatchEvent};

fn temp_path(name: &str) -> std::path::PathBuf {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!(
        "playact2-watch-{name}-{}-{unique}.xml",
        std::process::id()
    ))
}

#[test]
fn poll_detects_initial_content_and_subsequent_changes_without_duplicates() {
    let path = temp_path("poll");
    std::fs::write(&path, b"one").unwrap();
    let mut watcher = FileWatcher::new(&path);

    assert_eq!(watcher.poll(), PollResult::Changed(b"one".to_vec()));
    assert_eq!(watcher.poll(), PollResult::Unchanged);

    std::fs::write(&path, b"two").unwrap();
    assert_eq!(watcher.poll(), PollResult::Changed(b"two".to_vec()));
    assert_eq!(watcher.poll(), PollResult::Unchanged);

    std::fs::remove_file(&path).unwrap();
}

#[test]
fn poll_reports_read_errors_once_until_the_state_changes() {
    let path = temp_path("error");
    let mut watcher = FileWatcher::new(&path);

    let first = watcher.poll();
    assert!(
        matches!(&first, PollResult::Error(message) if !message.is_empty()),
        "{first:?}"
    );
    assert_eq!(watcher.poll(), PollResult::Unchanged);

    std::fs::write(&path, b"ok").unwrap();
    assert_eq!(watcher.poll(), PollResult::Changed(b"ok".to_vec()));

    std::fs::remove_file(&path).unwrap();
    assert!(matches!(watcher.poll(), PollResult::Error(_)));
    assert_eq!(watcher.poll(), PollResult::Unchanged);
}

#[test]
fn spawn_delivers_initial_content_and_changes_and_stops() {
    let path = temp_path("spawn");
    std::fs::write(&path, b"one").unwrap();
    let (tx, rx) = channel();
    let handle = FileWatcher::new(&path)
        .spawn(Duration::from_millis(20), move |event| {
            let _ = tx.send(event);
        })
        .unwrap();
    assert!(handle.is_running());

    let first = rx.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!(
        matches!(first, WatchEvent::Changed { path: ref event_path, ref content } if event_path == &path && content == b"one"),
        "{first:?}"
    );

    std::fs::write(&path, b"two").unwrap();
    let second = rx.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!(
        matches!(second, WatchEvent::Changed { ref content, .. } if content == b"two"),
        "{second:?}"
    );

    handle.stop();
    assert!(matches!(
        rx.recv_timeout(Duration::from_millis(100)),
        Err(RecvTimeoutError::Disconnected)
    ));

    std::fs::remove_file(&path).unwrap();
}
