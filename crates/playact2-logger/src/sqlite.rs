//! Optional SQLite persistent logger (corresponds to upstream `SqliteLogger`; requires the `sqlite` feature).

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use playact2::{EventMeta, NodeId, NodeState, Observer, ObserverEvent, TreeSnapshot};
use rusqlite::{Connection, TransactionBehavior, params};

/// SQLite logger error.
#[derive(Debug)]
pub enum SqliteLogError {
    Io(std::io::Error),
    Sqlite(rusqlite::Error),
    InvalidExtension(PathBuf),
}

impl fmt::Display for SqliteLogError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SqliteLogError::Io(err) => write!(f, "sqlite logger io error: {err}"),
            SqliteLogError::Sqlite(err) => write!(f, "sqlite error: {err}"),
            SqliteLogError::InvalidExtension(path) => write!(
                f,
                "SqliteLogger: file extension must be [.db3] or [.btdb]: {}",
                path.display()
            ),
        }
    }
}

impl std::error::Error for SqliteLogError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            SqliteLogError::Io(err) => Some(err),
            SqliteLogError::Sqlite(err) => Some(err),
            SqliteLogError::InvalidExtension(_) => None,
        }
    }
}

impl From<std::io::Error> for SqliteLogError {
    fn from(err: std::io::Error) -> Self {
        SqliteLogError::Io(err)
    }
}

impl From<rusqlite::Error> for SqliteLogError {
    fn from(err: rusqlite::Error) -> Self {
        SqliteLogError::Sqlite(err)
    }
}

/// State-transition context passed to `additional_callback`.
pub struct SqliteExtraContext<'a> {
    pub timestamp_us: u64,
    pub node: NodeId,
    pub path: &'a str,
    pub old: NodeState,
    pub new: NodeState,
}

type ExtraCallback = Box<dyn for<'a> FnMut(&SqliteExtraContext<'a>) -> String>;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS Definitions (
    session_id INTEGER PRIMARY KEY AUTOINCREMENT,
    date       TEXT NOT NULL,
    xml_tree   TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS Nodes (
    session_id INTEGER NOT NULL,
    fullpath   VARCHAR,
    node_uid   INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS Transitions (
    timestamp  INTEGER PRIMARY KEY NOT NULL,
    session_id INTEGER NOT NULL,
    node_uid   INTEGER NOT NULL,
    duration   INTEGER,
    state      INTEGER NOT NULL,
    extra_data VARCHAR);
";

fn state_byte(state: NodeState) -> i64 {
    match state {
        NodeState::Idle => 0,
        NodeState::Running => 1,
        NodeState::Success => 2,
        NodeState::Failure => 3,
        NodeState::Skipped => 4,
    }
}

/// SQLite log observer.
pub struct SqliteLogger {
    conn: Connection,
    session_id: i64,
    base_timestamp_us: i64,
    started: Instant,
    enabled: bool,
    show_transition_to_idle: bool,
    paths: BTreeMap<u32, String>,
    last_node_ts: BTreeMap<u32, u64>,
    last_db_timestamp: i64,
    extra: Option<ExtraCallback>,
    last_error: Option<String>,
}

impl SqliteLogger {
    /// Opens/creates a `.db3` or `.btdb` file; when `append = false`, overwrites an existing file.
    pub fn to_file(
        path: impl AsRef<Path>,
        xml_tree: impl Into<String>,
        append: bool,
    ) -> Result<Self, SqliteLogError> {
        let path = path.as_ref();
        let valid = path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("db3") || ext.eq_ignore_ascii_case("btdb"));
        if !valid {
            return Err(SqliteLogError::InvalidExtension(path.to_path_buf()));
        }
        if !append {
            let mut files = vec![path.to_path_buf()];
            for suffix in ["-wal", "-shm", "-journal"] {
                let mut sidecar = path.as_os_str().to_os_string();
                sidecar.push(suffix);
                files.push(PathBuf::from(sidecar));
            }
            for file in files {
                if file.exists() {
                    std::fs::remove_file(&file)?;
                }
            }
        }
        let conn = Connection::open(path)?;
        conn.busy_timeout(Duration::from_secs(5))?;
        conn.execute_batch(SCHEMA)?;
        let now_us = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_micros().min(i64::MAX as u128) as i64)
            .unwrap_or(0);
        let date = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_secs().to_string())
            .unwrap_or_else(|_| "0".to_string());
        let xml = xml_tree.into();
        conn.execute(
            "INSERT INTO Definitions (date, xml_tree) VALUES (?1, ?2)",
            params![date, xml],
        )?;
        let session_id = conn.last_insert_rowid();
        let db_max: i64 = conn.query_row(
            "SELECT COALESCE(MAX(timestamp), ?1) FROM Transitions",
            params![now_us.saturating_sub(1)],
            |row| row.get(0),
        )?;
        Ok(Self {
            conn,
            session_id,
            base_timestamp_us: now_us,
            started: Instant::now(),
            enabled: true,
            show_transition_to_idle: true,
            paths: BTreeMap::new(),
            last_node_ts: BTreeMap::new(),
            last_db_timestamp: db_max,
            extra: None,
            last_error: None,
        })
    }

    pub fn session_id(&self) -> i64 {
        self.session_id
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn enable_transition_to_idle(&mut self, enable: bool) {
        self.show_transition_to_idle = enable;
    }

    pub fn shows_transition_to_idle(&self) -> bool {
        self.show_transition_to_idle
    }

    pub fn set_additional_callback<F>(&mut self, callback: F)
    where
        F: for<'a> FnMut(&SqliteExtraContext<'a>) -> String + 'static,
    {
        self.extra = Some(Box::new(callback));
    }

    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    pub fn flush(&mut self) -> Result<(), SqliteLogError> {
        Ok(())
    }

    /// Executes any SQL statement on the current SQLite connection.
    pub fn exec_sql_statement(&self, sql: &str) -> Result<(), SqliteLogError> {
        self.conn.execute_batch(sql)?;
        Ok(())
    }

    fn record_transition(&mut self, change: &playact2::NodeStateChange, elapsed_us: u64) {
        let node = change.node.raw();
        let Ok(node_uid) = u16::try_from(node) else {
            self.last_error = Some(format!("node uid {node} exceeds uint16 limit"));
            return;
        };
        let relative_us = elapsed_us as i64;
        let candidate = self.base_timestamp_us.saturating_add(relative_us);
        let duration = self
            .last_node_ts
            .get(&node)
            .map(|previous| elapsed_us.saturating_sub(*previous) as i64);
        let tx = match self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
        {
            Ok(tx) => tx,
            Err(err) => {
                self.last_error = Some(err.to_string());
                return;
            }
        };
        let db_max: i64 = match tx.query_row(
            "SELECT COALESCE(MAX(timestamp), ?1) FROM Transitions",
            params![self.last_db_timestamp],
            |row| row.get(0),
        ) {
            Ok(value) => value,
            Err(err) => {
                self.last_error = Some(err.to_string());
                return;
            }
        };
        let timestamp = candidate
            .max(self.last_db_timestamp.saturating_add(1))
            .max(db_max.saturating_add(1));
        let result = tx.execute(
            "INSERT INTO Transitions (timestamp, session_id, node_uid, duration, state, extra_data)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                timestamp,
                self.session_id,
                node_uid as i64,
                duration,
                state_byte(change.new),
                Option::<String>::None
            ],
        );
        match result {
            Ok(_) => match tx.commit() {
                Ok(()) => {
                    self.last_db_timestamp = timestamp;
                    self.last_node_ts.insert(node, elapsed_us);
                    if let Some(callback) = self.extra.as_mut() {
                        let path = self.paths.get(&node).cloned().unwrap_or_default();
                        let extra = callback(&SqliteExtraContext {
                            timestamp_us: elapsed_us,
                            node: change.node,
                            path: &path,
                            old: change.old,
                            new: change.new,
                        });
                        if let Err(err) = self.conn.execute(
                            "UPDATE Transitions SET extra_data = ?1 WHERE timestamp = ?2 AND session_id = ?3",
                            params![extra, timestamp, self.session_id],
                        ) {
                            self.last_error = Some(err.to_string());
                        }
                    }
                }
                Err(err) => self.last_error = Some(err.to_string()),
            },
            Err(err) => self.last_error = Some(err.to_string()),
        }
    }
}

impl Observer for SqliteLogger {
    fn on_event(&mut self, event: &ObserverEvent) {
        let meta = EventMeta {
            timestamp: Instant::now(),
            elapsed: self.started.elapsed(),
            tick_duration: None,
        };
        self.on_event_with_meta(event, &meta);
    }

    fn on_event_with_meta(&mut self, event: &ObserverEvent, meta: &EventMeta) {
        if !self.enabled {
            return;
        }
        let ObserverEvent::NodeStateChanged(change) = event else {
            return;
        };
        if change.new == NodeState::Idle && !self.show_transition_to_idle {
            return;
        }
        let elapsed_us = meta.elapsed.as_micros().min(u64::MAX as u128) as u64;
        self.record_transition(change, elapsed_us);
    }

    fn on_tree_snapshot(&mut self, snapshot: &TreeSnapshot) {
        let mut new_paths = BTreeMap::new();
        let result = (|| -> rusqlite::Result<()> {
            let tx = self
                .conn
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            tx.execute(
                "DELETE FROM Nodes WHERE session_id = ?1",
                params![self.session_id],
            )?;
            for node in &snapshot.nodes {
                let uid = node.id.raw();
                new_paths.insert(uid, node.full_path.clone());
                if let Ok(node_uid) = u16::try_from(uid) {
                    tx.execute(
                        "INSERT INTO Nodes (session_id, fullpath, node_uid) VALUES (?1, ?2, ?3)",
                        params![self.session_id, node.full_path, node_uid as i64],
                    )?;
                }
            }
            tx.commit()
        })();
        match result {
            Ok(()) => self.paths = new_paths,
            Err(err) => self.last_error = Some(err.to_string()),
        }
    }

    fn flush(&mut self) {
        if let Err(err) = SqliteLogger::flush(self) {
            self.last_error = Some(err.to_string());
        }
    }
}
