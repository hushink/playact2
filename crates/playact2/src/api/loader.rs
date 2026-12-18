//! Format-agnostic tree definition IR and loader abstraction.

use crate::api::error::LoaderError;
use crate::api::registry::Factory;

/// Multi-tree document: main tree definition + list of subtree definitions that can be registered with `Factory`.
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

    /// Registers all subtree definitions with `Factory` (equivalent to calling `register_tree_definition` for each).
    pub fn register_subtrees(&self, factory: &mut Factory) -> Result<(), LoaderError> {
        for subtree in &self.subtrees {
            factory.register_tree_definition(subtree.clone())?;
        }
        Ok(())
    }
}

/// Behavior tree definition (format-agnostic).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeDefinition {
    pub id: String,
    pub root: NodeDef,
    /// Optional `TreeNodesModel` metadata (node/port declarations used by tools such as Groot2).
    pub models: Vec<NodeModel>,
    /// Raw attribute fields from `<MetadataFields>` in `<TreeNodesModel>` (grouped by model ID, order preserved).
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

/// Node model `<MetadataFields>` metadata: attributes of each `<Metadata>` element are stored flattened in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelMetadata {
    pub model_id: String,
    pub fields: Vec<(String, String)>,
}

/// `TreeNodesModel` node category (corresponds to XML element tags).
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

/// Model port direction (corresponds to XML element tags).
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

/// Port declaration in a model.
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

/// Node declaration in a model.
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

/// Node definition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeDef {
    pub kind: NodeDefKind,
    pub instance_name: Option<String>,
    pub ports: Vec<PortValueDef>,
    pub children: Vec<NodeDef>,
}

impl NodeDef {
    /// Creates a node definition from a registration name.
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

    /// Creates a subtree reference node definition.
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

/// Kind of node definition: a regular node or a subtree reference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NodeDefKind {
    Node { registration_name: String },
    SubTreeRef { tree_id: String },
}

/// Port name -> raw string value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortValueDef {
    pub port: String,
    pub value: String,
}

/// External format loader: external source -> [`TreeDefinition`].
pub trait TreeLoader {
    type Source: ?Sized;

    fn load(&self, source: &Self::Source) -> Result<TreeDefinition, LoaderError>;
}

/// Precondition script attribute kinds (ordered by upstream evaluation order).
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
    /// All kinds (canonical order: `_failureIf`, `_successIf`, `_skipIf`, `_while`, `_onlyIf`, `_onStart`).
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

/// Postcondition script attribute kinds (ordered by upstream execution order).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PostconditionKind {
    OnSuccess,
    OnFailure,
    OnHalted,
    Post,
}

impl PostconditionKind {
    /// All kinds (canonical order: `_onSuccess`, `_onFailure`, `_onHalted`, `_post`).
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

/// Whether the name is a reserved precondition/postcondition script attribute.
pub fn is_condition_attribute(name: &str) -> bool {
    PreconditionKind::from_attribute_name(name).is_some()
        || PostconditionKind::from_attribute_name(name).is_some()
}
