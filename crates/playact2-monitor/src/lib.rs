//! playact2's own monitor protocol (WebSocket + JSON + JSON Schema).
//!
//! A single protocol provides both read-only observation (snapshots, state event stream, blackboard snapshots,
//! static tree metadata, and client-subscribed resolved port values) and interactive control
//! (pause/resume/step, event and node breakpoints, online blackboard edits, online halt, event recording).
//!
//! Usage overview:
//! 1. `let monitor = Monitor::new();`
//! 2. `TreeBuilder::new().with_observer(Box::new(monitor.observer())).build(...)`
//! 3. Publish snapshots after building: `monitor.set_tree_snapshot(tree.tree_snapshot())` and
//!    `monitor.set_blackboard_snapshot(tree.blackboard_snapshot())` (the tree snapshot is also
//!    published automatically by `MonitorObserver::on_tree_snapshot`)
//! 4. Use `while monitor.before_tick(&mut tree) { tree.tick_once()?; }` in the host tick loop
//!    to support pause/step and online blackboard edits (without interactive control, call `tree.tick_once()` directly)
//! 5. `MonitorServer::bind(config, monitor).await?.run().await`

pub mod protocol;

mod codec;
mod monitor;
mod multi;
mod replay;
mod server;

pub use codec::{JsonValueCodec, MonitorValueCodec};
pub use monitor::{Monitor, MonitorObserver, TreeRebuilder};
pub use multi::MultiMonitor;
pub use protocol::*;
pub use replay::{
    AuditRecording, AuditReplay, AuditReplayState, ControlAuditAction, ControlAuditRecord,
    PortValuesReplayState, RecordedMonitorEvent, RecordedPortValues, Replay, ReplayNodeError,
    ReplayState,
};
pub use server::{
    MonitorAuthRequest, MonitorAuthenticator, MonitorError, MonitorServer, MonitorServerConfig,
};
