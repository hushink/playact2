//! Instantiation bridge from `TreeDefinition` to `NodeBuilder` / `Tree` (driven by `Factory` via manifests).

use std::collections::HashMap;

use crate::api::{
    Error, Factory, LoaderError, NodeDef, NodeDefKind, NodeKind, NodeModelKind, PortValueDef,
    PostconditionKind, PreconditionKind, TreeDefinition, is_condition_attribute,
    rewrite_script_keys,
};
use crate::runtime::builder::{NodeBuilder, TreeBuilder};
use crate::runtime::tree::Tree;

const MAX_RUNTIME_DEFINITION_DEPTH: usize = 256;
const MAX_RUNTIME_EXPANDED_NODES: usize = 100_000;

impl Factory {
    /// Recursively instantiates a format-agnostic node definition into a `NodeBuilder`.
    ///
    /// - Reserved condition attributes in the port list whose names start with an underscore (`_failureIf`, `_onSuccess`, etc.) are stripped and
    ///   compiled as guards/hooks in canonical order (requires a compiler injected via [`Factory::set_condition_compiler`]).
    /// - `SubTreeRef` is looked up by `tree_id` among registered subtree definitions ([`Factory::register_tree_definition`]),
    ///   expanded into a `SubTree` wrapper node plus the subtree root; recursive references are detected; port remapping is rejected by default
    ///   and supported after enabling [`Factory::set_runtime_subtree_remapping`].
    /// - Nodes matching a [`Factory::add_node_substitution`] / [`Factory::add_node_type_substitution`] rule
    ///   are replaced (see the respective method docs).
    pub fn build_definition(&self, def: &NodeDef) -> Result<NodeBuilder, Error> {
        let mut budget = MAX_RUNTIME_EXPANDED_NODES;
        self.build_definition_inner(def, &mut Vec::new(), &HashMap::new(), "", 0, &mut budget)
    }

    fn build_definition_inner(
        &self,
        def: &NodeDef,
        stack: &mut Vec<String>,
        remap: &HashMap<String, String>,
        path_prefix: &str,
        depth: usize,
        budget: &mut usize,
    ) -> Result<NodeBuilder, Error> {
        if depth > MAX_RUNTIME_DEFINITION_DEPTH {
            return Err(LoaderError::new(format!(
                "runtime definition depth exceeds maximum {MAX_RUNTIME_DEFINITION_DEPTH}"
            ))
            .into());
        }
        if *budget == 0 {
            return Err(LoaderError::new(format!(
                "runtime subtree expansion node limit exceeded (maximum {MAX_RUNTIME_EXPANDED_NODES})"
            ))
            .into());
        }
        *budget -= 1;
        match &def.kind {
            NodeDefKind::Node { registration_name } => {
                let (mut regular_ports, preconditions, postconditions) =
                    split_ports(&def.ports, remap);
                let script_ports = script_port_names(registration_name);
                if !script_ports.is_empty() && !remap.is_empty() {
                    for port in &mut regular_ports {
                        if script_ports.contains(&port.port.as_str()) {
                            port.value = rewrite_script_keys(&port.value, remap);
                        }
                    }
                }
                let name = def
                    .instance_name
                    .clone()
                    .unwrap_or_else(|| registration_name.clone());
                let node_path = join_path(path_prefix, &name);

                if let Some(substitution) = self.find_substitution(
                    registration_name,
                    def.instance_name.as_deref(),
                    &node_path,
                ) {
                    let original_kind = self
                        .manifest(registration_name)
                        .map(|manifest| manifest.kind)
                        .ok_or_else(|| {
                            LoaderError::new(format!("unknown node '{registration_name}'"))
                        })?;
                    let replacement =
                        self.build_substituted_node(substitution, def, &regular_ports, &node_path)?;
                    let replacement_kind = replacement.kind();
                    if replacement_kind != original_kind
                        && !matches!(replacement_kind, NodeKind::Action | NodeKind::Condition)
                    {
                        return Err(LoaderError::new(format!(
                            "substitution of node '{name}' of kind {original_kind:?} with \
                             {replacement_kind:?} is not allowed: a substitution may keep the \
                             same kind or replace the node with an Action/Condition leaf"
                        ))
                        .into());
                    }
                    let mut builder = NodeBuilder::from_boxed(replacement, name);
                    if !matches!(replacement_kind, NodeKind::Action | NodeKind::Condition) {
                        for child in &def.children {
                            builder = builder.child(self.build_definition_inner(
                                child,
                                stack,
                                remap,
                                &node_path,
                                depth + 1,
                                budget,
                            )?);
                        }
                    }
                    return self.apply_definition_conditions(
                        registration_name,
                        &preconditions,
                        &postconditions,
                        builder,
                    );
                }

                let node_instance = self.build_with_ports(registration_name, &regular_ports)?;
                let mut builder = NodeBuilder::from_boxed(node_instance, name);
                builder.registration_name = Some(registration_name.clone());
                builder.ports = def.ports.clone();
                builder = self.apply_definition_conditions(
                    registration_name,
                    &preconditions,
                    &postconditions,
                    builder,
                )?;
                for child in &def.children {
                    builder = builder.child(self.build_definition_inner(
                        child,
                        stack,
                        remap,
                        &node_path,
                        depth + 1,
                        budget,
                    )?);
                }
                Ok(builder)
            }
            NodeDefKind::SubTreeRef { tree_id } => {
                let wrapper_name = def.instance_name.clone().unwrap_or_else(|| tree_id.clone());
                let node_path = join_path(path_prefix, &wrapper_name);
                if let Some(substitution) =
                    self.find_substitution("SubTree", Some(&wrapper_name), &node_path)
                {
                    let (regular_ports, preconditions, postconditions) =
                        split_ports(&def.ports, remap);
                    let replacement =
                        self.build_substituted_node(substitution, def, &regular_ports, &node_path)?;
                    let replacement_kind = replacement.kind();
                    if !matches!(replacement_kind, NodeKind::Action | NodeKind::Condition) {
                        return Err(LoaderError::new(format!(
                            "substitution of SubTree '{wrapper_name}' with {replacement_kind:?} \
                             is not allowed: only Action/Condition leaf replacements are supported \
                             for SubTreeRef"
                        ))
                        .into());
                    }
                    let builder = NodeBuilder::from_boxed(replacement, wrapper_name);
                    return self.apply_definition_conditions(
                        "SubTree",
                        &preconditions,
                        &postconditions,
                        builder,
                    );
                }

                if stack.iter().any(|id| id == tree_id) {
                    let mut chain = stack.clone();
                    chain.push(tree_id.clone());
                    return Err(LoaderError::new(format!(
                        "recursive subtree reference detected: {}",
                        chain.join(" -> ")
                    ))
                    .into());
                }
                if def
                    .ports
                    .iter()
                    .any(|port| !is_condition_attribute(&port.port))
                    && !self.runtime_subtree_remapping
                {
                    return Err(LoaderError::new(format!(
                        "SubTreeRef '{tree_id}' with port remapping is not supported at instantiation; \
                         expand/remap it in the loader or enable Factory::set_runtime_subtree_remapping"
                    ))
                    .into());
                }
                let Some(subtree) = self.tree_definitions.get(tree_id) else {
                    return Err(LoaderError::new(format!(
                        "unknown subtree '{tree_id}'; register it with \
                         Factory::register_tree_definition"
                    ))
                    .into());
                };

                let mut inner_remap: HashMap<String, String> = def
                    .ports
                    .iter()
                    .filter(|port| !is_condition_attribute(&port.port))
                    .map(|port| {
                        let value = normalize_self_pointer(&port.port, &port.value);
                        (port.port.clone(), substitute_port(&value, remap))
                    })
                    .collect();
                if (self.runtime_subtree_remapping || self.strict_subtree_ports)
                    && let Some(model) = subtree
                        .models
                        .iter()
                        .find(|model| model.kind == NodeModelKind::SubTree && model.id == *tree_id)
                {
                    for model_port in &model.ports {
                        if inner_remap.contains_key(&model_port.name) {
                            continue;
                        }
                        if let Some(default) = &model_port.default_value {
                            if self.runtime_subtree_remapping {
                                let value = normalize_self_pointer(&model_port.name, default);
                                inner_remap.insert(
                                    model_port.name.clone(),
                                    substitute_port(&value, remap),
                                );
                            }
                        } else if self.strict_subtree_ports {
                            return Err(LoaderError::new(format!(
                                "subtree '{tree_id}' is missing mandatory port '{}' declared in <TreeNodesModel>",
                                model_port.name
                            ))
                            .into());
                        }
                    }
                }
                if stack.len() >= 64 {
                    return Err(LoaderError::new(
                        "runtime subtree expansion depth exceeds maximum 64",
                    )
                    .into());
                }
                stack.push(tree_id.clone());
                let child_builder = self.build_definition_inner(
                    &subtree.root,
                    stack,
                    &inner_remap,
                    &node_path,
                    depth + 1,
                    budget,
                );
                stack.pop();
                let child_builder = child_builder?;

                let mut wrapper_ports = vec![PortValueDef {
                    port: "ID".to_string(),
                    value: tree_id.clone(),
                }];
                wrapper_ports.extend(
                    def.ports
                        .iter()
                        .filter(|port| is_condition_attribute(&port.port))
                        .cloned(),
                );
                let wrapper_def = NodeDef {
                    kind: NodeDefKind::Node {
                        registration_name: "SubTree".to_string(),
                    },
                    instance_name: Some(wrapper_name),
                    ports: wrapper_ports,
                    children: Vec::new(),
                };
                let wrapper_builder = self.build_definition_inner(
                    &wrapper_def,
                    stack,
                    &HashMap::new(),
                    path_prefix,
                    depth + 1,
                    budget,
                )?;
                Ok(wrapper_builder.child(child_builder))
            }
        }
    }

    fn apply_definition_conditions(
        &self,
        registration_name: &str,
        preconditions: &[(PreconditionKind, String)],
        postconditions: &[(PostconditionKind, String)],
        mut builder: NodeBuilder,
    ) -> Result<NodeBuilder, Error> {
        if preconditions.is_empty() && postconditions.is_empty() {
            return Ok(builder);
        }
        let compiler = self.condition_compiler.as_ref().ok_or_else(|| {
            LoaderError::new(format!(
                "node '{registration_name}' defines script condition attributes but \
                 no condition compiler is configured; use \
                 Factory::set_condition_compiler"
            ))
        })?;
        for kind in PreconditionKind::ALL {
            for (actual, script) in preconditions {
                if *actual == kind {
                    builder = builder.with_guard(compiler.compile_precondition(kind, script)?);
                }
            }
        }
        for kind in PostconditionKind::ALL {
            for (actual, script) in postconditions {
                if *actual == kind {
                    builder = builder.with_hook(compiler.compile_postcondition(kind, script)?);
                }
            }
        }
        Ok(builder)
    }

    /// Instantiates a `TreeDefinition` into a runnable `Tree` (using the default Clock/Executor and no Observer).
    pub fn instantiate_tree(&self, def: &TreeDefinition) -> Result<Tree, Error> {
        self.instantiate_tree_with(def, |builder| builder)
    }

    /// Instantiates after customizing the `TreeBuilder` with a configuration callback (injecting Clock/Executor/Observer/Blackboard).
    pub fn instantiate_tree_with<F>(
        &self,
        def: &TreeDefinition,
        configure: F,
    ) -> Result<Tree, Error>
    where
        F: FnOnce(TreeBuilder) -> TreeBuilder,
    {
        let root = self.build_definition(&def.root)?;
        let mut tree = configure(TreeBuilder::new()).build(root)?;
        tree.tree_id = Some(def.id.clone());
        Ok(tree)
    }
}

type SplitPorts = (
    Vec<PortValueDef>,
    Vec<(PreconditionKind, String)>,
    Vec<(PostconditionKind, String)>,
);

fn split_ports(ports: &[PortValueDef], remap: &HashMap<String, String>) -> SplitPorts {
    let mut regular_ports = Vec::with_capacity(ports.len());
    let mut preconditions = Vec::new();
    let mut postconditions = Vec::new();
    for port in ports {
        if let Some(kind) = PreconditionKind::from_attribute_name(&port.port) {
            preconditions.push((kind, rewrite_script_keys(&port.value, remap)));
        } else if let Some(kind) = PostconditionKind::from_attribute_name(&port.port) {
            postconditions.push((kind, rewrite_script_keys(&port.value, remap)));
        } else {
            let value = normalize_self_pointer(&port.port, &port.value);
            regular_ports.push(PortValueDef {
                port: port.port.clone(),
                value: substitute_port(&value, remap),
            });
        }
    }
    (regular_ports, preconditions, postconditions)
}

pub(crate) fn script_port_names(registration_name: &str) -> &'static [&'static str] {
    match registration_name {
        "Script" | "ScriptCondition" => &["code"],
        "Precondition" => &["if"],
        _ => &[],
    }
}

fn join_path(prefix: &str, name: &str) -> String {
    if prefix.is_empty() {
        name.to_string()
    } else {
        format!("{prefix}/{name}")
    }
}

fn normalize_self_pointer(port_name: &str, value: &str) -> String {
    let trimmed = value.trim();
    if trimmed == "=" || trimmed == "{=}" {
        format!("{{{port_name}}}")
    } else {
        value.to_string()
    }
}

fn substitute_port(value: &str, remap: &HashMap<String, String>) -> String {
    if remap.is_empty() {
        return value.to_string();
    }
    let trimmed = value.trim();
    if trimmed.len() >= 3 && trimmed.starts_with('{') && trimmed.ends_with('}') {
        let inner = &trimmed[1..trimmed.len() - 1];
        if inner != "="
            && let Some(mapped) = remap.get(inner)
        {
            return mapped.clone();
        }
    }
    value.to_string()
}
