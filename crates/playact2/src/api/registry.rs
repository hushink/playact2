//! 节点注册表：静态 manifest + 构建函数（默认构造与端口感知构造）。

use std::any::TypeId;
use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use crate::api::config::{
    FromPortValues, parse_port_literal, resolve_port_pointer, validate_ports,
};
use crate::api::error::{Error, LoaderError, PortError, RegistryError};
use crate::api::guard::ConditionCompiler;
use crate::api::key::Key;
use crate::api::loader::{
    NodeDef, NodeModel, NodeModelKind, PortModel, PortModelDirection, PortValueDef, TreeDefinition,
};
use crate::api::manifest::{NodeKind, NodeManifest, NodeManifestInfo};
use crate::api::node::{Node, NodeContext};
use crate::api::observer::{BlackboardChange, ObserverEvent};
use crate::api::port::{PortDirection, PortValue};
use crate::api::status::Status;
use crate::api::value::ValueView;

type BuildFn = Arc<dyn Fn() -> Result<Box<dyn Node>, Error> + Send + Sync>;
type PortsBuildFn = Arc<dyn Fn(&[PortValueDef]) -> Result<Box<dyn Node>, Error> + Send + Sync>;
type NodeSubstitutionFn = Arc<dyn Fn(&NodeDef, &str) -> Result<Box<dyn Node>, Error> + Send + Sync>;

pub(crate) enum SubstitutionAction {
    Builder(NodeSubstitutionFn),
    NodeType(String),
}

pub(crate) struct NodeSubstitution {
    pub(crate) filter: String,
    pub(crate) action: SubstitutionAction,
}

/// 注册选项。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RegisterOptions {
    /// 是否允许覆盖同名注册（默认 false：重名报错）。
    pub allow_replace: bool,
}

/// 已注册节点条目。
#[derive(Clone)]
pub struct NodeRegistration {
    manifest: NodeManifestInfo,
    build: BuildFn,
    ports_build: PortsBuildFn,
}

impl NodeRegistration {
    /// 静态清单数据。
    pub fn manifest(&self) -> NodeManifestInfo {
        self.manifest
    }

    /// 调用默认构建函数创建节点（等价于空的端口列表）。
    pub fn build(&self) -> Result<Box<dyn Node>, Error> {
        (self.build)()
    }

    /// 以原始端口值构造节点。
    pub fn build_with_ports(&self, ports: &[PortValueDef]) -> Result<Box<dyn Node>, Error> {
        (self.ports_build)(ports)
    }
}

impl fmt::Debug for NodeRegistration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NodeRegistration")
            .field("manifest", &self.manifest)
            .finish()
    }
}

/// 节点注册表。
#[derive(Default)]
pub struct Factory {
    entries: HashMap<String, NodeRegistration>,
    pub(crate) condition_compiler: Option<Arc<dyn ConditionCompiler>>,
    pub(crate) tree_definitions: HashMap<String, TreeDefinition>,
    pub(crate) runtime_subtree_remapping: bool,
    pub(crate) strict_subtree_ports: bool,
    substitutions: Vec<NodeSubstitution>,
}

impl fmt::Debug for Factory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Factory")
            .field("entries", &self.entries.keys().collect::<Vec<_>>())
            .field("has_condition_compiler", &self.condition_compiler.is_some())
            .field(
                "tree_definitions",
                &self.tree_definitions.keys().collect::<Vec<_>>(),
            )
            .field("runtime_subtree_remapping", &self.runtime_subtree_remapping)
            .field("strict_subtree_ports", &self.strict_subtree_ports)
            .field("substitutions", &self.substitutions.len())
            .finish()
    }
}

impl Factory {
    pub fn new() -> Self {
        Self::default()
    }

    /// 设置前置/后置条件脚本编译器（用于实例化带 `_failureIf` 等保留属性的 NodeDef）。
    pub fn set_condition_compiler(&mut self, compiler: Arc<dyn ConditionCompiler>) {
        self.condition_compiler = Some(compiler);
    }

    /// 注册子树定义；`NodeDefKind::SubTreeRef { tree_id }` 在实例化时按 `def.id` 查找。
    pub fn register_tree_definition(&mut self, def: TreeDefinition) -> Result<(), LoaderError> {
        if self.tree_definitions.contains_key(&def.id) {
            return Err(LoaderError::new(format!(
                "tree definition '{}' is already registered",
                def.id
            )));
        }
        self.tree_definitions.insert(def.id.clone(), def);
        Ok(())
    }

    /// 查询已注册的子树定义。
    pub fn tree_definition(&self, id: &str) -> Option<&TreeDefinition> {
        self.tree_definitions.get(id)
    }

    /// 按 ID 排序返回所有已注册子树定义 ID。
    pub fn tree_definition_ids(&self) -> Vec<&str> {
        let mut ids: Vec<&str> = self.tree_definitions.keys().map(String::as_str).collect();
        ids.sort_unstable();
        ids
    }

    /// 移除已注册的子树定义；返回是否存在并被移除。
    pub fn unregister_tree_definition(&mut self, id: &str) -> bool {
        self.tree_definitions.remove(id).is_some()
    }

    /// 启用/禁用运行期 `SubTreeRef` 端口重映射（默认 false：带端口的 `SubTreeRef` 实例化时报错）。
    ///
    /// 启用后，`SubTreeRef` 上的普通端口作为子树内 `{port}` 指针的重映射（值为 `{name}` 时映射到
    /// 指针，其它为字面量）；嵌套子树的重映射会逐层复合。脚本条件属性不参与重映射。
    pub fn set_runtime_subtree_remapping(&mut self, enabled: bool) {
        self.runtime_subtree_remapping = enabled;
    }

    /// 启用/禁用运行期 `SubTree` 模型必填端口校验（默认 false）。
    ///
    /// 启用后，引用的子树定义若在其 `TreeNodesModel` 中为 `SubTree` 声明了没有 `default` 且未显式重映射的端口，
    /// 实例化返回 `LoaderError`；有 `default` 的端口在启用运行期重映射时按默认值参与重映射。
    pub fn set_strict_subtree_ports(&mut self, enabled: bool) {
        self.strict_subtree_ports = enabled;
    }

    /// 添加节点替换规则（按规则添加顺序匹配第一条）：`filter` 匹配节点实例名、注册名（ID）或
    /// 带 `*`/`?` 通配符的完整路径。
    ///
    /// 命中时使用 `build(原 NodeDef, 完整路径)` 构造替换节点；替换节点必须与原节点同 `NodeKind`，
    /// 或为 `Action`/`Condition` 叶节点（此时不构建原节点的子节点）。
    pub fn add_node_substitution<F>(&mut self, filter: impl Into<String>, build: F)
    where
        F: Fn(&NodeDef, &str) -> Result<Box<dyn Node>, Error> + Send + Sync + 'static,
    {
        self.substitutions.push(NodeSubstitution {
            filter: filter.into(),
            action: SubstitutionAction::Builder(Arc::new(build)),
        });
    }

    /// 添加节点类型替换规则：命中后以另一已注册节点类型构建（原端口按目标 manifest 过滤）。
    pub fn add_node_type_substitution(
        &mut self,
        filter: impl Into<String>,
        node_type: impl Into<String>,
    ) {
        self.substitutions.push(NodeSubstitution {
            filter: filter.into(),
            action: SubstitutionAction::NodeType(node_type.into()),
        });
    }

    /// 清除所有节点替换规则。
    pub fn clear_node_substitutions(&mut self) {
        self.substitutions.clear();
    }

    pub(crate) fn find_substitution(
        &self,
        registration_name: &str,
        instance_name: Option<&str>,
        path: &str,
    ) -> Option<&NodeSubstitution> {
        self.substitutions.iter().find(|substitution| {
            substitution.filter == registration_name
                || instance_name.is_some_and(|name| substitution.filter == name)
                || substitution.filter == path
                || Self::wildcard_match(&substitution.filter, path)
        })
    }

    pub(crate) fn build_substituted_node(
        &self,
        substitution: &NodeSubstitution,
        def: &NodeDef,
        regular_ports: &[PortValueDef],
        path: &str,
    ) -> Result<Box<dyn Node>, Error> {
        match &substitution.action {
            SubstitutionAction::Builder(build) => build(def, path),
            SubstitutionAction::NodeType(target) => {
                let manifest = self.manifest(target).ok_or_else(|| {
                    LoaderError::new(format!("substituted node ID '{target}' not found"))
                })?;
                let ports: Vec<PortValueDef> = regular_ports
                    .iter()
                    .filter(|port| manifest.port(&port.port).is_some())
                    .cloned()
                    .collect();
                self.build_with_ports(target, &ports)
            }
        }
    }

    /// 注册 `T`：名称与端口元数据来自 `T::MANIFEST`，实例由 `T::default()` 创建。
    pub fn register<T>(&mut self) -> Result<(), RegistryError>
    where
        T: Node + NodeManifest + Default,
    {
        self.register_with::<T>(RegisterOptions::default())
    }

    /// 带选项注册 `T`（可显式覆盖同名条目）。
    pub fn register_with<T>(&mut self, options: RegisterOptions) -> Result<(), RegistryError>
    where
        T: Node + NodeManifest + Default,
    {
        self.register_builder_with(
            T::MANIFEST,
            || Ok(Box::new(T::default()) as Box<dyn Node>),
            options,
        )
    }

    /// 以自定义构建函数注册；名称取自 `manifest.name`。
    pub fn register_builder<F>(
        &mut self,
        manifest: NodeManifestInfo,
        build: F,
    ) -> Result<(), RegistryError>
    where
        F: Fn() -> Result<Box<dyn Node>, Error> + Send + Sync + 'static,
    {
        self.register_builder_with(manifest, build, RegisterOptions::default())
    }

    /// 以自定义构建函数注册，并指定选项。
    pub fn register_builder_with<F>(
        &mut self,
        manifest: NodeManifestInfo,
        build: F,
        options: RegisterOptions,
    ) -> Result<(), RegistryError>
    where
        F: Fn() -> Result<Box<dyn Node>, Error> + Send + Sync + 'static,
    {
        let build: BuildFn = Arc::new(build);
        let ports_build: PortsBuildFn = {
            let build = Arc::clone(&build);
            Arc::new(move |_ports| build())
        };
        self.insert(manifest, build, ports_build, options)
    }

    /// 注册可由原始端口值构造的节点类型（通常配合 `#[derive(BTNode)]` 使用）。
    pub fn register_ports<T>(&mut self) -> Result<(), RegistryError>
    where
        T: Node + NodeManifest + FromPortValues + 'static,
    {
        self.register_ports_with::<T>(RegisterOptions::default())
    }

    /// 带选项注册可由原始端口值构造的节点类型。
    pub fn register_ports_with<T>(&mut self, options: RegisterOptions) -> Result<(), RegistryError>
    where
        T: Node + NodeManifest + FromPortValues + 'static,
    {
        self.register_ports_builder_with(
            T::MANIFEST,
            |ports| Ok(Box::new(T::from_port_values(ports)?) as Box<dyn Node>),
            options,
        )
    }

    /// 以自定义注册名注册 `T`（端口清单沿用 `T::MANIFEST` 的声明，仅替换注册名）。
    pub fn register_ports_as<T>(&mut self, name: &'static str) -> Result<(), RegistryError>
    where
        T: Node + NodeManifest + FromPortValues + 'static,
    {
        let manifest = NodeManifestInfo {
            name,
            ..T::MANIFEST
        };
        self.register_ports_builder_with(
            manifest,
            |ports| Ok(Box::new(T::from_port_values(ports)?) as Box<dyn Node>),
            RegisterOptions::default(),
        )
    }

    /// 以端口感知构建函数注册；名称取自 `manifest.name`。
    pub fn register_ports_builder<F>(
        &mut self,
        manifest: NodeManifestInfo,
        build: F,
    ) -> Result<(), RegistryError>
    where
        F: Fn(&[PortValueDef]) -> Result<Box<dyn Node>, Error> + Send + Sync + 'static,
    {
        self.register_ports_builder_with(manifest, build, RegisterOptions::default())
    }

    /// 以端口感知构建函数注册，并指定选项。
    pub fn register_ports_builder_with<F>(
        &mut self,
        manifest: NodeManifestInfo,
        build: F,
        options: RegisterOptions,
    ) -> Result<(), RegistryError>
    where
        F: Fn(&[PortValueDef]) -> Result<Box<dyn Node>, Error> + Send + Sync + 'static,
    {
        let ports_build: PortsBuildFn = Arc::new(build);
        let build: BuildFn = {
            let ports_build = Arc::clone(&ports_build);
            Arc::new(move || ports_build(&[]))
        };
        self.insert(manifest, build, ports_build, options)
    }

    /// 以闭包注册无端口 Action 节点（对应上游 `registerSimpleAction`）。
    pub fn register_simple_action<F>(
        &mut self,
        name: &'static str,
        tick: F,
    ) -> Result<(), RegistryError>
    where
        F: Fn(&mut dyn NodeContext) -> Result<Status, crate::api::NodeError>
            + Send
            + Sync
            + 'static,
    {
        let tick = Arc::new(tick);
        self.register_builder(
            NodeManifestInfo::new(name, NodeKind::Action, &[]),
            move || {
                Ok(Box::new(SimpleLeafNode {
                    kind: NodeKind::Action,
                    tick: Arc::clone(&tick),
                }) as Box<dyn Node>)
            },
        )
    }

    /// 以闭包注册无端口 Condition 节点（对应上游 `registerSimpleCondition`）。
    pub fn register_simple_condition<F>(
        &mut self,
        name: &'static str,
        tick: F,
    ) -> Result<(), RegistryError>
    where
        F: Fn(&mut dyn NodeContext) -> Result<Status, crate::api::NodeError>
            + Send
            + Sync
            + 'static,
    {
        let tick = Arc::new(tick);
        self.register_builder(
            NodeManifestInfo::new(name, NodeKind::Condition, &[]),
            move || {
                Ok(Box::new(SimpleLeafNode {
                    kind: NodeKind::Condition,
                    tick: Arc::clone(&tick),
                }) as Box<dyn Node>)
            },
        )
    }

    /// 以闭包注册 Decorator 节点（对应上游 `registerSimpleDecorator`）：闭包接收子节点 tick
    /// 结果并返回装饰器节点的状态。
    pub fn register_simple_decorator<F>(
        &mut self,
        name: &'static str,
        tick: F,
    ) -> Result<(), RegistryError>
    where
        F: Fn(Status, &mut dyn NodeContext) -> Result<Status, crate::api::NodeError>
            + Send
            + Sync
            + 'static,
    {
        let tick = Arc::new(tick);
        self.register_builder(
            NodeManifestInfo::new(name, NodeKind::Decorator, &[]),
            move || {
                Ok(Box::new(SimpleDecoratorNode {
                    tick: Arc::clone(&tick),
                }) as Box<dyn Node>)
            },
        )
    }

    /// 以闭包注册带端口的 Action 节点；闭包通过 [`SimplePorts`] 读取输入/写入输出端口。
    pub fn register_simple_action_with_ports<F>(
        &mut self,
        manifest: NodeManifestInfo,
        tick: F,
    ) -> Result<(), RegistryError>
    where
        F: for<'a> Fn(
                &mut dyn NodeContext,
                SimplePorts<'a>,
            ) -> Result<Status, crate::api::NodeError>
            + Send
            + Sync
            + 'static,
    {
        let manifest = NodeManifestInfo {
            kind: NodeKind::Action,
            ..manifest
        };
        let tick = Arc::new(tick);
        self.register_ports_builder(manifest, move |ports| {
            validate_ports(manifest, ports)?;
            Ok(Box::new(SimpleLeafNodeWithPorts {
                kind: NodeKind::Action,
                tick: Arc::clone(&tick),
                manifest,
                ports: ports.to_vec(),
            }) as Box<dyn Node>)
        })
    }

    /// 以闭包注册带端口的 Condition 节点。
    pub fn register_simple_condition_with_ports<F>(
        &mut self,
        manifest: NodeManifestInfo,
        tick: F,
    ) -> Result<(), RegistryError>
    where
        F: for<'a> Fn(
                &mut dyn NodeContext,
                SimplePorts<'a>,
            ) -> Result<Status, crate::api::NodeError>
            + Send
            + Sync
            + 'static,
    {
        let manifest = NodeManifestInfo {
            kind: NodeKind::Condition,
            ..manifest
        };
        let tick = Arc::new(tick);
        self.register_ports_builder(manifest, move |ports| {
            validate_ports(manifest, ports)?;
            Ok(Box::new(SimpleLeafNodeWithPorts {
                kind: NodeKind::Condition,
                tick: Arc::clone(&tick),
                manifest,
                ports: ports.to_vec(),
            }) as Box<dyn Node>)
        })
    }

    /// 以闭包注册带端口的 Decorator 节点；闭包接收子节点状态与 [`SimplePorts`]。
    pub fn register_simple_decorator_with_ports<F>(
        &mut self,
        manifest: NodeManifestInfo,
        tick: F,
    ) -> Result<(), RegistryError>
    where
        F: for<'a> Fn(
                Status,
                &mut dyn NodeContext,
                SimplePorts<'a>,
            ) -> Result<Status, crate::api::NodeError>
            + Send
            + Sync
            + 'static,
    {
        let manifest = NodeManifestInfo {
            kind: NodeKind::Decorator,
            ..manifest
        };
        let tick = Arc::new(tick);
        self.register_ports_builder(manifest, move |ports| {
            validate_ports(manifest, ports)?;
            Ok(Box::new(SimpleDecoratorNodeWithPorts {
                tick: Arc::clone(&tick),
                manifest,
                ports: ports.to_vec(),
            }) as Box<dyn Node>)
        })
    }

    fn wildcard_match(pattern: &str, text: &str) -> bool {
        let pattern: Vec<char> = pattern.chars().collect();
        let text: Vec<char> = text.chars().collect();
        let (mut pi, mut ti) = (0usize, 0usize);
        let mut star: Option<(usize, usize)> = None;
        while ti < text.len() {
            if pi < pattern.len() && (pattern[pi] == '?' || pattern[pi] == text[ti]) {
                pi += 1;
                ti += 1;
            } else if pi < pattern.len() && pattern[pi] == '*' {
                star = Some((pi, ti));
                pi += 1;
            } else if let Some((star_pi, star_ti)) = star {
                pi = star_pi + 1;
                ti = star_ti + 1;
                star = Some((star_pi, star_ti + 1));
            } else {
                return false;
            }
        }
        while pi < pattern.len() && pattern[pi] == '*' {
            pi += 1;
        }
        pi == pattern.len()
    }

    fn insert(
        &mut self,
        manifest: NodeManifestInfo,
        build: BuildFn,
        ports_build: PortsBuildFn,
        options: RegisterOptions,
    ) -> Result<(), RegistryError> {
        let name = manifest.name;
        if !options.allow_replace && self.entries.contains_key(name) {
            return Err(RegistryError::DuplicateName {
                name: name.to_string(),
            });
        }
        self.entries.insert(
            name.to_string(),
            NodeRegistration {
                manifest,
                build,
                ports_build,
            },
        );
        Ok(())
    }

    /// 查询节点清单。
    pub fn manifest(&self, name: &str) -> Option<NodeManifestInfo> {
        self.entries.get(name).map(|entry| entry.manifest)
    }

    /// 从所有已注册节点的静态清单生成 `TreeNodesModel` 节点模型（按注册名排序）。
    pub fn node_models(&self) -> Vec<NodeModel> {
        let mut models: Vec<NodeModel> = self
            .entries
            .values()
            .map(|entry| {
                let manifest = entry.manifest;
                let kind = match manifest.kind {
                    NodeKind::Action => NodeModelKind::Action,
                    NodeKind::Condition => NodeModelKind::Condition,
                    NodeKind::Control => NodeModelKind::Control,
                    NodeKind::Decorator => NodeModelKind::Decorator,
                };
                let mut model = NodeModel::new(kind, manifest.name);
                if !manifest.description.is_empty() {
                    model = model.with_description(manifest.description);
                }
                for port in manifest.ports {
                    let direction = match port.direction {
                        PortDirection::Input => PortModelDirection::Input,
                        PortDirection::Output => PortModelDirection::Output,
                        PortDirection::InOut => PortModelDirection::InOut,
                    };
                    let mut port_model =
                        PortModel::new(direction, port.name).with_type(port.type_name());
                    if let Some(default) = port.default_value {
                        port_model = port_model.with_default(default);
                    }
                    if !port.description.is_empty() {
                        port_model = port_model.with_description(port.description);
                    }
                    model = model.with_port(port_model);
                }
                model
            })
            .collect();
        models.sort_by(|a, b| a.id.cmp(&b.id));
        models
    }

    /// 是否已注册。
    pub fn contains(&self, name: &str) -> bool {
        self.entries.contains_key(name)
    }

    /// 按名称排序返回所有已注册节点名。
    pub fn registered_names(&self) -> Vec<&str> {
        let mut names: Vec<&str> = self.entries.keys().map(String::as_str).collect();
        names.sort_unstable();
        names
    }

    /// 移除已注册节点；返回是否存在并被移除。
    pub fn unregister(&mut self, name: &str) -> bool {
        self.entries.remove(name).is_some()
    }

    /// 按名称构建节点实例（空端口列表）；未注册返回 `RegistryError::UnknownNode`。
    pub fn build(&self, name: &str) -> Result<Box<dyn Node>, Error> {
        match self.entries.get(name) {
            Some(entry) => entry.build(),
            None => Err(RegistryError::UnknownNode {
                name: name.to_string(),
            }
            .into()),
        }
    }

    /// 按名称与原始端口值构建节点实例；未注册返回 `RegistryError::UnknownNode`。
    pub fn build_with_ports(
        &self,
        name: &str,
        ports: &[PortValueDef],
    ) -> Result<Box<dyn Node>, Error> {
        match self.entries.get(name) {
            Some(entry) => entry.build_with_ports(ports),
            None => Err(RegistryError::UnknownNode {
                name: name.to_string(),
            }
            .into()),
        }
    }
}

struct SimpleLeafNode<F> {
    kind: NodeKind,
    tick: Arc<F>,
}

impl<F> Node for SimpleLeafNode<F>
where
    F: Fn(&mut dyn NodeContext) -> Result<Status, crate::api::NodeError> + Send + Sync + 'static,
{
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, crate::api::NodeError> {
        (self.tick)(ctx)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), crate::api::NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        self.kind
    }
}

struct SimpleDecoratorNode<F> {
    tick: Arc<F>,
}

impl<F> Node for SimpleDecoratorNode<F>
where
    F: Fn(Status, &mut dyn NodeContext) -> Result<Status, crate::api::NodeError>
        + Send
        + Sync
        + 'static,
{
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, crate::api::NodeError> {
        let child_status: Status = ctx.tick_child(0)?.into();
        (self.tick)(child_status, ctx)
    }

    fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), crate::api::NodeError> {
        ctx.halt_child(0)
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Decorator
    }
}

/// 闭包简易节点可访问的端口视图（读取输入端口、写入输出端口）。
#[derive(Debug, Clone, Copy)]
pub struct SimplePorts<'a> {
    manifest: NodeManifestInfo,
    ports: &'a [PortValueDef],
}

impl<'a> SimplePorts<'a> {
    pub fn manifest(&self) -> NodeManifestInfo {
        self.manifest
    }

    /// 原始端口文本（未解析指针/字面量）。
    pub fn raw(&self, name: &str) -> Option<&'a str> {
        self.ports
            .iter()
            .find(|port| port.port == name)
            .map(|port| port.value.as_str())
    }

    fn input_parts<T>(&self, name: &str) -> Result<(String, Option<T>), Error>
    where
        T: PortValue + Clone,
    {
        let port = self.manifest.port(name).ok_or_else(|| {
            Error::from(PortError::UnknownPort {
                port: name.to_string(),
            })
        })?;
        if !matches!(port.direction, PortDirection::Input | PortDirection::InOut) {
            return Err(Error::from(PortError::WrongDirection {
                port: name.to_string(),
                expected: PortDirection::Input,
            }));
        }
        if port.type_id != TypeId::of::<T>() {
            return Err(Error::from(PortError::TypeMismatch {
                port: name.to_string(),
                expected: port.type_name(),
            }));
        }
        let mut key_name = name.to_string();
        let mut default = match port.default_value {
            Some(raw) => Some(parse_port_literal::<T>(port, raw)?),
            None => None,
        };
        if let Some(raw) = self.raw(name) {
            if let Some(pointer) = resolve_port_pointer(raw, name) {
                key_name = pointer.to_string();
            } else {
                default = Some(parse_port_literal::<T>(port, raw)?);
            }
        }
        Ok((key_name, default))
    }

    /// 读取输入端口（与宏生成 `Input<T>::get` 相同规则：指针→黑板，字面量/默认→缺省值）。
    pub fn get<T>(&self, ctx: &dyn NodeContext, name: &str) -> Result<T, Error>
    where
        T: PortValue + Clone,
    {
        let (key_name, default) = self.input_parts::<T>(name)?;
        if let Some(value) = ctx.blackboard().get(&Key::<T>::new(key_name.clone()))? {
            return Ok(value);
        }
        default.ok_or_else(|| Error::from(PortError::MissingValue { port: key_name }))
    }

    /// 读取可选输入端口；缺省且有默认/指针值时返回对应值，必填缺失返回 `MissingRequired`。
    pub fn get_optional<T>(&self, ctx: &dyn NodeContext, name: &str) -> Result<Option<T>, Error>
    where
        T: PortValue + Clone,
    {
        let port = self.manifest.port(name).ok_or_else(|| {
            Error::from(PortError::UnknownPort {
                port: name.to_string(),
            })
        })?;
        let (key_name, default) = self.input_parts::<T>(name)?;
        if let Some(value) = ctx.blackboard().get(&Key::<T>::new(key_name))? {
            return Ok(Some(value));
        }
        if let Some(default) = default {
            return Ok(Some(default));
        }
        if port.required {
            return Err(Error::from(PortError::MissingRequired {
                port: name.to_string(),
            }));
        }
        Ok(None)
    }

    /// 写入输出端口（必须为 `{key}` / `=` 指针），并发出 `BlackboardChanged` 事件。
    pub fn set<T>(&self, ctx: &mut dyn NodeContext, name: &str, value: T) -> Result<(), Error>
    where
        T: PortValue + Clone,
    {
        let port = self.manifest.port(name).ok_or_else(|| {
            Error::from(PortError::UnknownPort {
                port: name.to_string(),
            })
        })?;
        if !matches!(port.direction, PortDirection::Output | PortDirection::InOut) {
            return Err(Error::from(PortError::WrongDirection {
                port: name.to_string(),
                expected: PortDirection::Output,
            }));
        }
        if port.type_id != TypeId::of::<T>() {
            return Err(Error::from(PortError::TypeMismatch {
                port: name.to_string(),
                expected: port.type_name(),
            }));
        }
        let raw = self.raw(name).ok_or_else(|| {
            Error::from(PortError::MissingRequired {
                port: name.to_string(),
            })
        })?;
        let key_name = resolve_port_pointer(raw, name).ok_or_else(|| {
            Error::from(PortError::LiteralNotAllowed {
                port: name.to_string(),
            })
        })?;
        ctx.blackboard_mut()
            .set(&Key::<T>::new(key_name.to_string()), value.clone())?;
        ctx.notify(ObserverEvent::BlackboardChanged(BlackboardChange::written(
            key_name,
            ValueView::new(value),
        )));
        Ok(())
    }
}

struct SimpleLeafNodeWithPorts<F> {
    kind: NodeKind,
    tick: Arc<F>,
    manifest: NodeManifestInfo,
    ports: Vec<PortValueDef>,
}

impl<F> Node for SimpleLeafNodeWithPorts<F>
where
    F: for<'a> Fn(&mut dyn NodeContext, SimplePorts<'a>) -> Result<Status, crate::api::NodeError>
        + Send
        + Sync
        + 'static,
{
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, crate::api::NodeError> {
        let ports = SimplePorts {
            manifest: self.manifest,
            ports: &self.ports,
        };
        (self.tick)(ctx, ports)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), crate::api::NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        self.kind
    }
}

struct SimpleDecoratorNodeWithPorts<F> {
    tick: Arc<F>,
    manifest: NodeManifestInfo,
    ports: Vec<PortValueDef>,
}

impl<F> Node for SimpleDecoratorNodeWithPorts<F>
where
    F: for<'a> Fn(
            Status,
            &mut dyn NodeContext,
            SimplePorts<'a>,
        ) -> Result<Status, crate::api::NodeError>
        + Send
        + Sync
        + 'static,
{
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, crate::api::NodeError> {
        let child_status: Status = ctx.tick_child(0)?.into();
        let ports = SimplePorts {
            manifest: self.manifest,
            ports: &self.ports,
        };
        (self.tick)(child_status, ctx, ports)
    }

    fn halt(&mut self, ctx: &mut dyn NodeContext) -> Result<(), crate::api::NodeError> {
        ctx.halt_child(0)
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Decorator
    }
}
