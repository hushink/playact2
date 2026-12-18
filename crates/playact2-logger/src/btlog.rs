//! Binary `.btlog` reading and writing compatible with BT.CPP v4 `FileLogger2`.

use std::fmt;
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::Path;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use playact2::{EventMeta, NodeState, Observer, ObserverEvent};

use crate::LogNodeState;

/// `.btlog` file magic number (18 bytes).
pub const BTLOG_MAGIC: &[u8] = b"BTCPP4-FileLogger2";
const BTLOG_PROTOCOL_VERSION: u8 = 1;
const MAX_BTLOG_XML_BYTES: usize = 16 * 1024 * 1024;
const MAX_BTLOG_TRANSITIONS: usize = 10_000_000;

/// `.btlog` read/parse errors.
#[derive(Debug)]
pub enum BtLogError {
    Io(io::Error),
    InvalidFormat(String),
    UnsupportedVersion(u8),
    InvalidStatus(u8),
}

impl fmt::Display for BtLogError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BtLogError::Io(err) => write!(f, "btlog io error: {err}"),
            BtLogError::InvalidFormat(message) => write!(f, "invalid btlog: {message}"),
            BtLogError::UnsupportedVersion(version) => {
                write!(f, "unsupported btlog protocol version {version}")
            }
            BtLogError::InvalidStatus(status) => {
                write!(f, "invalid btlog node status byte {status}")
            }
        }
    }
}

impl std::error::Error for BtLogError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            BtLogError::Io(err) => Some(err),
            _ => None,
        }
    }
}

impl From<io::Error> for BtLogError {
    fn from(err: io::Error) -> Self {
        BtLogError::Io(err)
    }
}

/// A 9-byte state-transition record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BtLogTransition {
    pub timestamp_us: u64,
    pub node_uid: u16,
    pub status: LogNodeState,
}

/// Parsed `.btlog` file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BtLogFile {
    pub xml: String,
    pub first_timestamp_us: i64,
    pub transitions: Vec<BtLogTransition>,
}

fn status_to_byte(state: NodeState) -> u8 {
    match state {
        NodeState::Idle => 0,
        NodeState::Running => 1,
        NodeState::Success => 2,
        NodeState::Failure => 3,
        NodeState::Skipped => 4,
    }
}

fn byte_to_status(byte: u8) -> Result<LogNodeState, BtLogError> {
    match byte {
        0 => Ok(LogNodeState::Idle),
        1 => Ok(LogNodeState::Running),
        2 => Ok(LogNodeState::Success),
        3 => Ok(LogNodeState::Failure),
        4 => Ok(LogNodeState::Skipped),
        other => Err(BtLogError::InvalidStatus(other)),
    }
}

/// Parses a `.btlog` from any `Read`.
pub fn read_btlog<R: Read>(mut reader: R) -> Result<BtLogFile, BtLogError> {
    let mut magic = [0u8; 18];
    read_expected(&mut reader, &mut magic, "magic header")?;
    if magic != BTLOG_MAGIC {
        return Err(BtLogError::InvalidFormat("magic header mismatch".into()));
    }
    let mut version = [0u8; 1];
    read_expected(&mut reader, &mut version, "protocol version")?;
    if version[0] != BTLOG_PROTOCOL_VERSION {
        return Err(BtLogError::UnsupportedVersion(version[0]));
    }
    let mut len_buf = [0u8; 4];
    read_expected(&mut reader, &mut len_buf, "xml length")?;
    let xml_len = i32::from_le_bytes(len_buf);
    if xml_len < 0 || xml_len as usize > MAX_BTLOG_XML_BYTES {
        return Err(BtLogError::InvalidFormat(format!(
            "invalid xml length {xml_len}"
        )));
    }
    let mut xml_bytes = Vec::new();
    (&mut reader)
        .take(xml_len as u64)
        .read_to_end(&mut xml_bytes)?;
    if xml_bytes.len() != xml_len as usize {
        return Err(BtLogError::InvalidFormat("truncated xml payload".into()));
    }
    let xml = String::from_utf8(xml_bytes)
        .map_err(|err| BtLogError::InvalidFormat(format!("xml is not utf-8: {err}")))?;
    let mut ts_buf = [0u8; 8];
    read_expected(&mut reader, &mut ts_buf, "initial timestamp")?;
    let first_timestamp_us = i64::from_le_bytes(ts_buf);

    let mut transitions = Vec::new();
    loop {
        let mut first = [0u8; 1];
        match reader.read(&mut first)? {
            0 => break,
            1 => {}
            _ => unreachable!(),
        }
        let mut rest = [0u8; 8];
        read_expected(&mut reader, &mut rest, "transition record")?;
        if transitions.len() >= MAX_BTLOG_TRANSITIONS {
            return Err(BtLogError::InvalidFormat(format!(
                "transition count exceeds maximum {MAX_BTLOG_TRANSITIONS}"
            )));
        }
        let mut record = [0u8; 9];
        record[0] = first[0];
        record[1..].copy_from_slice(&rest);
        let timestamp_us = u64::from_le_bytes([
            record[0], record[1], record[2], record[3], record[4], record[5], 0, 0,
        ]);
        let node_uid = u16::from_le_bytes([record[6], record[7]]);
        let status = byte_to_status(record[8])?;
        transitions.push(BtLogTransition {
            timestamp_us,
            node_uid,
            status,
        });
    }
    Ok(BtLogFile {
        xml,
        first_timestamp_us,
        transitions,
    })
}

fn read_expected<R: Read>(reader: &mut R, buf: &mut [u8], what: &str) -> Result<(), BtLogError> {
    reader.read_exact(buf).map_err(|err| {
        if err.kind() == io::ErrorKind::UnexpectedEof {
            BtLogError::InvalidFormat(format!("truncated {what}"))
        } else {
            BtLogError::Io(err)
        }
    })
}

/// Reads a `.btlog` from a file.
pub fn read_btlog_file(path: impl AsRef<Path>) -> Result<BtLogFile, BtLogError> {
    let file = File::open(path.as_ref())?;
    read_btlog(file)
}

/// Observer that writes `.btlog` (corresponds to upstream `FileLogger2`).
pub struct FileLogger2 {
    writer: Box<dyn Write + Send>,
    started: Instant,
    enabled: bool,
    show_transition_to_idle: bool,
    write_failed: bool,
    last_error: Option<String>,
}

impl FileLogger2 {
    /// Writes to any writer; `xml_tree` is written as the tree-definition header.
    pub fn new<W: Write + Send + 'static>(mut writer: W, xml_tree: impl Into<String>) -> Self {
        let xml = xml_tree.into();
        let first_timestamp_us = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_micros().min(i64::MAX as u128) as i64)
            .unwrap_or(0);
        let mut last_error = None;
        let mut write_failed = false;
        if xml.len() > MAX_BTLOG_XML_BYTES {
            last_error = Some(format!(
                "xml tree exceeds maximum length {MAX_BTLOG_XML_BYTES}: {}",
                xml.len()
            ));
            write_failed = true;
        } else {
            let mut header = Vec::with_capacity(30 + xml.len());
            header.extend_from_slice(BTLOG_MAGIC);
            header.push(BTLOG_PROTOCOL_VERSION);
            header.extend_from_slice(&(xml.len() as i32).to_le_bytes());
            header.extend_from_slice(xml.as_bytes());
            header.extend_from_slice(&first_timestamp_us.to_le_bytes());
            if let Err(err) = writer.write_all(&header) {
                last_error = Some(err.to_string());
                write_failed = true;
            }
        }
        Self {
            writer: Box::new(writer),
            started: Instant::now(),
            enabled: true,
            show_transition_to_idle: true,
            write_failed,
            last_error,
        }
    }

    /// Creates a `.btlog` file (the extension must be `.btlog`, otherwise returns `InvalidInput`).
    pub fn to_file(path: impl AsRef<Path>, xml_tree: impl Into<String>) -> io::Result<Self> {
        let path = path.as_ref();
        let valid_extension = path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("btlog"));
        if !valid_extension {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "FileLogger2: the file extension must be [.btlog]",
            ));
        }
        let xml = xml_tree.into();
        if xml.len() > MAX_BTLOG_XML_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("FileLogger2: xml tree exceeds maximum length {MAX_BTLOG_XML_BYTES}"),
            ));
        }
        let file = File::create(path)?;
        let mut logger = Self::new(file, xml);
        logger.flush()?;
        if let Some(err) = logger.last_error() {
            return Err(io::Error::other(err.to_string()));
        }
        Ok(logger)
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

    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    pub fn flush(&mut self) -> io::Result<()> {
        self.writer.flush()
    }

    fn write_transition(&mut self, timestamp_us: u64, node_uid: u16, state: NodeState) {
        let truncated = timestamp_us & 0x0000_FFFF_FFFF_FFFF;
        let mut record = [0u8; 9];
        record[..6].copy_from_slice(&truncated.to_le_bytes()[..6]);
        record[6..8].copy_from_slice(&node_uid.to_le_bytes());
        record[8] = status_to_byte(state);
        if let Err(err) = self.writer.write_all(&record) {
            self.last_error = Some(err.to_string());
            self.write_failed = true;
        }
    }
}

impl Drop for FileLogger2 {
    fn drop(&mut self) {
        let _ = self.writer.flush();
    }
}

impl Observer for FileLogger2 {
    fn on_event(&mut self, event: &ObserverEvent) {
        let meta = EventMeta {
            timestamp: Instant::now(),
            elapsed: self.started.elapsed(),
            tick_duration: None,
        };
        self.on_event_with_meta(event, &meta);
    }

    fn on_event_with_meta(&mut self, event: &ObserverEvent, meta: &EventMeta) {
        if !self.enabled || self.write_failed {
            return;
        }
        let ObserverEvent::NodeStateChanged(change) = event else {
            return;
        };
        if change.new == NodeState::Idle && !self.show_transition_to_idle {
            return;
        }
        let Ok(node_uid) = u16::try_from(change.node.raw()) else {
            self.last_error = Some(format!(
                "node uid {} exceeds btlog uint16 limit",
                change.node.raw()
            ));
            return;
        };
        let timestamp_us = meta.elapsed.as_micros().min(u64::MAX as u128) as u64;
        self.write_transition(timestamp_us, node_uid, change.new);
    }

    fn flush(&mut self) {
        if let Err(err) = self.writer.flush() {
            self.last_error = Some(err.to_string());
        }
    }
}
