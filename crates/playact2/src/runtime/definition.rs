//! `TreeDefinition` → `NodeBuilder` / `Tree` 的实例化桥接（由 `Factory` 按 manifest 驱动）。

use crate::api::{Error, Factory, LoaderError, NodeDef, NodeDefKind, TreeDefinition};
use crate::runtime::builder::{NodeBuilder, TreeBuilder};
use crate::runtime::tree::Tree;

impl Factory {
    /// 递归把格式无关的节点定义实例化为 `NodeBuilder`。
    ///
    /// `SubTreeRef` 需要子树仓库支持，当前返回 `Error::Loader`。
    pub fn build_definition(&self, def: &NodeDef) -> Result<NodeBuilder, Error> {
        match &def.kind {
            NodeDefKind::Node { registration_name } => {
                let node_instance = self.build_with_ports(registration_name, &def.ports)?;
                let name = def
                    .instance_name
                    .clone()
                    .unwrap_or_else(|| registration_name.clone());
                let mut builder = NodeBuilder::from_boxed(node_instance, name);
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
