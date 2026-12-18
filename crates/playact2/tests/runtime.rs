use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use playact2::*;

struct ProbeNode {
    kind: NodeKind,
    on_tick: Box<dyn FnMut(&mut dyn NodeContext) -> Result<Status, NodeError> + Send>,
}

impl ProbeNode {
    fn leaf(
        f: impl FnMut(&mut dyn NodeContext) -> Result<Status, NodeError> + Send + 'static,
    ) -> Self {
        Self {
            kind: NodeKind::Action,
            on_tick: Box::new(f),
        }
    }

    fn control(
        f: impl FnMut(&mut dyn NodeContext) -> Result<Status, NodeError> + Send + 'static,
    ) -> Self {
        Self {
            kind: NodeKind::Control,
            on_tick: Box::new(f),
        }
    }

    fn decorator(
        f: impl FnMut(&mut dyn NodeContext) -> Result<Status, NodeError> + Send + 'static,
    ) -> Self {
        Self {
            kind: NodeKind::Decorator,
            on_tick: Box::new(f),
        }
    }
}

impl Node for ProbeNode {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        (self.on_tick)(ctx)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        self.kind
    }
}

#[test]
fn tick_until_complete_keeps_ticking_while_running() {
    let ticks = Arc::new(AtomicUsize::new(0));
    let ticks_for_node = Arc::clone(&ticks);
    let mut tree = TreeBuilder::new()
        .build(
            node(ProbeNode::leaf(move |_| {
                let n = ticks_for_node.fetch_add(1, Ordering::SeqCst);
                Ok(if n < 2 {
                    Status::Running
                } else {
                    Status::Success
                })
            }))
            .named("leaf"),
        )
        .unwrap();

    assert_eq!(tree.tick_until_complete().unwrap(), NodeState::Success);
    assert_eq!(ticks.load(Ordering::SeqCst), 3);
}

#[test]
fn build_rejects_leaf_with_children() {
    let root_builder = node(ProbeNode::leaf(|_| Ok(Status::Success)))
        .named("leaf")
        .child(node(ProbeNode::leaf(|_| Ok(Status::Success))).named("extra"));
    let err = match TreeBuilder::new().build(root_builder) {
        Ok(_) => panic!("expected build error"),
        Err(err) => err,
    };
    match &err {
        Error::Build(e) => {
            let msg = e.to_string();
            assert!(msg.contains("leaf"), "unexpected message: {msg}");
            assert!(msg.contains("children"), "unexpected message: {msg}");
        }
        other => panic!("unexpected error: {other:?}"),
    }
}

#[test]
fn build_validates_decorator_and_control_child_counts() {
    let empty_decorator = node(ProbeNode::decorator(|ctx| {
        let _ = ctx.tick_child(0)?;
        Ok(Status::Success)
    }))
    .named("decorator");
    match TreeBuilder::new().build(empty_decorator) {
        Err(Error::Build(e)) => assert!(e.to_string().contains("exactly 1 child")),
        other => panic!("expected build error, got {other:?}"),
    }

    let two_child_decorator = node(ProbeNode::decorator(|ctx| {
        let _ = ctx.tick_child(0)?;
        Ok(Status::Success)
    }))
    .named("decorator")
    .child(node(ProbeNode::leaf(|_| Ok(Status::Success))).named("a"))
    .child(node(ProbeNode::leaf(|_| Ok(Status::Success))).named("b"));
    match TreeBuilder::new().build(two_child_decorator) {
        Err(Error::Build(e)) => assert!(e.to_string().contains("exactly 1 child")),
        other => panic!("expected build error, got {other:?}"),
    }

    let empty_control = node(ProbeNode::control(|_| Ok(Status::Failure))).named("control");
    match TreeBuilder::new().build(empty_control) {
        Err(Error::Build(e)) => assert!(e.to_string().contains("at least 1 child")),
        other => panic!("expected build error, got {other:?}"),
    }

    let one_child_control = node(ProbeNode::control(|ctx| {
        Ok(match ctx.tick_child(0)? {
            TickOutcome::Success => Status::Success,
            _ => Status::Failure,
        })
    }))
    .named("control")
    .child(node(ProbeNode::leaf(|_| Ok(Status::Success))).named("only"));
    assert!(TreeBuilder::new().build(one_child_control).is_ok());
}

#[test]
fn tree_snapshot_exposes_structure_and_state() {
    let root_builder = node(ProbeNode::control(|ctx| match ctx.tick_child(0)? {
        TickOutcome::Success => Ok(Status::Success),
        _ => Ok(Status::Failure),
    }))
    .named("root")
    .child(node(ProbeNode::leaf(|_| Ok(Status::Success))).named("child"));
    let mut tree = TreeBuilder::new().build(root_builder).unwrap();
    let root = tree.root_id();
    let child = tree.node_id("root/child").unwrap();
    assert_eq!(tree.node_count(), 2);
    assert!(tree.node_id("root/missing").is_none());

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);

    let snapshot = tree.tree_snapshot();
    assert_eq!(snapshot.root, root);
    assert_eq!(snapshot.nodes.len(), 2);
    let root_snap = &snapshot.nodes[0];
    assert_eq!(root_snap.id, root);
    assert_eq!(root_snap.name, "root");
    assert_eq!(root_snap.full_path, "root");
    assert_eq!(root_snap.kind, NodeKind::Control);
    assert_eq!(root_snap.state, NodeState::Success);
    assert_eq!(root_snap.children, vec![child]);

    let child_snap = &snapshot.nodes[1];
    assert_eq!(child_snap.id, child);
    assert_eq!(child_snap.full_path, "root/child");
    assert_eq!(child_snap.kind, NodeKind::Action);
    assert_eq!(child_snap.state, NodeState::Success);
    assert!(child_snap.children.is_empty());
}

#[test]
fn tree_exposes_blackboard_and_blackboard_snapshot() {
    let key = Key::<u32>::new("input");
    let key_for_node = key.clone();
    let seen = Arc::new(Mutex::new(None));
    let seen_for_node = Arc::clone(&seen);
    let mut tree = TreeBuilder::new()
        .build(
            node(ProbeNode::leaf(move |ctx| {
                let value = ctx
                    .blackboard()
                    .get(&key_for_node)
                    .map_err(|err| NodeError::new(err.to_string()))?
                    .unwrap_or(0);
                *seen_for_node.lock().unwrap() = Some(value);
                ctx.blackboard_mut()
                    .set(&Key::<String>::new("output"), format!("value={value}"))
                    .map_err(|err| NodeError::new(err.to_string()))?;
                Ok(Status::Success)
            }))
            .named("leaf"),
        )
        .unwrap();

    tree.blackboard_mut().set(&key, 42).unwrap();
    assert_eq!(tree.blackboard().get(&key).unwrap(), Some(42));
    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(*seen.lock().unwrap(), Some(42));

    let snapshot = tree.blackboard_snapshot();
    assert_eq!(
        snapshot
            .get("output")
            .unwrap()
            .downcast_ref::<String>()
            .map(String::as_str),
        Some("value=42")
    );
    assert_eq!(
        snapshot.get("input").unwrap().downcast_ref::<u32>(),
        Some(&42)
    );
}

struct FixedClock(Instant);

impl Clock for FixedClock {
    fn now(&self) -> Instant {
        self.0
    }
}

struct CountingExecutor {
    inner: ThreadExecutor,
    spawned: Arc<AtomicUsize>,
}

impl Executor for CountingExecutor {
    fn spawn(
        &self,
        task: Box<dyn FnOnce(CancelToken) + Send + 'static>,
    ) -> Result<Box<dyn Task>, NodeError> {
        self.spawned.fetch_add(1, Ordering::SeqCst);
        self.inner.spawn(task)
    }
}

#[test]
fn tree_builder_injects_clock_and_executor() {
    let fixed = Instant::now();
    let seen_clock = Arc::new(Mutex::new(None));
    let seen_clock_for_node = Arc::clone(&seen_clock);
    let ran = Arc::new(AtomicBool::new(false));
    let ran_for_node = Arc::clone(&ran);
    let spawned = Arc::new(AtomicUsize::new(0));
    let spawned_for_node = Arc::clone(&spawned);

    let executor = CountingExecutor {
        inner: ThreadExecutor::new(),
        spawned: Arc::clone(&spawned),
    };
    let mut tree = TreeBuilder::new()
        .with_clock(Box::new(FixedClock(fixed)))
        .with_executor(Box::new(executor))
        .build(
            node(ProbeNode::leaf(move |ctx| {
                *seen_clock_for_node.lock().unwrap() = Some(ctx.clock().now());
                let ran_for_task = Arc::clone(&ran_for_node);
                ctx.executor()
                    .spawn(Box::new(move |_token| {
                        ran_for_task.store(true, Ordering::SeqCst);
                    }))
                    .map_err(|e| NodeError::new(e.to_string()))?;
                assert_eq!(spawned_for_node.load(Ordering::SeqCst), 1);
                assert!(!ran_for_node.load(Ordering::SeqCst));
                Ok(Status::Success)
            }))
            .named("leaf"),
        )
        .unwrap();

    assert_eq!(tree.tick_once().unwrap(), NodeState::Success);
    assert_eq!(*seen_clock.lock().unwrap(), Some(fixed));
    assert_eq!(spawned.load(Ordering::SeqCst), 1);

    // Wait for the background task to complete
    let deadline = Instant::now() + std::time::Duration::from_secs(3);
    while !ran.load(Ordering::SeqCst) && Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(ran.load(Ordering::SeqCst));
}
