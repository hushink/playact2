//! `tracing` integration for `playact2`: [`TracingObserver`] emits tracing spans and structured
//! events for tree ticks, node state transitions, blackboard changes, and node errors.

use std::collections::HashMap;

use playact2::{EventMeta, NodeId, Observer, ObserverEvent, TreeSnapshot};
use tracing::span::EnteredSpan;

/// Observer that records playact2 events through the `tracing` crate.
///
/// - `TreeTickStarted` opens an entered `info_span!("playact2.tick", sequence = ...)` span that
///   parents the events emitted during the tick; `TreeTickFinished` emits a `debug` event and exits
///   the span.
/// - `NodeStateChanged` emits a `debug` event with node uid, cached path, previous/next state,
///   tick sequence, and elapsed time.
/// - `BlackboardChanged` emits a `trace` event with the key, change kind, and value type name.
/// - `NodeError` emits an `error` event with node path/id and message.
pub struct TracingObserver {
    paths: HashMap<NodeId, String>,
    tick_span: Option<EnteredSpan>,
}

impl TracingObserver {
    pub fn new() -> Self {
        Self {
            paths: HashMap::new(),
            tick_span: None,
        }
    }

    fn handle(&mut self, event: &ObserverEvent, meta: Option<&EventMeta>) {
        let elapsed_ms = elapsed_ms(meta);
        match event {
            ObserverEvent::TreeTickStarted { sequence } => {
                // Drop a previous tick span if the last tick errored before its finished event.
                self.tick_span = None;
                let span = tracing::info_span!("playact2.tick", sequence = *sequence);
                self.tick_span = Some(span.entered());
            }
            ObserverEvent::TreeTickFinished {
                sequence,
                root_state,
            } => {
                let tick_duration_ms = meta
                    .and_then(|meta| meta.tick_duration)
                    .map_or(0, duration_ms);
                tracing::debug!(
                    target: "playact2",
                    sequence = *sequence,
                    root_state = ?root_state,
                    tick_duration_ms,
                    elapsed_ms,
                    "tick finished"
                );
                self.tick_span = None;
            }
            ObserverEvent::NodeStateChanged(change) => {
                let path = self
                    .paths
                    .get(&change.node)
                    .map(String::as_str)
                    .unwrap_or("");
                tracing::debug!(
                    target: "playact2",
                    node = change.node.raw(),
                    path,
                    old = ?change.old,
                    new = ?change.new,
                    tick_seq = change.tick_seq,
                    elapsed_ms,
                    "node state changed"
                );
            }
            ObserverEvent::BlackboardChanged(change) => match &change.kind {
                playact2::BlackboardChangeKind::Written(view) => {
                    tracing::trace!(
                        target: "playact2",
                        key = %change.key,
                        value_type = view.type_name(),
                        elapsed_ms,
                        "blackboard written"
                    );
                }
                playact2::BlackboardChangeKind::Removed => {
                    tracing::trace!(
                        target: "playact2",
                        key = %change.key,
                        elapsed_ms,
                        "blackboard removed"
                    );
                }
            },
            ObserverEvent::NodeError(error) => {
                tracing::error!(
                    target: "playact2",
                    node = error.node.raw(),
                    error_message = %error.message,
                    elapsed_ms,
                    "node error"
                );
            }
        }
    }
}

impl Default for TracingObserver {
    fn default() -> Self {
        Self::new()
    }
}

impl Observer for TracingObserver {
    fn on_event(&mut self, event: &ObserverEvent) {
        self.handle(event, None);
    }

    fn on_event_with_meta(&mut self, event: &ObserverEvent, meta: &EventMeta) {
        self.handle(event, Some(meta));
    }

    fn on_tree_snapshot(&mut self, snapshot: &TreeSnapshot) {
        self.paths.clear();
        for node in &snapshot.nodes {
            self.paths.insert(node.id, node.full_path.clone());
        }
        tracing::debug!(
            target: "playact2",
            node_count = snapshot.nodes.len(),
            "tree snapshot"
        );
    }
}

fn duration_ms(duration: std::time::Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

fn elapsed_ms(meta: Option<&EventMeta>) -> u64 {
    meta.map_or(0, |meta| duration_ms(meta.elapsed))
}
