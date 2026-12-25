//! Type-safe tree builder: `NodeBuilder` (node fragments) and `TreeBuilder` (assembly + dependency injection).

use crate::api::{
    Blackboard, BuildError, Clock, Error, Executor, FnNode, Guard, Hook, Node, NodeContext,
    NodeError, NodeId, NodeKind, NodeState, Observer, PortValueDef, Status, SystemClock,
    ThreadExecutor,
};
use crate::runtime::engine::Slot;
use crate::runtime::tree::Tree;

/// Node build fragment: node instance + children + guards/hooks + instance name.
pub struct NodeBuilder {
    pub(crate) node: Box<dyn Node>,
    pub(crate) name: String,
    pub(crate) registration_name: Option<String>,
    pub(crate) ports: Vec<PortValueDef>,
    pub(crate) children: Vec<NodeBuilder>,
    pub(crate) guards: Vec<Box<dyn Guard>>,
    pub(crate) hooks: Vec<Box<dyn Hook>>,
}

impl NodeBuilder {
    /// Wraps a node instance; the default instance name and registration metadata default to the Rust type's short name.
    pub fn new<N: Node>(node: N) -> Self {
        let type_name = short_type_name::<N>().to_string();
        Self {
            node: Box::new(node),
            name: type_name.clone(),
            registration_name: Some(type_name),
            ports: Vec::new(),
            children: Vec::new(),
            guards: Vec::new(),
            hooks: Vec::new(),
        }
    }

    /// Wraps a type-erased node instance (for example, the result of `Factory::build`).
    pub fn from_boxed(node: Box<dyn Node>, name: String) -> Self {
        Self {
            node,
            name,
            registration_name: None,
            ports: Vec::new(),
            children: Vec::new(),
            guards: Vec::new(),
            hooks: Vec::new(),
        }
    }

    /// Sets the node instance name (used for paths and snapshots).
    pub fn named(mut self, name: impl Into<String>) -> Self {
        self.name = name.into();
        self
    }

    /// Sets the registration name recorded for XML/definition export (defaults to the Rust type's short name).
    pub fn with_definition_name(mut self, name: impl Into<String>) -> Self {
        self.registration_name = Some(name.into());
        self
    }

    /// Records a port value for XML/definition export.
    pub fn with_port(mut self, port: impl Into<String>, value: impl Into<String>) -> Self {
        self.ports.push(PortValueDef {
            port: port.into(),
            value: value.into(),
        });
        self
    }

    /// Attaches a child fragment.
    pub fn child(mut self, child: NodeBuilder) -> Self {
        self.children.push(child);
        self
    }

    /// Attaches a precondition guard.
    pub fn with_guard(mut self, guard: Box<dyn Guard>) -> Self {
        self.guards.push(guard);
        self
    }

    /// Attaches a hook.
    pub fn with_hook(mut self, hook: Box<dyn Hook>) -> Self {
        self.hooks.push(hook);
        self
    }
}

/// Concise entry point: `node(MyAction::new(...))`.
pub fn node<N: Node>(node: N) -> NodeBuilder {
    NodeBuilder::new(node)
}

/// Builds a closure-backed Action leaf node (the closure may capture mutable per-node state).
pub fn action_fn<N, F>(name: N, tick: F) -> NodeBuilder
where
    N: Into<String>,
    F: FnMut(&mut dyn NodeContext) -> Result<Status, NodeError> + Send + 'static,
{
    let mut builder = node(FnNode::action(tick)).named(name);
    builder.registration_name = None;
    builder
}

/// Builds a closure-backed Condition leaf node.
pub fn condition_fn<N, F>(name: N, tick: F) -> NodeBuilder
where
    N: Into<String>,
    F: FnMut(&mut dyn NodeContext) -> Result<Status, NodeError> + Send + 'static,
{
    let mut builder = node(FnNode::condition(tick)).named(name);
    builder.registration_name = None;
    builder
}

/// Builds a closure-backed Decorator node; the closure receives the child's tick status.
pub fn decorator_fn<N, F>(name: N, mut tick: F) -> NodeBuilder
where
    N: Into<String>,
    F: FnMut(Status, &mut dyn NodeContext) -> Result<Status, NodeError> + Send + 'static,
{
    let mut builder = node(FnNode::new(
        NodeKind::Decorator,
        move |ctx: &mut dyn NodeContext| {
            let child_status: Status = ctx.tick_child(0)?.into();
            tick(child_status, ctx)
        },
    ))
    .named(name);
    builder.registration_name = None;
    builder
}

fn short_type_name<T: ?Sized>() -> &'static str {
    let full = std::any::type_name::<T>();
    full.rsplit("::").next().unwrap_or(full)
}

/// Assembles a `Tree` and injects dependencies (observers, clock, executor, blackboard).
#[derive(Default)]
pub struct TreeBuilder {
    observers: Vec<Box<dyn Observer>>,
    clock: Option<Box<dyn Clock>>,
    executor: Option<Box<dyn Executor>>,
    blackboard: Option<Blackboard>,
    tree_id: Option<String>,
}

impl TreeBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the tree definition ID stored on the built `Tree` (used by `Tree::tree_id` and XML/definition export).
    pub fn named(mut self, id: impl Into<String>) -> Self {
        self.tree_id = Some(id.into());
        self
    }

    /// Injects an observer (may be called multiple times).
    pub fn with_observer(mut self, observer: Box<dyn Observer>) -> Self {
        self.observers.push(observer);
        self
    }

    /// Injects a clock (defaults to `SystemClock`).
    pub fn with_clock(mut self, clock: Box<dyn Clock>) -> Self {
        self.clock = Some(clock);
        self
    }

    /// Injects an executor (defaults to `ThreadExecutor`).
    pub fn with_executor(mut self, executor: Box<dyn Executor>) -> Self {
        self.executor = Some(executor);
        self
    }

    /// Injects the initial blackboard.
    pub fn with_blackboard(mut self, blackboard: Blackboard) -> Self {
        self.blackboard = Some(blackboard);
        self
    }

    /// Validates the structure and builds the `Tree`.
    pub fn build(self, root: NodeBuilder) -> Result<Tree, Error> {
        let mut slots = Vec::new();
        let root_id = insert_node(root, None, &mut slots, 1)?;
        let clock: Box<dyn Clock> = self.clock.unwrap_or_else(|| Box::new(SystemClock::new()));
        let started_at = clock.now();
        let mut tree = Tree {
            slots,
            root: root_id,
            blackboard: self.blackboard.unwrap_or_default(),
            observer_ids: vec![None; self.observers.len()],
            observers: self.observers,
            next_observer_id: 1,
            next_guard_id: 1,
            next_hook_id: 1,
            next_subscription_id: 1,
            clock,
            executor: self
                .executor
                .unwrap_or_else(|| Box::new(ThreadExecutor::new())),
            tick_seq: 0,
            started_at,
            last_tick_duration: None,
            wake_up: crate::api::WakeUpSignal::new(),
            tree_id: self.tree_id,
        };
        let snapshot = tree.tree_snapshot();
        let metadata = tree.tree_metadata_snapshot();
        let blackboard = tree.blackboard_snapshot();
        for observer in &mut tree.observers {
            observer.on_tree_snapshot(&snapshot);
            observer.on_tree_structure(&metadata);
            observer.on_blackboard_snapshot(&blackboard);
        }
        Ok(tree)
    }
}

const MAX_TREE_DEPTH: usize = 256;

fn insert_node(
    builder: NodeBuilder,
    parent_path: Option<&str>,
    slots: &mut Vec<Slot>,
    depth: usize,
) -> Result<NodeId, BuildError> {
    if depth > MAX_TREE_DEPTH {
        return Err(BuildError::new(format!(
            "tree nesting depth exceeds maximum {MAX_TREE_DEPTH}"
        )));
    }
    let NodeBuilder {
        node,
        name,
        registration_name,
        ports,
        children,
        guards,
        hooks,
    } = builder;
    let full_path = match parent_path {
        Some(parent) => format!("{parent}/{name}"),
        None => name.clone(),
    };
    let kind = node.kind();
    node.validate_children(children.len())
        .map_err(|err| BuildError::new(format!("node '{full_path}': {err}")))?;

    let id = NodeId::new(slots.len() as u32);
    let guard_ids = vec![None; guards.len()];
    let hook_ids = vec![None; hooks.len()];
    slots.push(Slot {
        node: Some(node),
        name,
        full_path: full_path.clone(),
        registration_name,
        ports,
        kind,
        children: Vec::new(),
        state: NodeState::Idle,
        guards,
        guard_ids,
        hooks,
        hook_ids,
        tick_monitor: None,
    });

    let mut child_ids = Vec::with_capacity(children.len());
    for child in children {
        child_ids.push(insert_node(child, Some(&full_path), slots, depth + 1)?);
    }
    slots[id.raw() as usize].children = child_ids;
    Ok(id)
}
