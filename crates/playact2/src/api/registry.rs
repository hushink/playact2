//! Node registry: static manifest + build functions (default construction and port-aware construction).

use std::any::TypeId;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::sync::{Arc, RwLock};

use crate::api::config::{
    FromPortValues, parse_port_literal, resolve_port_pointer, validate_ports,
};
use crate::api::enums::EnumTable;
use crate::api::error::{Error, LoaderError, PortError, RegistryError};
use crate::api::guard::ConditionCompiler;
use crate::api::key::Key;
use crate::api::loader::{
    ModelMetadata, NodeDef, NodeModel, NodeModelKind, PortModel, PortModelDirection, PortValueDef,
    TreeDefinition,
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

/// Registration options.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RegisterOptions {
    /// Whether to allow replacing a registration with the same name (default false: duplicate names error).
    pub allow_replace: bool,
}

/// Registered node entry.
#[derive(Clone)]
pub struct NodeRegistration {
    manifest: NodeManifestInfo,
    build: BuildFn,
    ports_build: PortsBuildFn,
}

impl NodeRegistration {
    /// Static manifest data.
    pub fn manifest(&self) -> NodeManifestInfo {
        self.manifest
    }

    /// Creates a node with the default build function (equivalent to an empty port list).
    pub fn build(&self) -> Result<Box<dyn Node>, Error> {
        (self.build)()
    }

    /// Constructs a node from raw port values.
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

/// Node registry.
#[derive(Default)]
pub struct Factory {
    entries: HashMap<String, NodeRegistration>,
    pub(crate) builtin_names: HashSet<String>,
    pub(crate) condition_compiler: Option<Arc<dyn ConditionCompiler>>,
    pub(crate) enum_table: Arc<RwLock<Option<Arc<dyn EnumTable>>>>,
    pub(crate) tree_definitions: HashMap<String, TreeDefinition>,
    pub(crate) runtime_subtree_remapping: bool,
    pub(crate) strict_subtree_ports: bool,
    substitutions: Vec<NodeSubstitution>,
    model_metadata: BTreeMap<String, Vec<(String, String)>>,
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

    /// Sets the precondition/postcondition script compiler (used to instantiate NodeDefs with reserved attributes such as `_failureIf`).
    pub fn set_condition_compiler(&mut self, compiler: Arc<dyn ConditionCompiler>) {
        self.condition_compiler = Some(compiler);
    }

    /// Sets (or replaces) the enum constant table consulted by nodes such as `Switch2`..`Switch6`.
    pub fn set_enum_table<T>(&mut self, table: Arc<T>)
    where
        T: EnumTable + 'static,
    {
        *self
            .enum_table
            .write()
            .unwrap_or_else(|err| err.into_inner()) = Some(table);
    }

    /// Registers a subtree definition; `NodeDefKind::SubTreeRef { tree_id }` is looked up by `def.id` during instantiation.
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

    /// Looks up a registered subtree definition.
    pub fn tree_definition(&self, id: &str) -> Option<&TreeDefinition> {
        self.tree_definitions.get(id)
    }

    /// Returns all registered subtree definition IDs sorted by ID.
    pub fn tree_definition_ids(&self) -> Vec<&str> {
        let mut ids: Vec<&str> = self.tree_definitions.keys().map(String::as_str).collect();
        ids.sort_unstable();
        ids
    }

    /// Removes a registered subtree definition; returns whether it existed and was removed.
    pub fn unregister_tree_definition(&mut self, id: &str) -> bool {
        self.tree_definitions.remove(id).is_some()
    }

    /// Enables/disables runtime `SubTreeRef` port remapping (default false: instantiating a `SubTreeRef`
    /// with ports errors).
    ///
    /// When enabled, regular ports on a `SubTreeRef` act as remappings for `{port}` pointers inside the
    /// subtree (a `{name}` value maps to a pointer, anything else is a literal); nested subtree remappings
    /// compose layer by layer. Bare keys in script condition attributes and script nodes are rewritten
    /// through the same remapping (see `rewrite_script_keys`).
    pub fn set_runtime_subtree_remapping(&mut self, enabled: bool) {
        self.runtime_subtree_remapping = enabled;
    }

    /// Enables/disables runtime required-port validation for `SubTree` models (default false).
    ///
    /// When enabled, if a referenced subtree definition declares ports for `SubTree` in its
    /// `TreeNodesModel` that have no `default` and are not explicitly remapped, instantiation returns
    /// `LoaderError`; ports with a `default` participate in remapping with their default value when
    /// runtime remapping is enabled.
    pub fn set_strict_subtree_ports(&mut self, enabled: bool) {
        self.strict_subtree_ports = enabled;
    }

    /// Adds a node substitution rule (the first matching rule in insertion order wins): `filter` matches
    /// the node instance name, registration name (ID), or full path with `*`/`?` wildcards.
    ///
    /// On a match, `build(original NodeDef, full path)` constructs the replacement node; the replacement
    /// node must have the same `NodeKind` as the original node, or be an `Action`/`Condition` leaf node
    /// (in which case the original node's children are not built).
    pub fn add_node_substitution<F>(&mut self, filter: impl Into<String>, build: F)
    where
        F: Fn(&NodeDef, &str) -> Result<Box<dyn Node>, Error> + Send + Sync + 'static,
    {
        self.substitutions.push(NodeSubstitution {
            filter: filter.into(),
            action: SubstitutionAction::Builder(Arc::new(build)),
        });
    }

    /// Adds a node type substitution rule: on a match, builds with another registered node type (original ports are filtered by the target manifest).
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

    /// Clears all node substitution rules.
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
                || crate::api::wildcard_match(&substitution.filter, path)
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

    /// Registers `T`: the name and port metadata come from `T::MANIFEST`, and instances are created via `T::default()`.
    pub fn register<T>(&mut self) -> Result<(), RegistryError>
    where
        T: Node + NodeManifest + Default,
    {
        self.register_with::<T>(RegisterOptions::default())
    }

    /// Registers `T` with options (can explicitly replace an entry with the same name).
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

    /// Registers with a custom build function; the name is taken from `manifest.name`.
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

    /// Registers with a custom build function and the given options.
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

    /// Registers a node type constructible from raw port values (usually used with `#[derive(BTNode)]`).
    pub fn register_ports<T>(&mut self) -> Result<(), RegistryError>
    where
        T: Node + NodeManifest + FromPortValues + 'static,
    {
        self.register_ports_with::<T>(RegisterOptions::default())
    }

    /// Registers a node type constructible from raw port values, with options.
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

    /// Registers `T` under a custom registration name (the port manifest keeps `T::MANIFEST`'s declarations; only the registration name is replaced).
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

    /// Registers with a port-aware build function; the name is taken from `manifest.name`.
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

    /// Registers with a port-aware build function and the given options.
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

    /// Registers a portless Action node from a closure (corresponds to upstream `registerSimpleAction`).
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

    /// Registers a portless Condition node from a closure (corresponds to upstream `registerSimpleCondition`).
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

    /// Registers a Decorator node from a closure (corresponds to upstream `registerSimpleDecorator`):
    /// the closure receives the child's tick result and returns the decorator node's status.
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

    /// Registers an Action node with ports from a closure; the closure reads input ports and writes output ports via [`SimplePorts`].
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

    /// Registers a Condition node with ports from a closure.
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

    /// Registers a Decorator node with ports from a closure; the closure receives the child status and [`SimplePorts`].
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

    fn insert(
        &mut self,
        manifest: NodeManifestInfo,
        build: BuildFn,
        ports_build: PortsBuildFn,
        options: RegisterOptions,
    ) -> Result<(), RegistryError> {
        let name = manifest.name;
        if let Err(message) = crate::api::validation::validate_model_name(name) {
            return Err(RegistryError::InvalidName {
                name: name.to_string(),
                message,
            });
        }
        for port in manifest.ports {
            // `SubTree` uses an internal `ID` port for its wrapper node definition.
            if name == "SubTree" && port.name == "ID" {
                continue;
            }
            if let Err(message) = crate::api::validation::validate_allowed_port_name(port.name) {
                return Err(RegistryError::InvalidName {
                    name: port.name.to_string(),
                    message,
                });
            }
        }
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

    /// Looks up a node manifest.
    pub fn manifest(&self, name: &str) -> Option<NodeManifestInfo> {
        self.entries.get(name).map(|entry| entry.manifest)
    }

    /// Attaches (or replaces) custom metadata fields for a registered node model; they are emitted
    /// as `<MetadataFields>` in `TreeNodesModel` output.
    pub fn add_metadata_to_manifest(
        &mut self,
        node_id: impl Into<String>,
        metadata: Vec<(String, String)>,
    ) {
        self.model_metadata.insert(node_id.into(), metadata);
    }

    /// Returns metadata attached to currently registered node models, sorted by model ID.
    pub fn model_metadata(&self) -> Vec<ModelMetadata> {
        self.model_metadata
            .iter()
            .filter(|(id, fields)| self.entries.contains_key(*id) && !fields.is_empty())
            .map(|(id, fields)| ModelMetadata {
                model_id: id.clone(),
                fields: fields.clone(),
            })
            .collect()
    }

    /// Generates `TreeNodesModel` node models from the static manifests of all registered nodes (sorted by registration name).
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

    /// Whether the name is registered.
    pub fn contains(&self, name: &str) -> bool {
        self.entries.contains_key(name)
    }

    /// Returns all registered node names sorted by name.
    pub fn registered_names(&self) -> Vec<&str> {
        let mut names: Vec<&str> = self.entries.keys().map(String::as_str).collect();
        names.sort_unstable();
        names
    }

    /// Returns names registered by [`Factory::register_builtins`] that are still registered, sorted.
    pub fn builtin_names(&self) -> Vec<&str> {
        let mut names: Vec<&str> = self
            .builtin_names
            .iter()
            .filter(|name| self.entries.contains_key(*name))
            .map(String::as_str)
            .collect();
        names.sort_unstable();
        names
    }

    /// Removes a registered node; returns whether it existed and was removed.
    pub fn unregister(&mut self, name: &str) -> bool {
        self.entries.remove(name).is_some()
    }

    /// Builds a node instance by name (empty port list); returns `RegistryError::UnknownNode` if not registered.
    pub fn build(&self, name: &str) -> Result<Box<dyn Node>, Error> {
        match self.entries.get(name) {
            Some(entry) => entry.build(),
            None => Err(RegistryError::UnknownNode {
                name: name.to_string(),
            }
            .into()),
        }
    }

    /// Builds a node instance by name and raw port values; returns `RegistryError::UnknownNode` if not registered.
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

/// Port view accessible to closure-based simple nodes (reads input ports and writes output ports).
#[derive(Debug, Clone, Copy)]
pub struct SimplePorts<'a> {
    manifest: NodeManifestInfo,
    ports: &'a [PortValueDef],
}

impl<'a> SimplePorts<'a> {
    pub fn manifest(&self) -> NodeManifestInfo {
        self.manifest
    }

    /// Raw port text (pointers/literals not resolved).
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

    fn read_blackboard<T>(&self, ctx: &dyn NodeContext, key_name: &str) -> Result<Option<T>, Error>
    where
        T: PortValue + Clone,
    {
        let key = Key::<T>::new(key_name.to_string());
        match ctx.blackboard().get(&key) {
            Ok(value) => Ok(value),
            Err(err) => {
                let Some(converted) = ctx.blackboard().get_view(key_name).and_then(|view| {
                    crate::api::port::convert_string_view::<T>(
                        view,
                        Some(crate::api::port::parse_port_text::<T>),
                    )
                }) else {
                    return Err(err.into());
                };
                converted.map(Some).map_err(|message| {
                    Error::from(PortError::ParseFailed {
                        port: key_name.to_string(),
                        message,
                    })
                })
            }
        }
    }

    /// Reads an input port (same rules as macro-generated `Input<T>::get`: pointer -> blackboard, literal/default -> default value).
    pub fn get<T>(&self, ctx: &dyn NodeContext, name: &str) -> Result<T, Error>
    where
        T: PortValue + Clone,
    {
        let (key_name, default) = self.input_parts::<T>(name)?;
        if let Some(value) = self.read_blackboard::<T>(ctx, &key_name)? {
            return Ok(value);
        }
        default.ok_or_else(|| Error::from(PortError::MissingValue { port: key_name }))
    }

    /// Reads an optional input port; returns the corresponding value when absent but a default/pointer value exists, or `MissingRequired` when a required port is missing.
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
        if let Some(value) = self.read_blackboard::<T>(ctx, &key_name)? {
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

    /// Writes an output port (must be a `{key}` / `=` pointer) and emits a `BlackboardChanged` event.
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
