//! 格式无关的树定义 IR 与加载器抽象。

use crate::api::error::LoaderError;

/// 行为树定义（格式无关）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeDefinition {
    pub id: String,
    pub root: NodeDef,
}

impl TreeDefinition {
    pub fn new(id: impl Into<String>, root: NodeDef) -> Self {
        Self {
            id: id.into(),
            root,
        }
    }
}

/// 节点定义。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeDef {
    pub kind: NodeDefKind,
    pub instance_name: Option<String>,
    pub ports: Vec<PortValueDef>,
    pub children: Vec<NodeDef>,
}

impl NodeDef {
    /// 以注册名创建节点定义。
    pub fn new(registration_name: impl Into<String>) -> Self {
        Self {
            kind: NodeDefKind::Node {
                registration_name: registration_name.into(),
            },
            instance_name: None,
            ports: Vec::new(),
            children: Vec::new(),
        }
    }

    /// 创建子树引用节点定义。
    pub fn subtree_ref(tree_id: impl Into<String>) -> Self {
        Self {
            kind: NodeDefKind::SubTreeRef {
                tree_id: tree_id.into(),
            },
            instance_name: None,
            ports: Vec::new(),
            children: Vec::new(),
        }
    }

    pub fn with_instance_name(mut self, name: impl Into<String>) -> Self {
        self.instance_name = Some(name.into());
        self
    }

    pub fn with_port(mut self, port: impl Into<String>, value: impl Into<String>) -> Self {
        self.ports.push(PortValueDef {
            port: port.into(),
            value: value.into(),
        });
        self
    }

    pub fn with_child(mut self, child: NodeDef) -> Self {
        self.children.push(child);
        self
    }
}

/// 节点定义的种类：普通节点或子树引用。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NodeDefKind {
    Node { registration_name: String },
    SubTreeRef { tree_id: String },
}

/// 端口名 → 原始字符串值。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortValueDef {
    pub port: String,
    pub value: String,
}

/// 外部格式加载器：外部源 → [`TreeDefinition`]。
pub trait TreeLoader {
    type Source: ?Sized;

    fn load(&self, source: &Self::Source) -> Result<TreeDefinition, LoaderError>;
}
