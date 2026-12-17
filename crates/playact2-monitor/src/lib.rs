//! playact2 自有监控协议（WebSocket + JSON + JSON Schema）。
//!
//! 单一协议同时提供只读观测（快照、状态事件流、黑板快照）与交互控制
//! （暂停/恢复/单步、事件与节点断点、在线黑板编辑、在线 halt、事件录制）。
//!
//! 用法概览：
//! 1. `let monitor = Monitor::new();`
//! 2. `TreeBuilder::new().with_observer(Box::new(monitor.observer())).build(...)`
//! 3. 构建后发布快照：`monitor.set_tree_snapshot(tree.tree_snapshot())` 与
//!    `monitor.set_blackboard_snapshot(tree.blackboard_snapshot())`
//! 4. 宿主 tick 循环使用 `while monitor.before_tick(&mut tree) { tree.tick_once()?; }`
//!    以支持暂停/单步与在线黑板编辑（不使用交互控制时可直接 `tree.tick_once()`）
//! 5. `MonitorServer::bind(config, monitor).await?.run().await`

pub mod protocol;

mod codec;
mod monitor;
mod replay;
mod server;

pub use codec::{JsonValueCodec, MonitorValueCodec};
pub use monitor::{Monitor, MonitorObserver};
pub use protocol::*;
pub use replay::{
    AuditRecording, AuditReplay, AuditReplayState, ControlAuditAction, ControlAuditRecord,
    RecordedMonitorEvent, Replay, ReplayNodeError, ReplayState,
};
pub use server::{MonitorError, MonitorServer, MonitorServerConfig};
