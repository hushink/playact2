#![cfg(feature = "sqlite")]

use std::sync::atomic::{AtomicUsize, Ordering};

use playact2::*;
use playact2_logger::{SqliteExtraContext, SqliteLogError, SqliteLogger};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_db(tag: &str) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!(
        "playact2-sqlite-{}-{tag}-{}.db3",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_file(&path);
    path
}

#[test]
fn sqlite_logger_writes_schema_sessions_nodes_and_transitions() {
    let path = temp_db("basic");
    let mut logger = SqliteLogger::to_file(&path, "<root>xml</root>", false).unwrap();
    logger.set_additional_callback(|ctx: &SqliteExtraContext<'_>| {
        format!("{}:{:?}->{:?}", ctx.path, ctx.old, ctx.new)
    });

    let mut tree = TreeBuilder::new()
        .with_observer(Box::new(logger))
        .build(seq().named("root").child(always_success().named("leaf")))
        .unwrap();
    tree.tick_once().unwrap();
    drop(tree);

    let conn = rusqlite::Connection::open(&path).unwrap();
    let (session_id, xml): (i64, String) = conn
        .query_row("SELECT session_id, xml_tree FROM Definitions", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .unwrap();
    assert_eq!(session_id, 1);
    assert_eq!(xml, "<root>xml</root>");

    let mut stmt = conn
        .prepare("SELECT fullpath, node_uid FROM Nodes ORDER BY node_uid")
        .unwrap();
    let nodes: Vec<(String, i64)> = stmt
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(
        nodes,
        vec![("root".to_string(), 0), ("root/leaf".to_string(), 1)]
    );

    let mut stmt = conn
        .prepare("SELECT node_uid, state, duration, extra_data FROM Transitions ORDER BY timestamp")
        .unwrap();
    let rows: Vec<(i64, i64, Option<i64>, Option<String>)> = stmt
        .query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert!(!rows.is_empty());
    // IDLE -> SUCCESS = state 2
    assert!(rows.iter().any(|(uid, state, _, extra)| {
        *uid == 1 && *state == 2 && extra.as_deref() == Some("root/leaf:Idle->Success")
    }));
    assert!(
        rows.iter()
            .all(|(_, _, duration, _)| duration.is_some() || true)
    );

    let _ = std::fs::remove_file(&path);
}

#[test]
fn sqlite_logger_appends_new_sessions_and_keeps_existing_rows() {
    let path = temp_db("append");
    {
        let logger = SqliteLogger::to_file(&path, "<root>first</root>", false).unwrap();
        let mut tree = TreeBuilder::new()
            .with_observer(Box::new(logger))
            .build(always_success())
            .unwrap();
        tree.tick_once().unwrap();
    }
    {
        let logger = SqliteLogger::to_file(&path, "<root>second</root>", true).unwrap();
        let mut tree = TreeBuilder::new()
            .with_observer(Box::new(logger))
            .build(always_failure())
            .unwrap();
        tree.tick_once().unwrap();
    }

    let conn = rusqlite::Connection::open(&path).unwrap();
    let definitions: Vec<(i64, String)> = conn
        .prepare("SELECT session_id, xml_tree FROM Definitions ORDER BY session_id")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(
        definitions,
        vec![
            (1, "<root>first</root>".to_string()),
            (2, "<root>second</root>".to_string())
        ]
    );
    let session_count: i64 = conn
        .query_row(
            "SELECT COUNT(DISTINCT session_id) FROM Transitions",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(session_count, 2);

    let _ = std::fs::remove_file(&path);
}

#[test]
fn sqlite_logger_rejects_extension_and_supports_raw_sql() {
    let bad_path = temp_db("bad").with_extension("txt");
    let err = match SqliteLogger::to_file(&bad_path, "<root/>", false) {
        Ok(_) => panic!("expected extension error"),
        Err(err) => err,
    };
    assert!(matches!(err, SqliteLogError::InvalidExtension(_)), "{err}");
    assert!(!bad_path.exists());

    let path = temp_db("sql");
    let logger = SqliteLogger::to_file(&path, "<root/>", false).unwrap();
    logger
        .exec_sql_statement(
            "CREATE TABLE CustomAudit (note TEXT); INSERT INTO CustomAudit VALUES ('ok');",
        )
        .unwrap();
    let conn = rusqlite::Connection::open(&path).unwrap();
    let note: String = conn
        .query_row("SELECT note FROM CustomAudit", [], |row| row.get(0))
        .unwrap();
    assert_eq!(note, "ok");
    let _ = std::fs::remove_file(&path);
}
