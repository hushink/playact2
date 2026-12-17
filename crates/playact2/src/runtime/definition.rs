//! `TreeDefinition` → `NodeBuilder` / `Tree` 的实例化桥接（由 `Factory` 按 manifest 驱动）。

use crate::api::{
    Error, Factory, LoaderError, NodeDef, NodeDefKind, PostconditionKind, PreconditionKind,
    TreeDefinition,
};
use crate::runtime::builder::{NodeBuilder, TreeBuilder};
use crate::runtime::tree::Tree;

impl Factory {
    /// 递归把格式无关的节点定义实例化为 `NodeBuilder`。
    ///
    /// 端口列表中以下划线开头的保留条件属性（`_failureIf`、`_onSuccess` 等）会被剥离并按
    /// 规范顺序编译为 Guard/Hook（需要先通过 [`Factory::set_condition_compiler`] 注入编译器）。
    /// `SubTreeRef` 需要子树仓库支持，当前返回 `Error::Loader`。
    pub fn build_definition(&self, def: &NodeDef) -> Result<NodeBuilder, Error> {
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
                        regular_ports.push(port.clone());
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
                    builder = builder.child(self.build_definition(child)?);
                }
                Ok(builder)
            }
            NodeDefKind::SubTreeRef { tree_id } => Err(LoaderError::new(format!(
                "subtree reference '{tree_id}' is not supported yet; \
                 define subtrees as Rust template functions or inline the nodes"
            ))
            .into()),
        }
    }

    /// 把 `TreeDefinition` 实例化为可运行的 `Tree`（使用默认 Clock/Executor/无 Observer）。
    pub fn instantiate_tree(&self, def: &TreeDefinition) -> Result<Tree, Error> {
        let root = self.build_definition(&def.root)?;
        TreeBuilder::new().build(root)
    }
}
