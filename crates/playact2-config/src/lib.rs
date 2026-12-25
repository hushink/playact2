//! JSON / YAML / TOML / RON tree-definition loader and writer for playact2.
//!
//! Unified config structure (same fields across formats):
//! ```json
//! {
//!   "id": "Main",
//!   "root": {
//!     "type": "Sequence",
//!     "name": "root",
//!     "ports": { "foo": "bar" },
//!     "children": [ { "type": "AlwaysSuccess" } ]
//!   }
//! }
//! ```
//! - `type` maps to `NodeDefKind::Node { registration_name }`; `subtree` maps to
//!   `NodeDefKind::SubTreeRef { tree_id }` (exactly one of the two must be present).
//! - `name` is optional (`NodeDef::instance_name`); `ports` is a string-to-string map (order preserved);
//!   `children` is optional.
//! - Port values must be strings; reserved attributes (`_failureIf`, etc.) are simply written to `ports` as ordinary port keys.
//! - Inject a [`ConfigValidator`] via [`ConfigLoader::with_validator`] to validate raw text before parsing.

use std::collections::HashSet;
use std::fmt;
use std::fs;
use std::path::Path;
use std::sync::Arc;

pub use playact2::TreeDocument;
use playact2::{
    LoaderError, ModelMetadata, NodeDef, NodeDefKind, NodeModel, NodeModelKind, PortModel,
    PortModelDirection, PortValueDef, TreeDefinition, TreeLoader, is_condition_attribute,
    validate_allowed_port_name, validate_instance_name, validate_model_name, validate_port_name,
};
use serde::de::{Error as DeError, MapAccess, Visitor};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

mod blackboard_json;
mod blackboard_json_compat;
#[cfg(feature = "schema")]
mod schema;
pub use blackboard_json::{
    BlackboardJsonCodec, export_blackboard_json, export_tree_json, import_blackboard_json,
    import_tree_json,
};
pub use blackboard_json_compat::{
    export_blackboard_json_compat, export_tree_json_compat, import_blackboard_json_compat,
    import_tree_json_compat,
};
#[cfg(feature = "schema")]
pub use schema::{
    blackboard_json_schema, tree_config_schema, write_blackboard_json_schema,
    write_tree_config_schema,
};

/// Supported config file formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigFormat {
    Json,
    Yaml,
    Toml,
    Ron,
}

impl ConfigFormat {
    /// Infers the format from a lowercase extension (`json` / `yaml` / `yml` / `toml` / `ron`).
    pub fn from_extension(extension: &str) -> Option<Self> {
        match extension.to_ascii_lowercase().as_str() {
            "json" => Some(Self::Json),
            "yaml" | "yml" => Some(Self::Yaml),
            "toml" => Some(Self::Toml),
            "ron" => Some(Self::Ron),
            _ => None,
        }
    }

    fn from_path(path: &Path) -> Result<Self, LoaderError> {
        path.extension()
            .and_then(|ext| ext.to_str())
            .and_then(Self::from_extension)
            .ok_or_else(|| {
                LoaderError::new(format!(
                    "cannot infer config format from extension of '{}'",
                    path.display()
                ))
            })
    }

    fn label(self) -> &'static str {
        match self {
            Self::Json => "JSON",
            Self::Yaml => "YAML",
            Self::Toml => "TOML",
            Self::Ron => "RON",
        }
    }

    fn parse_error(self, error: impl fmt::Display) -> LoaderError {
        LoaderError::new(format!("{} parse error: {error}", self.label()))
    }

    fn render_error(self, error: impl fmt::Display) -> LoaderError {
        LoaderError::new(format!("{} serialization error: {error}", self.label()))
    }
}

/// A `port -> value` map that preserves port order.
#[derive(Debug, Default, PartialEq, Eq)]
struct PortMap(Vec<(String, String)>);

impl PortMap {
    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl Serialize for PortMap {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for (key, value) in &self.0 {
            map.serialize_entry(key, value)?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for PortMap {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct PortMapVisitor;

        impl<'de> Visitor<'de> for PortMapVisitor {
            type Value = PortMap;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a map of port names to string values")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut entries = Vec::new();
                let mut seen = HashSet::new();
                while let Some((key, value)) = map.next_entry::<String, String>()? {
                    if !seen.insert(key.clone()) {
                        return Err(A::Error::custom(format!("duplicate key '{key}'")));
                    }
                    entries.push((key, value));
                }
                Ok(PortMap(entries))
            }
        }

        deserializer.deserialize_map(PortMapVisitor)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ModelKindConfig {
    Action,
    Condition,
    Control,
    Decorator,
    #[serde(rename = "subtree")]
    SubTree,
}

impl From<NodeModelKind> for ModelKindConfig {
    fn from(kind: NodeModelKind) -> Self {
        match kind {
            NodeModelKind::Action => Self::Action,
            NodeModelKind::Condition => Self::Condition,
            NodeModelKind::Control => Self::Control,
            NodeModelKind::Decorator => Self::Decorator,
            NodeModelKind::SubTree => Self::SubTree,
        }
    }
}

impl From<ModelKindConfig> for NodeModelKind {
    fn from(kind: ModelKindConfig) -> Self {
        match kind {
            ModelKindConfig::Action => Self::Action,
            ModelKindConfig::Condition => Self::Condition,
            ModelKindConfig::Control => Self::Control,
            ModelKindConfig::Decorator => Self::Decorator,
            ModelKindConfig::SubTree => Self::SubTree,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum PortDirectionConfig {
    Input,
    Output,
    #[serde(rename = "inout")]
    InOut,
}

impl From<PortModelDirection> for PortDirectionConfig {
    fn from(direction: PortModelDirection) -> Self {
        match direction {
            PortModelDirection::Input => Self::Input,
            PortModelDirection::Output => Self::Output,
            PortModelDirection::InOut => Self::InOut,
        }
    }
}

impl From<PortDirectionConfig> for PortModelDirection {
    fn from(direction: PortDirectionConfig) -> Self {
        match direction {
            PortDirectionConfig::Input => Self::Input,
            PortDirectionConfig::Output => Self::Output,
            PortDirectionConfig::InOut => Self::InOut,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ModelPortConfig {
    direction: PortDirectionConfig,
    name: String,
    #[serde(rename = "type", default, skip_serializing_if = "String::is_empty")]
    type_name: String,
    #[serde(rename = "default", default, skip_serializing_if = "Option::is_none")]
    default_value: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    description: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ModelConfig {
    kind: ModelKindConfig,
    id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    description: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    ports: Vec<ModelPortConfig>,
    #[serde(default, skip_serializing_if = "PortMap::is_empty")]
    metadata: PortMap,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TreeConfig {
    id: String,
    root: NodeConfig,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    subtrees: Vec<TreeConfig>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    models: Vec<ModelConfig>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct NodeConfig {
    #[serde(rename = "type", default, skip_serializing_if = "String::is_empty")]
    node_type: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    subtree: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    name: String,
    #[serde(default, skip_serializing_if = "PortMap::is_empty")]
    ports: PortMap,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    children: Vec<NodeConfig>,
}

fn port_values(ports: PortMap) -> Vec<PortValueDef> {
    ports
        .0
        .into_iter()
        .map(|(port, value)| PortValueDef { port, value })
        .collect()
}

const MAX_CONFIG_BYTES: usize = 16 * 1024 * 1024;
const MAX_TREE_DEPTH: usize = 256;

fn validate_node_ports(
    ports: &[PortValueDef],
    path: &str,
    strict: bool,
) -> Result<(), LoaderError> {
    let mut seen = HashSet::new();
    for port in ports {
        let name = &port.port;
        if name.is_empty() {
            return Err(LoaderError::new(format!(
                "node at {path}: port name must not be empty"
            )));
        }
        if !seen.insert(name.as_str()) {
            return Err(LoaderError::new(format!(
                "node at {path}: duplicate port name '{name}'"
            )));
        }
        if matches!(name.as_str(), "name" | "xmlns")
            || (name.starts_with('_') && !is_condition_attribute(name) && name != "_autoremap")
        {
            return Err(LoaderError::new(format!(
                "node at {path}: reserved port name '{name}'"
            )));
        }
        if strict && !is_condition_attribute(name) && name != "_autoremap" {
            validate_allowed_port_name(name)
                .map_err(|message| LoaderError::new(format!("node at {path}: {message}")))?;
        }
    }
    Ok(())
}

fn node_to_def(
    node: NodeConfig,
    path: &str,
    depth: usize,
    strict: bool,
) -> Result<NodeDef, LoaderError> {
    if depth > MAX_TREE_DEPTH {
        return Err(LoaderError::new(format!(
            "node at {path}: nesting depth exceeds maximum {MAX_TREE_DEPTH}"
        )));
    }
    if strict {
        validate_instance_name(&node.name)
            .map_err(|message| LoaderError::new(format!("node at {path}: {message}")))?;
    }
    match (node.node_type.is_empty(), node.subtree.is_empty()) {
        (false, true) => {
            if strict {
                validate_model_name(&node.node_type)
                    .map_err(|message| LoaderError::new(format!("node at {path}: {message}")))?;
            }
            let mut def = NodeDef::new(node.node_type);
            def.instance_name = (!node.name.is_empty()).then_some(node.name);
            def.ports = port_values(node.ports);
            validate_node_ports(&def.ports, path, strict)?;
            for (index, child) in node.children.into_iter().enumerate() {
                def.children.push(node_to_def(
                    child,
                    &format!("{path}.children[{index}]"),
                    depth + 1,
                    strict,
                )?);
            }
            Ok(def)
        }
        (true, false) => {
            if !node.children.is_empty() {
                return Err(LoaderError::new(format!(
                    "node at {path}: subtree '{}' must not have children",
                    node.subtree
                )));
            }
            if strict {
                validate_model_name(&node.subtree)
                    .map_err(|message| LoaderError::new(format!("node at {path}: {message}")))?;
            }
            let mut def = NodeDef::subtree_ref(node.subtree);
            def.instance_name = (!node.name.is_empty()).then_some(node.name);
            def.ports = port_values(node.ports);
            validate_node_ports(&def.ports, path, strict)?;
            Ok(def)
        }
        (false, false) => Err(LoaderError::new(format!(
            "node at {path}: define either 'type' or 'subtree', not both"
        ))),
        (true, true) => Err(LoaderError::new(format!(
            "node at {path}: node must define 'type' or 'subtree'"
        ))),
    }
}

fn def_to_node(
    def: &NodeDef,
    path: &str,
    depth: usize,
    strict: bool,
) -> Result<NodeConfig, LoaderError> {
    if depth > MAX_TREE_DEPTH {
        return Err(LoaderError::new(format!(
            "node at {path}: nesting depth exceeds maximum {MAX_TREE_DEPTH}"
        )));
    }
    if strict && let Some(name) = &def.instance_name {
        validate_instance_name(name)
            .map_err(|message| LoaderError::new(format!("node at {path}: {message}")))?;
    }
    validate_node_ports(&def.ports, path, strict)?;
    let ports = PortMap(
        def.ports
            .iter()
            .map(|port| (port.port.clone(), port.value.clone()))
            .collect(),
    );
    let name = def.instance_name.clone().unwrap_or_default();
    match &def.kind {
        NodeDefKind::Node { registration_name } => {
            if registration_name.is_empty() {
                return Err(LoaderError::new(format!(
                    "node at {path}: node type must not be empty"
                )));
            }
            if strict {
                validate_model_name(registration_name)
                    .map_err(|message| LoaderError::new(format!("node at {path}: {message}")))?;
            }
            let mut children = Vec::with_capacity(def.children.len());
            for (index, child) in def.children.iter().enumerate() {
                children.push(def_to_node(
                    child,
                    &format!("{path}.children[{index}]"),
                    depth + 1,
                    strict,
                )?);
            }
            Ok(NodeConfig {
                node_type: registration_name.clone(),
                subtree: String::new(),
                name,
                ports,
                children,
            })
        }
        NodeDefKind::SubTreeRef { tree_id } => {
            if tree_id.is_empty() {
                return Err(LoaderError::new(format!(
                    "node at {path}: subtree id must not be empty"
                )));
            }
            if strict {
                validate_model_name(tree_id)
                    .map_err(|message| LoaderError::new(format!("node at {path}: {message}")))?;
            }
            if !def.children.is_empty() {
                return Err(LoaderError::new(format!(
                    "node at {path}: subtree reference '{tree_id}' must not have children"
                )));
            }
            Ok(NodeConfig {
                node_type: String::new(),
                subtree: tree_id.clone(),
                name,
                ports,
                children: Vec::new(),
            })
        }
    }
}

fn parse_config(format: ConfigFormat, text: &str) -> Result<TreeConfig, LoaderError> {
    if format == ConfigFormat::Yaml {
        validate_yaml_strings(text)?;
    }
    match format {
        ConfigFormat::Json => serde_json::from_str(text).map_err(|err| format.parse_error(err)),
        ConfigFormat::Yaml => serde_yaml_ng::from_str(text).map_err(|err| format.parse_error(err)),
        ConfigFormat::Toml => toml::from_str(text).map_err(|err| format.parse_error(err)),
        ConfigFormat::Ron => ron::from_str(text).map_err(|err| format.parse_error(err)),
    }
}

fn yaml_expect_string(value: &serde_yaml_ng::Value, path: &str) -> Result<(), LoaderError> {
    if matches!(value, serde_yaml_ng::Value::String(_)) {
        Ok(())
    } else {
        Err(LoaderError::new(format!(
            "YAML parse error: {path} must be a string"
        )))
    }
}

fn yaml_check_string_map(map: &serde_yaml_ng::Mapping, path: &str) -> Result<(), LoaderError> {
    for (key, value) in map {
        if !matches!(key, serde_yaml_ng::Value::String(_)) {
            return Err(LoaderError::new(format!(
                "YAML parse error: {path} keys must be strings"
            )));
        }
        yaml_expect_string(value, path)?;
    }
    Ok(())
}

fn yaml_check_tree(value: &serde_yaml_ng::Value, path: &str) -> Result<(), LoaderError> {
    let map = value
        .as_mapping()
        .ok_or_else(|| LoaderError::new(format!("YAML parse error: {path} must be a mapping")))?;
    for (key, field) in map {
        let Some(key) = key.as_str() else { continue };
        match key {
            "id" => yaml_expect_string(field, &format!("{path}.id"))?,
            "root" => yaml_check_node(field, &format!("{path}.root"))?,
            "subtrees" => {
                let seq = field.as_sequence().ok_or_else(|| {
                    LoaderError::new(format!(
                        "YAML parse error: {path}.subtrees must be a sequence"
                    ))
                })?;
                for (index, item) in seq.iter().enumerate() {
                    yaml_check_tree(item, &format!("{path}.subtrees[{index}]"))?;
                }
            }
            "models" => {
                let seq = field.as_sequence().ok_or_else(|| {
                    LoaderError::new(format!(
                        "YAML parse error: {path}.models must be a sequence"
                    ))
                })?;
                for (index, item) in seq.iter().enumerate() {
                    yaml_check_model(item, &format!("{path}.models[{index}]"))?;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn yaml_check_node(value: &serde_yaml_ng::Value, path: &str) -> Result<(), LoaderError> {
    let map = value
        .as_mapping()
        .ok_or_else(|| LoaderError::new(format!("YAML parse error: {path} must be a mapping")))?;
    for (key, field) in map {
        let Some(key) = key.as_str() else { continue };
        match key {
            "type" | "subtree" | "name" => yaml_expect_string(field, &format!("{path}.{key}"))?,
            "ports" => {
                let ports = field.as_mapping().ok_or_else(|| {
                    LoaderError::new(format!("YAML parse error: {path}.ports must be a mapping"))
                })?;
                yaml_check_string_map(ports, &format!("{path}.ports"))?;
            }
            "children" => {
                let seq = field.as_sequence().ok_or_else(|| {
                    LoaderError::new(format!(
                        "YAML parse error: {path}.children must be a sequence"
                    ))
                })?;
                for (index, item) in seq.iter().enumerate() {
                    yaml_check_node(item, &format!("{path}.children[{index}]"))?;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn yaml_check_model(value: &serde_yaml_ng::Value, path: &str) -> Result<(), LoaderError> {
    let map = value
        .as_mapping()
        .ok_or_else(|| LoaderError::new(format!("YAML parse error: {path} must be a mapping")))?;
    for (key, field) in map {
        let Some(key) = key.as_str() else { continue };
        match key {
            "kind" | "id" | "description" => yaml_expect_string(field, &format!("{path}.{key}"))?,
            "metadata" => {
                let metadata = field.as_mapping().ok_or_else(|| {
                    LoaderError::new(format!(
                        "YAML parse error: {path}.metadata must be a mapping"
                    ))
                })?;
                yaml_check_string_map(metadata, &format!("{path}.metadata"))?;
            }
            "ports" => {
                let seq = field.as_sequence().ok_or_else(|| {
                    LoaderError::new(format!("YAML parse error: {path}.ports must be a sequence"))
                })?;
                for (index, item) in seq.iter().enumerate() {
                    let port_path = format!("{path}.ports[{index}]");
                    let port_map = item.as_mapping().ok_or_else(|| {
                        LoaderError::new(format!("YAML parse error: {port_path} must be a mapping"))
                    })?;
                    for (field_name, port_field) in port_map {
                        let Some(field_name) = field_name.as_str() else {
                            continue;
                        };
                        if matches!(
                            field_name,
                            "direction" | "name" | "type" | "default" | "description"
                        ) {
                            yaml_expect_string(port_field, &format!("{port_path}.{field_name}"))?;
                        }
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn validate_yaml_strings(text: &str) -> Result<(), LoaderError> {
    let value: serde_yaml_ng::Value =
        serde_yaml_ng::from_str(text).map_err(|err| ConfigFormat::Yaml.parse_error(err))?;
    yaml_check_tree(&value, "root")
}

fn models_to_core(
    models: Vec<ModelConfig>,
    path: &str,
    strict: bool,
) -> Result<(Vec<NodeModel>, Vec<ModelMetadata>), LoaderError> {
    let mut seen_models = HashSet::new();
    let mut out = Vec::with_capacity(models.len());
    let mut metadata_out = Vec::new();
    for (index, model) in models.into_iter().enumerate() {
        let ModelConfig {
            kind,
            id,
            description,
            ports: port_configs,
            metadata,
        } = model;
        let model_path = format!("{path}.models[{index}]");
        if id.is_empty() {
            return Err(LoaderError::new(format!(
                "{model_path}: model id must not be empty"
            )));
        }
        if strict {
            validate_model_name(&id)
                .map_err(|message| LoaderError::new(format!("{model_path}: {message}")))?;
        }
        if !seen_models.insert(id.clone()) {
            return Err(LoaderError::new(format!(
                "{model_path}: duplicate model ID '{id}'"
            )));
        }
        let mut seen_ports = HashSet::new();
        let mut ports = Vec::with_capacity(port_configs.len());
        for (port_index, port) in port_configs.into_iter().enumerate() {
            let port_path = format!("{model_path}.ports[{port_index}]");
            if port.name.is_empty() {
                return Err(LoaderError::new(format!(
                    "{port_path}: port name must not be empty"
                )));
            }
            if strict {
                validate_port_name(&port.name)
                    .map_err(|message| LoaderError::new(format!("{port_path}: {message}")))?;
            }
            if !seen_ports.insert(port.name.clone()) {
                return Err(LoaderError::new(format!(
                    "{port_path}: duplicate port name '{}'",
                    port.name
                )));
            }
            ports.push(PortModel {
                direction: port.direction.into(),
                name: port.name,
                type_name: (!port.type_name.is_empty()).then_some(port.type_name),
                default_value: port.default_value,
                description: (!port.description.is_empty()).then_some(port.description),
            });
        }
        if !metadata.0.is_empty() {
            metadata_out.push(ModelMetadata {
                model_id: id.clone(),
                fields: metadata.0,
            });
        }
        out.push(NodeModel {
            kind: kind.into(),
            id,
            description: (!description.is_empty()).then_some(description),
            ports,
        });
    }
    Ok((out, metadata_out))
}

fn models_to_config(
    models: &[NodeModel],
    model_metadata: &[ModelMetadata],
    path: &str,
    strict: bool,
) -> Result<Vec<ModelConfig>, LoaderError> {
    let mut seen_models = HashSet::new();
    let mut out = Vec::with_capacity(models.len());
    for (index, model) in models.iter().enumerate() {
        let model_path = format!("{path}.models[{index}]");
        if model.id.is_empty() {
            return Err(LoaderError::new(format!(
                "{model_path}: model id must not be empty"
            )));
        }
        if strict {
            validate_model_name(&model.id)
                .map_err(|message| LoaderError::new(format!("{model_path}: {message}")))?;
        }
        if !seen_models.insert(model.id.clone()) {
            return Err(LoaderError::new(format!(
                "{model_path}: duplicate model ID '{}'",
                model.id
            )));
        }
        let mut seen_ports = HashSet::new();
        let mut ports = Vec::with_capacity(model.ports.len());
        for (port_index, port) in model.ports.iter().enumerate() {
            let port_path = format!("{model_path}.ports[{port_index}]");
            if port.name.is_empty() {
                return Err(LoaderError::new(format!(
                    "{port_path}: port name must not be empty"
                )));
            }
            if strict {
                validate_port_name(&port.name)
                    .map_err(|message| LoaderError::new(format!("{port_path}: {message}")))?;
            }
            if !seen_ports.insert(port.name.clone()) {
                return Err(LoaderError::new(format!(
                    "{port_path}: duplicate port name '{}'",
                    port.name
                )));
            }
            ports.push(ModelPortConfig {
                direction: port.direction.into(),
                name: port.name.clone(),
                type_name: port.type_name.clone().unwrap_or_default(),
                default_value: port.default_value.clone(),
                description: port.description.clone().unwrap_or_default(),
            });
        }
        let mut seen_keys = HashSet::new();
        let mut metadata_fields = Vec::new();
        for entry in model_metadata
            .iter()
            .filter(|entry| entry.model_id == model.id)
        {
            for (key, value) in &entry.fields {
                if !seen_keys.insert(key.clone()) {
                    return Err(LoaderError::new(format!(
                        "{model_path}: duplicate metadata key '{key}'"
                    )));
                }
                metadata_fields.push((key.clone(), value.clone()));
            }
        }
        out.push(ModelConfig {
            kind: model.kind.into(),
            id: model.id.clone(),
            description: model.description.clone().unwrap_or_default(),
            ports,
            metadata: PortMap(metadata_fields),
        });
    }
    for entry in model_metadata {
        if !seen_models.contains(&entry.model_id) {
            return Err(LoaderError::new(format!(
                "{path}: metadata references unknown model '{}'",
                entry.model_id
            )));
        }
    }
    Ok(out)
}

fn single_tree(
    config: TreeConfig,
    path: &str,
    strict: bool,
) -> Result<TreeDefinition, LoaderError> {
    let TreeConfig {
        id,
        root,
        subtrees,
        models,
    } = config;
    if !subtrees.is_empty() {
        return Err(LoaderError::new(format!(
            "{path}: nested subtrees are not supported; list all subtrees at the top level"
        )));
    }
    if id.is_empty() {
        return Err(LoaderError::new(format!(
            "{path}: tree id must not be empty"
        )));
    }
    if strict {
        validate_model_name(&id)
            .map_err(|message| LoaderError::new(format!("{path}: {message}")))?;
    }
    let root = node_to_def(root, &format!("{path}.root"), 1, strict)?;
    let (models, model_metadata) = models_to_core(models, path, strict)?;
    Ok(TreeDefinition::new(id, root)
        .with_models(models)
        .with_model_metadata(model_metadata))
}

fn config_to_document(config: TreeConfig, strict: bool) -> Result<TreeDocument, LoaderError> {
    let TreeConfig {
        id: main_id,
        root,
        subtrees: subtree_configs,
        models,
    } = config;
    if main_id.is_empty() {
        return Err(LoaderError::new("root: tree id must not be empty"));
    }
    if strict {
        validate_model_name(&main_id)
            .map_err(|message| LoaderError::new(format!("root: {message}")))?;
    }
    let root = node_to_def(root, "root", 1, strict)?;
    let (models, model_metadata) = models_to_core(models, "root", strict)?;
    let main = TreeDefinition::new(main_id.clone(), root)
        .with_models(models)
        .with_model_metadata(model_metadata);
    let mut ids = HashSet::from([main_id]);
    let mut subtrees = Vec::with_capacity(subtree_configs.len());
    for (index, subtree_config) in subtree_configs.into_iter().enumerate() {
        if !ids.insert(subtree_config.id.clone()) {
            return Err(LoaderError::new(format!(
                "duplicate tree ID '{}' in config document",
                subtree_config.id
            )));
        }
        subtrees.push(single_tree(
            subtree_config,
            &format!("subtrees[{index}]"),
            strict,
        )?);
    }
    Ok(TreeDocument { main, subtrees })
}

fn def_to_tree_config(
    def: &TreeDefinition,
    subtrees: Vec<TreeConfig>,
    strict: bool,
) -> Result<TreeConfig, LoaderError> {
    if def.id.is_empty() {
        return Err(LoaderError::new("cannot serialize tree with an empty id"));
    }
    if strict {
        validate_model_name(&def.id)
            .map_err(|message| LoaderError::new(format!("tree '{}': {message}", def.id)))?;
    }
    Ok(TreeConfig {
        id: def.id.clone(),
        root: def_to_node(&def.root, "root", 1, strict)?,
        subtrees,
        models: models_to_config(&def.models, &def.model_metadata, "root", strict)?,
    })
}

fn render_config(format: ConfigFormat, config: &TreeConfig) -> Result<String, LoaderError> {
    match format {
        ConfigFormat::Json => {
            serde_json::to_string_pretty(config).map_err(|err| format.render_error(err))
        }
        ConfigFormat::Yaml => {
            serde_yaml_ng::to_string(config).map_err(|err| format.render_error(err))
        }
        ConfigFormat::Toml => toml::to_string(config).map_err(|err| format.render_error(err)),
        ConfigFormat::Ron => ron::ser::to_string_pretty(config, ron::ser::PrettyConfig::default())
            .map_err(|err| format.render_error(err)),
    }
}

/// Pluggable config text validator: called on raw config text before parsing (can integrate JSON Schema or other external validators).
pub trait ConfigValidator: Send + Sync {
    fn validate(&self, text: &str) -> Result<(), LoaderError>;
}

/// Config loader: implements `TreeLoader<Source = str>` and file-based loading.
#[derive(Clone)]
pub struct ConfigLoader {
    format: ConfigFormat,
    validator: Option<Arc<dyn ConfigValidator>>,
    name_validation: bool,
}

impl fmt::Debug for ConfigLoader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConfigLoader")
            .field("format", &self.format)
            .field("validator", &self.validator.is_some())
            .field("name_validation", &self.name_validation)
            .finish()
    }
}

impl ConfigLoader {
    pub fn new(format: ConfigFormat) -> Self {
        Self {
            format,
            validator: None,
            name_validation: false,
        }
    }

    pub fn format(&self) -> ConfigFormat {
        self.format
    }

    /// Binds a config text validator; called before parsing, and aborts loading on error.
    pub fn with_validator<V>(mut self, validator: V) -> Self
    where
        V: ConfigValidator + 'static,
    {
        self.validator = Some(Arc::new(validator));
        self
    }

    /// Enables upstream-compatible name validation for tree/model/node type names, port names,
    /// and instance names. Off by default to preserve permissive legacy loading.
    pub fn with_name_validation(mut self) -> Self {
        self.name_validation = true;
        self
    }

    /// Parses text into a `TreeDefinition` (the document must not contain `subtrees`).
    pub fn load_text(&self, text: &str) -> Result<TreeDefinition, LoaderError> {
        let document = self.load_document(text)?;
        if !document.subtrees.is_empty() {
            return Err(LoaderError::new(
                "config document contains subtrees; use ConfigLoader::load_document \
                 or ConfigLoader::load_document_file",
            ));
        }
        Ok(document.main)
    }

    /// Parses text into a multi-tree document (main tree + optional subtree definitions).
    pub fn load_document(&self, text: &str) -> Result<TreeDocument, LoaderError> {
        if text.len() > MAX_CONFIG_BYTES {
            return Err(LoaderError::new(format!(
                "config input exceeds the maximum size of {MAX_CONFIG_BYTES} bytes"
            )));
        }
        if let Some(validator) = &self.validator {
            validator.validate(text)?;
        }
        let config = parse_config(self.format, text)?;
        config_to_document(config, self.name_validation)
    }

    /// Reads a file and parses it into a `TreeDefinition` (does not check the extension; uses the format given at construction).
    pub fn load_file(&self, path: impl AsRef<Path>) -> Result<TreeDefinition, LoaderError> {
        let path = path.as_ref();
        let text = fs::read_to_string(path).map_err(|err| {
            LoaderError::new(format!("failed to read '{}': {err}", path.display()))
        })?;
        self.load_text(&text)
    }

    /// Reads a file and parses it into a multi-tree document (does not check the extension; uses the format given at construction).
    pub fn load_document_file(&self, path: impl AsRef<Path>) -> Result<TreeDocument, LoaderError> {
        let path = path.as_ref();
        let text = fs::read_to_string(path).map_err(|err| {
            LoaderError::new(format!("failed to read '{}': {err}", path.display()))
        })?;
        self.load_document(&text)
    }
}

impl TreeLoader for ConfigLoader {
    type Source = str;

    fn load(&self, source: &str) -> Result<TreeDefinition, LoaderError> {
        self.load_text(source)
    }
}

/// Config writer: serializes a `TreeDefinition` into the specified format.
#[derive(Debug, Clone, Copy)]
pub struct ConfigWriter {
    format: ConfigFormat,
    name_validation: bool,
}

impl ConfigWriter {
    pub fn new(format: ConfigFormat) -> Self {
        Self {
            format,
            name_validation: false,
        }
    }

    pub fn format(&self) -> ConfigFormat {
        self.format
    }

    /// Enables upstream-compatible name validation while writing. Off by default.
    pub fn with_name_validation(mut self) -> Self {
        self.name_validation = true;
        self
    }

    /// Serializes to text.
    pub fn write(&self, def: &TreeDefinition) -> Result<String, LoaderError> {
        let config = def_to_tree_config(def, Vec::new(), self.name_validation)?;
        render_config(self.format, &config)
    }

    /// Serializes a multi-tree document to text (including the `subtrees` list).
    pub fn write_document(&self, document: &TreeDocument) -> Result<String, LoaderError> {
        let mut ids = HashSet::from([document.main.id.clone()]);
        let mut subtrees = Vec::with_capacity(document.subtrees.len());
        for subtree in &document.subtrees {
            if !ids.insert(subtree.id.clone()) {
                return Err(LoaderError::new(format!(
                    "duplicate tree ID '{}' in config document",
                    subtree.id
                )));
            }
            subtrees.push(def_to_tree_config(
                subtree,
                Vec::new(),
                self.name_validation,
            )?);
        }
        let config = def_to_tree_config(&document.main, subtrees, self.name_validation)?;
        render_config(self.format, &config)
    }

    /// Serializes and writes to a file.
    pub fn write_file(
        &self,
        def: &TreeDefinition,
        path: impl AsRef<Path>,
    ) -> Result<(), LoaderError> {
        let path = path.as_ref();
        let text = self.write(def)?;
        fs::write(path, text)
            .map_err(|err| LoaderError::new(format!("failed to write '{}': {err}", path.display())))
    }

    /// Serializes a multi-tree document and writes it to a file.
    pub fn write_document_file(
        &self,
        document: &TreeDocument,
        path: impl AsRef<Path>,
    ) -> Result<(), LoaderError> {
        let path = path.as_ref();
        let text = self.write_document(document)?;
        fs::write(path, text)
            .map_err(|err| LoaderError::new(format!("failed to write '{}': {err}", path.display())))
    }
}

/// Infers the format from the extension and reads the file.
pub fn load_tree_file(path: impl AsRef<Path>) -> Result<TreeDefinition, LoaderError> {
    let path = path.as_ref();
    let format = ConfigFormat::from_path(path)?;
    ConfigLoader::new(format).load_file(path)
}

/// Infers the format from the target extension and writes the file.
pub fn write_tree_file(def: &TreeDefinition, path: impl AsRef<Path>) -> Result<(), LoaderError> {
    let path = path.as_ref();
    let format = ConfigFormat::from_path(path)?;
    ConfigWriter::new(format).write_file(def, path)
}

/// Infers the format from the extension and reads a multi-tree document file.
pub fn load_tree_document_file(path: impl AsRef<Path>) -> Result<TreeDocument, LoaderError> {
    let path = path.as_ref();
    let format = ConfigFormat::from_path(path)?;
    ConfigLoader::new(format).load_document_file(path)
}

/// Infers the format from the target extension and writes a multi-tree document file.
pub fn write_tree_document_file(
    document: &TreeDocument,
    path: impl AsRef<Path>,
) -> Result<(), LoaderError> {
    let path = path.as_ref();
    let format = ConfigFormat::from_path(path)?;
    ConfigWriter::new(format).write_document_file(document, path)
}
