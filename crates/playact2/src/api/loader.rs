//! 格式无关的树定义 IR 与加载器抽象。

use crate::api::error::LoaderError;
use crate::api::registry::Factory;

/// 多树文档：主树定义 + 可注册到 `Factory` 的子树定义列表。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeDocument {
    pub main: TreeDefinition,
    pub subtrees: Vec<TreeDefinition>,
}

impl TreeDocument {
    pub fn new(main: TreeDefinition) -> Self {
        Self {
            main,
            subtrees: Vec::new(),
        }
    }

    pub fn with_subtree(mut self, def: TreeDefinition) -> Self {
        self.subtrees.push(def);
        self
    }

    /// 把全部子树定义注册到 `Factory`（等价于逐个调用 `register_tree_definition`）。
    pub fn register_subtrees(&self, factory: &mut Factory) -> Result<(), LoaderError> {
        for subtree in &self.subtrees {
            factory.register_tree_definition(subtree.clone())?;
        }
        Ok(())
    }
}

/// 行为树定义（格式无关）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeDefinition {
    pub id: String,
    pub root: NodeDef,
    /// 可选的 `TreeNodesModel` 元数据（Groot2 等工具使用的节点/端口声明）。
    pub models: Vec<NodeModel>,
    /// `<TreeNodesModel>` 中 `<MetadataFields>` 的原始属性字段（按模型 ID 归属，保序）。
    pub model_metadata: Vec<ModelMetadata>,
}

impl TreeDefinition {
    pub fn new(id: impl Into<String>, root: NodeDef) -> Self {
        Self {
            id: id.into(),
            root,
            models: Vec::new(),
            model_metadata: Vec::new(),
        }
    }

    pub fn with_models(mut self, models: Vec<NodeModel>) -> Self {
        self.models = models;
        self
    }

    pub fn with_model(mut self, model: NodeModel) -> Self {
        self.models.push(model);
        self
    }

    pub fn with_model_metadata(mut self, metadata: Vec<ModelMetadata>) -> Self {
        self.model_metadata = metadata;
        self
    }

    pub fn with_metadata(
        mut self,
        model_id: impl Into<String>,
        fields: Vec<(String, String)>,
    ) -> Self {
        self.model_metadata.push(ModelMetadata {
            model_id: model_id.into(),
            fields,
        });
        self
    }
}

/// 节点模型的 `<MetadataFields>` 元数据：每个 `<Metadata>` 元素的属性扁平保序保存。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelMetadata {
    pub model_id: String,
    pub fields: Vec<(String, String)>,
}

/// `TreeNodesModel` 节点类别（对应 XML 元素标签）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NodeModelKind {
    Action,
    Condition,
    Control,
    Decorator,
    SubTree,
}

impl NodeModelKind {
    pub const fn element_name(self) -> &'static str {
        match self {
            Self::Action => "Action",
            Self::Condition => "Condition",
            Self::Control => "Control",
            Self::Decorator => "Decorator",
            Self::SubTree => "SubTree",
        }
    }

    pub fn from_element_name(name: &str) -> Option<Self> {
        match name {
            "Action" => Some(Self::Action),
            "Condition" => Some(Self::Condition),
            "Control" => Some(Self::Control),
            "Decorator" => Some(Self::Decorator),
            "SubTree" => Some(Self::SubTree),
            _ => None,
        }
    }
}

/// 模型端口方向（对应 XML 元素标签）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PortModelDirection {
    Input,
    Output,
    InOut,
}

impl PortModelDirection {
    pub const fn element_name(self) -> &'static str {
        match self {
            Self::Input => "input_port",
            Self::Output => "output_port",
            Self::InOut => "inout_port",
        }
    }

    pub fn from_element_name(name: &str) -> Option<Self> {
        match name {
            "input_port" => Some(Self::Input),
            "output_port" => Some(Self::Output),
            "inout_port" => Some(Self::InOut),
            _ => None,
        }
    }
}

/// 模型中的端口声明。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortModel {
    pub direction: PortModelDirection,
    pub name: String,
    pub type_name: Option<String>,
    pub default_value: Option<String>,
    pub description: Option<String>,
}

impl PortModel {
    pub fn new(direction: PortModelDirection, name: impl Into<String>) -> Self {
        Self {
            direction,
            name: name.into(),
            type_name: None,
            default_value: None,
            description: None,
        }
    }

    pub fn with_type(mut self, type_name: impl Into<String>) -> Self {
        self.type_name = Some(type_name.into());
        self
    }

    pub fn with_default(mut self, default_value: impl Into<String>) -> Self {
        self.default_value = Some(default_value.into());
        self
    }

    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }
}

/// 模型中的节点声明。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeModel {
    pub kind: NodeModelKind,
    pub id: String,
    pub description: Option<String>,
    pub ports: Vec<PortModel>,
}

impl NodeModel {
    pub fn new(kind: NodeModelKind, id: impl Into<String>) -> Self {
        Self {
            kind,
            id: id.into(),
            description: None,
            ports: Vec::new(),
        }
    }

    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn with_port(mut self, port: PortModel) -> Self {
        self.ports.push(port);
        self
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

/// 前置条件脚本属性种类（按上游求值顺序排列）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PreconditionKind {
    FailureIf,
    SuccessIf,
    SkipIf,
    While,
    OnlyIf,
    OnStart,
}

impl PreconditionKind {
    /// 全部种类（规范顺序：`_failureIf`, `_successIf`, `_skipIf`, `_while`, `_onlyIf`, `_onStart`）。
    pub const ALL: [Self; 6] = [
        Self::FailureIf,
        Self::SuccessIf,
        Self::SkipIf,
        Self::While,
        Self::OnlyIf,
        Self::OnStart,
    ];

    pub const fn attribute_name(self) -> &'static str {
        match self {
            Self::FailureIf => "_failureIf",
            Self::SuccessIf => "_successIf",
            Self::SkipIf => "_skipIf",
            Self::While => "_while",
            Self::OnlyIf => "_onlyIf",
            Self::OnStart => "_onStart",
        }
    }

    pub fn from_attribute_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.attribute_name() == name)
    }
}

/// 后置条件脚本属性种类（按上游执行顺序排列）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PostconditionKind {
    OnSuccess,
    OnFailure,
    OnHalted,
    Post,
}

impl PostconditionKind {
    /// 全部种类（规范顺序：`_onSuccess`, `_onFailure`, `_onHalted`, `_post`）。
    pub const ALL: [Self; 4] = [Self::OnSuccess, Self::OnFailure, Self::OnHalted, Self::Post];

    pub const fn attribute_name(self) -> &'static str {
        match self {
            Self::OnSuccess => "_onSuccess",
            Self::OnFailure => "_onFailure",
            Self::OnHalted => "_onHalted",
            Self::Post => "_post",
        }
    }

    pub fn from_attribute_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.attribute_name() == name)
    }
}

/// 是否为保留的前置/后置条件脚本属性名。
pub fn is_condition_attribute(name: &str) -> bool {
    PreconditionKind::from_attribute_name(name).is_some()
        || PostconditionKind::from_attribute_name(name).is_some()
}
