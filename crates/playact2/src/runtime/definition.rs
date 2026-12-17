//! `TreeDefinition` → `NodeBuilder` / `Tree` 的实例化桥接（由 `Factory` 按 manifest 驱动）。

use std::collections::HashMap;

use crate::api::{
    Error, Factory, LoaderError, NodeDef, NodeDefKind, NodeModelKind, PortValueDef,
    PostconditionKind, PreconditionKind, TreeDefinition, is_condition_attribute,
};
use crate::runtime::builder::{NodeBuilder, TreeBuilder};
use crate::runtime::tree::Tree;

impl Factory {
    /// 递归把格式无关的节点定义实例化为 `NodeBuilder`。
    ///
    /// - 端口列表中以下划线开头的保留条件属性（`_failureIf`、`_onSuccess` 等）会被剥离并按
    ///   规范顺序编译为 Guard/Hook（需要先通过 [`Factory::set_condition_compiler`] 注入编译器）。
    /// - `SubTreeRef` 按 `tree_id` 在已注册的子树定义（[`Factory::register_tree_definition`]）中查找，
    ///   展开为 `SubTree` 包装节点 + 子树根；检测递归引用；端口重映射默认拒绝，启用
    ///   [`Factory::set_runtime_subtree_remapping`] 后支持。
    pub fn build_definition(&self, def: &NodeDef) -> Result<NodeBuilder, Error> {
        self.build_definition_inner(def, &mut Vec::new(), &HashMap::new())
    }

    fn build_definition_inner(
        &self,
        def: &NodeDef,
        stack: &mut Vec<String>,
        remap: &HashMap<String, String>,
    ) -> Result<NodeBuilder, Error> {
        match &def.kind {
            NodeDefKind::Node { registration_name } => {
                let mut regular_ports = Vec::with_capacity(def.ports.len());
                let mut preconditions = Vec::new();
                let mut postconditions = Vec::new();
                for port in &def.ports {
                    if let Some(kind) = PreconditionKind::from_attribute_name(&port.port) {
                        preconditions.push((kind, port.value.clone()));
                    } else if let Some(kind) = PostconditionKind::from_attribute_name(&port.port) {
                        postconditions.push((kind, port.value.clone()));
                    } else {
                        regular_ports.push(PortValueDef {
                            port: port.port.clone(),
                            value: substitute_port(&port.value, remap),
                        });
                    }
                }

                let node_instance = self.build_with_ports(registration_name, &regular_ports)?;
                let name = def
                    .instance_name
                    .clone()
                    .unwrap_or_else(|| registration_name.clone());
                let mut builder = NodeBuilder::from_boxed(node_instance, name);

                if !preconditions.is_empty() || !postconditions.is_empty() {
                    let compiler = self.condition_compiler.as_ref().ok_or_else(|| {
                        LoaderError::new(format!(
                            "node '{registration_name}' defines script condition attributes but \
                             no condition compiler is configured; use \
                             Factory::set_condition_compiler"
                        ))
                    })?;
                    for kind in PreconditionKind::ALL {
                        for (actual, script) in &preconditions {
                            if *actual == kind {
                                builder = builder
                                    .with_guard(compiler.compile_precondition(kind, script)?);
                            }
                        }
                    }
                    for kind in PostconditionKind::ALL {
                        for (actual, script) in &postconditions {
                            if *actual == kind {
                                builder = builder
                                    .with_hook(compiler.compile_postcondition(kind, script)?);
                            }
                        }
                    }
                }

                for child in &def.children {
                    builder = builder.child(self.build_definition_inner(child, stack, remap)?);
                }
                Ok(builder)
            }
            NodeDefKind::SubTreeRef { tree_id } => {
                if stack.iter().any(|id| id == tree_id) {
                    let mut chain = stack.clone();
                    chain.push(tree_id.clone());
                    return Err(LoaderError::new(format!(
                        "recursive subtree reference detected: {}",
                        chain.join(" -> ")
                    ))
                    .into());
                }
                if !def.ports.is_empty() && !self.runtime_subtree_remapping {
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
                    .map(|port| (port.port.clone(), substitute_port(&port.value, remap)))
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
                                inner_remap.insert(
                                    model_port.name.clone(),
                                    substitute_port(default, remap),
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
                stack.push(tree_id.clone());
                let child_builder = self.build_definition_inner(&subtree.root, stack, &inner_remap);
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
                    instance_name: Some(
                        def.instance_name.clone().unwrap_or_else(|| tree_id.clone()),
                    ),
                    ports: wrapper_ports,
                    children: Vec::new(),
                };
                let wrapper_builder =
                    self.build_definition_inner(&wrapper_def, stack, &HashMap::new())?;
                Ok(wrapper_builder.child(child_builder))
            }
        }
    }

    /// 把 `TreeDefinition` 实例化为可运行的 `Tree`（使用默认 Clock/Executor/无 Observer）。
    pub fn instantiate_tree(&self, def: &TreeDefinition) -> Result<Tree, Error> {
        let root = self.build_definition(&def.root)?;
        TreeBuilder::new().build(root)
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
