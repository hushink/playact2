mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use common::ScriptNode;
use playact2::{
    Factory, Finally, FromPortValues, Node, NodeContext, NodeError, NodeKind, NodeState,
    PortValueDef, Status, TreeBuilder, node,
};

fn port(name: &str, value: &str) -> PortValueDef {
    PortValueDef {
        port: name.into(),
        value: value.into(),
    }
}

struct ErrorNode {
    message: &'static str,
    ticks: Arc<AtomicUsize>,
    halts: Arc<AtomicUsize>,
}

impl ErrorNode {
    fn new(message: &'static str) -> (Self, Arc<AtomicUsize>, Arc<AtomicUsize>) {
        let ticks = Arc::new(AtomicUsize::new(0));
        let halts = Arc::new(AtomicUsize::new(0));
        (
            Self {
                message,
                ticks: Arc::clone(&ticks),
                halts: Arc::clone(&halts),
            },
            ticks,
            halts,
        )
    }
}

impl Node for ErrorNode {
    fn tick(&mut self, _ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        self.ticks.fetch_add(1, Ordering::SeqCst);
        Err(NodeError::new(self.message))
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        self.halts.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

#[test]
fn finally_is_registered_with_manifest_and_ports() {
    let mut factory = Factory::new();
    factory.register_builtins().unwrap();
    assert!(factory.contains("Finally"));
    let manifest = factory.manifest("Finally").unwrap();
    assert_eq!(manifest.kind, NodeKind::Control);
    let port_manifest = manifest.port("halt_timeout_msec").unwrap();
    assert_eq!(port_manifest.default_value, Some("0"));
    assert!(port_manifest.parse.is_some());

    assert!(factory.build_with_ports("Finally", &[]).is_ok());
    assert!(
        factory
            .build_with_ports("Finally", &[port("halt_timeout_msec", "50")])
            .is_ok()
    );
    let node_instance = Finally::from_port_values(&[port("halt_timeout_msec", "10")]).unwrap();
    assert_eq!(node_instance.kind(), NodeKind::Control);
}

#[test]
fn finally_validates_exact_two_children() {
    let (cleanup, _) = ScriptNode::leaf(&[Status::Success]);
    let err = TreeBuilder::new()
        .build(node(Finally::new()).child(node(cleanup)))
        .unwrap_err();
    assert!(err.to_string().contains("Finally"), "{err}");
}

#[test]
fn finally_runs_cleanup_after_main_success_or_failure() {
    for main_status in [Status::Success, Status::Failure] {
        let (main, main_handle) = ScriptNode::leaf(&[main_status]);
        let (cleanup, cleanup_handle) = ScriptNode::leaf(&[Status::Success]);
        let mut tree = TreeBuilder::new()
            .build(node(Finally::new()).child(node(main)).child(node(cleanup)))
            .unwrap();
        assert_eq!(
            tree.tick_once().unwrap(),
            NodeState::from(main_status),
            "main {main_status:?}"
        );
        assert_eq!(main_handle.ticks(), 1);
        assert_eq!(cleanup_handle.ticks(), 1);
    }
}

#[test]
fn finally_cleanup_failure_overrides_main_status() {
    let (main, _) = ScriptNode::leaf(&[Status::Success]);
    let (cleanup, cleanup_handle) = ScriptNode::leaf(&[Status::Failure]);
    let mut tree = TreeBuilder::new()
        .build(node(Finally::new()).child(node(main)).child(node(cleanup)))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
    assert_eq!(cleanup_handle.ticks(), 1);

    let (main, _) = ScriptNode::leaf(&[Status::Running, Status::Skipped]);
    let (cleanup, _) = ScriptNode::leaf(&[Status::Failure]);
    let mut tree = TreeBuilder::new()
        .build(node(Finally::new()).child(node(main)).child(node(cleanup)))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Failure);
}

#[test]
fn finally_waits_for_async_main_then_runs_cleanup_once() {
    let (main, main_handle) =
        ScriptNode::leaf(&[Status::Running, Status::Running, Status::Success]);
    let (cleanup, cleanup_handle) = ScriptNode::leaf(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(node(Finally::new()).child(node(main)).child(node(cleanup)))
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(cleanup_handle.ticks(), 0);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(cleanup_handle.ticks(), 0);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(main_handle.ticks(), 3);
    assert_eq!(cleanup_handle.ticks(), 1);
}

#[test]
fn finally_waits_for_async_cleanup_too() {
    let (main, main_handle) = ScriptNode::leaf(&[Status::Success]);
    let (cleanup, cleanup_handle) = ScriptNode::leaf(&[Status::Running, Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(node(Finally::new()).child(node(main)).child(node(cleanup)))
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(main_handle.ticks(), 1);
    assert_eq!(cleanup_handle.ticks(), 1);

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(main_handle.ticks(), 1);
    assert_eq!(cleanup_handle.ticks(), 2);
}

#[test]
fn finally_skips_cleanup_when_main_is_skipped_without_starting() {
    let (main, _) = ScriptNode::leaf(&[Status::Skipped]);
    let (cleanup, cleanup_handle) = ScriptNode::leaf(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(node(Finally::new()).child(node(main)).child(node(cleanup)))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Skipped);
    assert_eq!(cleanup_handle.ticks(), 0);
}

#[test]
fn finally_runs_cleanup_when_main_skipped_after_running() {
    let (main, main_handle) = ScriptNode::leaf(&[Status::Running, Status::Skipped]);
    let (cleanup, cleanup_handle) = ScriptNode::leaf(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(node(Finally::new()).child(node(main)).child(node(cleanup)))
        .unwrap();
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Skipped);
    assert_eq!(main_handle.ticks(), 2);
    assert_eq!(cleanup_handle.ticks(), 1);
}

#[test]
fn finally_runs_cleanup_then_propagates_main_error() {
    let (main, main_ticks, _) = ErrorNode::new("boom");
    let (cleanup, cleanup_handle) = ScriptNode::leaf(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(node(Finally::new()).child(node(main)).child(node(cleanup)))
        .unwrap();

    let err = tree.tick_once().unwrap_err();
    assert!(err.to_string().contains("boom"), "{err}");
    assert_eq!(main_ticks.load(Ordering::SeqCst), 1);
    assert_eq!(cleanup_handle.ticks(), 1);
}

#[test]
fn finally_keeps_cleanup_running_after_main_error_then_rethrows() {
    let (main, main_ticks, _) = ErrorNode::new("boom");
    let (cleanup, cleanup_handle) = ScriptNode::leaf(&[Status::Running, Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(node(Finally::new()).child(node(main)).child(node(cleanup)))
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(cleanup_handle.ticks(), 1);

    let err = tree.tick_once().unwrap_err();
    assert!(err.to_string().contains("boom"), "{err}");
    assert_eq!(main_ticks.load(Ordering::SeqCst), 1);
    assert_eq!(cleanup_handle.ticks(), 2);
}

#[test]
fn finally_cleanup_error_overrides_main_error() {
    let (main, main_ticks, _) = ErrorNode::new("main boom");
    let (cleanup, cleanup_ticks, _) = ErrorNode::new("cleanup boom");
    let mut tree = TreeBuilder::new()
        .build(node(Finally::new()).child(node(main)).child(node(cleanup)))
        .unwrap();

    let err = tree.tick_once().unwrap_err();
    assert!(err.to_string().contains("cleanup boom"), "{err}");
    assert!(!err.to_string().contains("main boom"), "{err}");
    assert_eq!(main_ticks.load(Ordering::SeqCst), 1);
    assert_eq!(cleanup_ticks.load(Ordering::SeqCst), 1);
}

#[test]
fn finally_cleanup_error_is_returned_and_resets_state() {
    let (main, main_handle) = ScriptNode::leaf(&[Status::Success]);
    let (cleanup, cleanup_ticks, _) = ErrorNode::new("cleanup boom");
    let mut tree = TreeBuilder::new()
        .build(node(Finally::new()).child(node(main)).child(node(cleanup)))
        .unwrap();

    let err = tree.tick_once().unwrap_err();
    assert!(err.to_string().contains("cleanup boom"), "{err}");
    assert_eq!(main_handle.ticks(), 1);
    assert_eq!(cleanup_ticks.load(Ordering::SeqCst), 1);

    let err = tree.tick_once().unwrap_err();
    assert!(err.to_string().contains("cleanup boom"), "{err}");
    assert_eq!(main_handle.ticks(), 2);
    assert_eq!(cleanup_ticks.load(Ordering::SeqCst), 2);
}

#[test]
fn finally_halt_while_main_running_ticks_cleanup_once() {
    let (main, main_handle) =
        ScriptNode::leaf(&[Status::Running, Status::Running, Status::Success]);
    let (cleanup, cleanup_handle) = ScriptNode::leaf(&[Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(node(Finally::new()).child(node(main)).child(node(cleanup)))
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    tree.halt().unwrap();
    assert_eq!(cleanup_handle.ticks(), 1);
    assert_eq!(main_handle.halts(), 1);

    // After halt, state resets; the next run executes the main child from the start and cleans up normally.
    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(cleanup_handle.ticks(), 2);
}

#[test]
fn finally_halt_timeout_keeps_ticking_cleanup_until_complete() {
    let (main, main_handle) = ScriptNode::leaf(&[Status::Running]);
    let (cleanup, cleanup_handle) = ScriptNode::leaf(&[Status::Running, Status::Success]);
    let finally = Finally::from_port_values(&[port("halt_timeout_msec", "50")]).unwrap();
    let mut tree = TreeBuilder::new()
        .build(node(finally).child(node(main)).child(node(cleanup)))
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(cleanup_handle.ticks(), 0);
    tree.halt().unwrap();
    assert_eq!(main_handle.halts(), 1);
    assert_eq!(cleanup_handle.ticks(), 2);
}

#[test]
fn finally_halt_timeout_halts_unfinished_cleanup_after_deadline() {
    let (main, _) = ScriptNode::leaf(&[Status::Running]);
    let (cleanup, cleanup_handle) = ScriptNode::leaf(&[Status::Running]);
    let finally = Finally::from_port_values(&[port("halt_timeout_msec", "40")]).unwrap();
    let mut tree = TreeBuilder::new()
        .build(node(finally).child(node(main)).child(node(cleanup)))
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    tree.halt().unwrap();
    assert!(
        cleanup_handle.ticks() >= 2,
        "ticks={}",
        cleanup_handle.ticks()
    );
    assert!(
        cleanup_handle.ticks() < 20,
        "ticks={}",
        cleanup_handle.ticks()
    );
    assert!(cleanup_handle.halts() >= 1);
}

#[test]
fn finally_halt_while_cleanup_running_keeps_single_cleanup_tick() {
    let (main, main_handle) = ScriptNode::leaf(&[Status::Success]);
    let (cleanup, cleanup_handle) =
        ScriptNode::leaf(&[Status::Running, Status::Running, Status::Success]);
    let mut tree = TreeBuilder::new()
        .build(node(Finally::new()).child(node(main)).child(node(cleanup)))
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Running);
    assert_eq!(cleanup_handle.ticks(), 1);
    tree.halt().unwrap();
    assert_eq!(main_handle.ticks(), 1);
    assert_eq!(cleanup_handle.ticks(), 2);
}
