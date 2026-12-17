//! 类型安全树构建器：`NodeBuilder`（节点片段）与 `TreeBuilder`（组装 + 注入依赖）。

use crate::api::{
    Blackboard, BuildError, Clock, Error, Executor, Guard, Hook, Node, NodeId, NodeState, Observer,
    SystemClock, ThreadExecutor,
};
use crate::runtime::engine::Slot;
use crate::runtime::tree::Tree;

/// 节点构建片段：节点实例 + 子节点 + guard/hook + 实例名。
pub struct NodeBuilder {
    pub(crate) node: Box<dyn Node>,
    pub(crate) name: String,
    pub(crate) children: Vec<NodeBuilder>,
    pub(crate) guards: Vec<Box<dyn Guard>>,
    pub(crate) hooks: Vec<Box<dyn Hook>>,
}

impl NodeBuilder {
    /// 包装一个节点实例；默认实例名取 Rust 类型短名。
    pub fn new<N: Node>(node: N) -> Self {
        Self {
            node: Box::new(node),
            name: short_type_name::<N>().to_string(),
            children: Vec::new(),
            guards: Vec::new(),
            hooks: Vec::new(),
        }
    }

    /// 包装一个类型擦除的节点实例（例如 `Factory::build` 的返回值）。
    pub fn from_boxed(node: Box<dyn Node>, name: String) -> Self {
        Self {
            node,
            name,
            children: Vec::new(),
            guards: Vec::new(),
            hooks: Vec::new(),
        }
    }

    /// 设置节点实例名（用于路径与快照）。
    pub fn named(mut self, name: impl Into<String>) -> Self {
        self.name = name.into();
        self
    }

    /// 附加一个子节点片段。
    pub fn child(mut self, child: NodeBuilder) -> Self {
        self.children.push(child);
        self
    }

    /// 附加前置 guard。
    pub fn with_guard(mut self, guard: Box<dyn Guard>) -> Self {
        self.guards.push(guard);
        self
    }

    /// 附加 hook。
    pub fn with_hook(mut self, hook: Box<dyn Hook>) -> Self {
        self.hooks.push(hook);
        self
    }
}

/// 简洁入口：`node(MyAction::new(...))`。
pub fn node<N: Node>(node: N) -> NodeBuilder {
    NodeBuilder::new(node)
}

fn short_type_name<T: ?Sized>() -> &'static str {
    let full = std::any::type_name::<T>();
    full.rsplit("::").next().unwrap_or(full)
}

/// 组装 `Tree` 并注入依赖（观察者、时钟、执行器、黑板）。
#[derive(Default)]
pub struct TreeBuilder {
    observers: Vec<Box<dyn Observer>>,
    clock: Option<Box<dyn Clock>>,
    executor: Option<Box<dyn Executor>>,
    blackboard: Option<Blackboard>,
}

impl TreeBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    /// 注入观察者（可多次调用）。
    pub fn with_observer(mut self, observer: Box<dyn Observer>) -> Self {
        self.observers.push(observer);
        self
    }

    /// 注入时钟（默认 `SystemClock`）。
    pub fn with_clock(mut self, clock: Box<dyn Clock>) -> Self {
        self.clock = Some(clock);
        self
    }

    /// 注入执行器（默认 `ThreadExecutor`）。
    pub fn with_executor(mut self, executor: Box<dyn Executor>) -> Self {
        self.executor = Some(executor);
        self
    }

    /// 注入初始黑板。
    pub fn with_blackboard(mut self, blackboard: Blackboard) -> Self {
        self.blackboard = Some(blackboard);
        self
    }

    /// 校验结构并构建 `Tree`。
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
        };
        let snapshot = tree.tree_snapshot();
        for observer in &mut tree.observers {
            observer.on_tree_snapshot(&snapshot);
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
