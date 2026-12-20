//! `TreeDefinition` → BehaviorTree.CPP v4-compatible XML serialization.

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use playact2::{
    Factory, LoaderError, ModelMetadata, NodeDef, NodeDefKind, NodeModel, PortValueDef, Tree,
    TreeDefinition, is_condition_attribute, validate_allowed_port_name, validate_instance_name,
    validate_model_name, validate_port_name,
};

const MAX_TREE_DEPTH: usize = 256;

/// Writes a `TreeDefinition` as BT.CPP v4-compatible XML.
#[derive(Debug, Clone, Default)]
pub struct XmlWriter {
    default_namespace: Option<String>,
    name_validation: bool,
    playact_version: Option<String>,
    sorted_ports: bool,
}

impl XmlWriter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Writes an `xmlns="<uri>"` default namespace declaration on `<root>` (the loader resolves by local name).
    pub fn with_default_namespace(mut self, uri: impl Into<String>) -> Self {
        self.default_namespace = Some(uri.into());
        self
    }

    /// Enables upstream-compatible name validation for tree IDs, node type names, port names, model
    /// names/ports and instance names (Unicode names are allowed). Off by default to preserve
    /// permissive legacy serialization.
    pub fn with_name_validation(mut self) -> Self {
        self.name_validation = true;
        self
    }

    /// Writes `PLAYACT_version="<version>"` on `<root>` (informative; upstream writes its library version).
    pub fn with_playact_version(mut self, version: impl Into<String>) -> Self {
        self.playact_version = Some(version.into());
        self
    }

    /// Sorts `<TreeNodesModel>` port declarations by name (upstream behavior). Off by default to
    /// preserve manifest port order on round trips.
    pub fn with_sorted_ports(mut self) -> Self {
        self.sorted_ports = true;
        self
    }

    /// Generates XML text; expanded `SubTree` boundary nodes are extracted as standalone `<BehaviorTree>` definitions.
    pub fn write(&self, def: &TreeDefinition) -> Result<String, LoaderError> {
        if def.id.is_empty() {
            return Err(LoaderError::new("cannot serialize tree with an empty ID"));
        }
        if self.name_validation {
            validate_model_name(&def.id)
                .map_err(|message| LoaderError::new(format!("tree '{}': {message}", def.id)))?;
        }
        validate_models(&def.models, self.name_validation)?;
        let mut extractor = Extractor::new(&def.id, self.name_validation);
        let main_root = extractor.transform(&def.root, 1)?;

        let mut out = String::new();
        out.push_str("<root PLAYACT_format=\"1\"");
        if let Some(version) = &self.playact_version {
            out.push_str(&format!(" PLAYACT_version=\"{}\"", escape_attr(version)?));
        }
        if let Some(namespace) = &self.default_namespace {
            out.push_str(&format!(" xmlns=\"{}\"", escape_attr(namespace)?));
        }
        out.push_str(&format!(
            " main_tree_to_execute=\"{}\">\n",
            escape_attr(&def.id)?
        ));
        out.push_str(&format!(
            "  <BehaviorTree ID=\"{}\">\n",
            escape_attr(&def.id)?
        ));
        render_node(&main_root, 2, &mut out)?;
        out.push_str("  </BehaviorTree>\n");
        for (id, root) in &extractor.trees {
            out.push_str(&format!("  <BehaviorTree ID=\"{}\">\n", escape_attr(id)?));
            render_node(root, 2, &mut out)?;
            out.push_str("  </BehaviorTree>\n");
        }
        if !def.models.is_empty() {
            out.push_str("  <TreeNodesModel>\n");
            for model in &def.models {
                let metadata = collect_metadata(&def.model_metadata, &model.id)?;
                render_model(
                    model,
                    &metadata,
                    2,
                    self.name_validation,
                    self.sorted_ports,
                    &mut out,
                )?;
            }
            out.push_str("  </TreeNodesModel>\n");
        }
        out.push_str("</root>\n");
        Ok(out)
    }

    /// Generates XML text and writes it to a file.
    pub fn write_file(
        &self,
        def: &TreeDefinition,
        path: impl AsRef<Path>,
    ) -> Result<(), LoaderError> {
        let path = path.as_ref();
        let xml = self.write(def)?;
        fs::write(path, xml)
            .map_err(|err| LoaderError::new(format!("failed to write '{}': {err}", path.display())))
    }

    /// Writes the node model list as a `<root PLAYACT_format="1">` document containing only `<TreeNodesModel>`.
    pub fn write_node_models(&self, models: &[NodeModel]) -> Result<String, LoaderError> {
        self.write_node_models_with_metadata(models, &[])
    }

    /// Writes the node model list along with `<MetadataFields>` metadata entries per model.
    pub fn write_node_models_with_metadata(
        &self,
        models: &[NodeModel],
        metadata_entries: &[ModelMetadata],
    ) -> Result<String, LoaderError> {
        validate_models(models, self.name_validation)?;
        let mut out = String::from("<root PLAYACT_format=\"1\"");
        if let Some(version) = &self.playact_version {
            out.push_str(&format!(" PLAYACT_version=\"{}\"", escape_attr(version)?));
        }
        if let Some(namespace) = &self.default_namespace {
            out.push_str(&format!(" xmlns=\"{}\"", escape_attr(namespace)?));
        }
        out.push_str(">\n");
        if !models.is_empty() {
            out.push_str("  <TreeNodesModel>\n");
            for model in models {
                let metadata = collect_metadata(metadata_entries, &model.id)?;
                render_model(
                    model,
                    &metadata,
                    2,
                    self.name_validation,
                    self.sorted_ports,
                    &mut out,
                )?;
            }
            out.push_str("  </TreeNodesModel>\n");
        }
        out.push_str("</root>\n");
        Ok(out)
    }
}

/// Convenience function: equivalent to `XmlWriter::new().write(def)`.
pub fn write_xml(def: &TreeDefinition) -> Result<String, LoaderError> {
    XmlWriter::new().write(def)
}

/// Generates `TreeNodesModel` XML from the registered node list of a `Factory` (includes all registered nodes).
pub fn write_nodes_model_xml(factory: &Factory) -> Result<String, LoaderError> {
    XmlWriter::new()
        .write_node_models_with_metadata(&factory.node_models(), &factory.model_metadata())
}

/// Writes a runtime `Tree` (built via `Factory::instantiate_tree`) as BT.CPP v4 XML.
///
/// `add_metadata` adds `_uid` attributes to nodes and `_fullpath` to `SubTree` boundaries;
/// `add_builtin_models` includes built-in node models in `<TreeNodesModel>` (custom models are
/// always included).
pub fn write_tree_xml(
    tree: &Tree,
    factory: &Factory,
    add_metadata: bool,
    add_builtin_models: bool,
) -> Result<String, LoaderError> {
    let mut def = tree.to_tree_definition(add_metadata)?;
    let builtin_set: HashSet<String> = factory
        .builtin_names()
        .into_iter()
        .map(str::to_string)
        .collect();
    def.models = factory
        .node_models()
        .into_iter()
        .filter(|model| add_builtin_models || !builtin_set.contains(&model.id))
        .collect();
    def.model_metadata = factory.model_metadata();
    XmlWriter::new()
        .with_playact_version(env!("CARGO_PKG_VERSION"))
        .write(&def)
}

#[derive(Debug, Clone, PartialEq)]
enum WriteNode {
    Element {
        tag: String,
        instance_name: Option<String>,
        ports: Vec<PortValueDef>,
        children: Vec<WriteNode>,
    },
    SubTreeRef {
        tree_id: String,
        instance_name: Option<String>,
        extra_ports: Vec<PortValueDef>,
    },
}

struct Extractor {
    trees: Vec<(String, WriteNode)>,
    used_ids: HashSet<String>,
    strict: bool,
}

impl Extractor {
    fn new(main_id: &str, strict: bool) -> Self {
        let mut used_ids = HashSet::new();
        used_ids.insert(main_id.to_string());
        Self {
            trees: Vec::new(),
            used_ids,
            strict,
        }
    }

    fn transform(&mut self, node: &NodeDef, depth: usize) -> Result<WriteNode, LoaderError> {
        if depth > MAX_TREE_DEPTH {
            return Err(LoaderError::new(format!(
                "tree nesting depth exceeds maximum {MAX_TREE_DEPTH}"
            )));
        }
        if self.strict
            && let Some(name) = &node.instance_name
        {
            validate_instance_name(name).map_err(LoaderError::new)?;
        }
        match &node.kind {
            NodeDefKind::Node { registration_name } if registration_name == "SubTree" => {
                let tree_id = node
                    .ports
                    .iter()
                    .find(|port| port.port == "ID")
                    .map(|port| port.value.clone())
                    .ok_or_else(|| {
                        LoaderError::new("cannot serialize SubTree node: missing ID port")
                    })?;
                if tree_id.is_empty() {
                    return Err(LoaderError::new(
                        "cannot serialize SubTree node: ID port must not be empty",
                    ));
                }
                if self.strict {
                    validate_model_name(&tree_id).map_err(LoaderError::new)?;
                }
                if node.children.len() != 1 {
                    return Err(LoaderError::new(format!(
                        "cannot serialize SubTree node '{tree_id}': must have exactly one child, got {}",
                        node.children.len()
                    )));
                }
                let child = self.transform(&node.children[0], depth + 1)?;
                let assigned = self.register_tree(&tree_id, child);
                validate_ports(&node.ports, true, true, self.strict)?;
                let mut extra_ports = Vec::new();
                for port in &node.ports {
                    if port.port == "ID" {
                        continue;
                    }
                    extra_ports.push(port.clone());
                }
                Ok(WriteNode::SubTreeRef {
                    tree_id: assigned,
                    instance_name: node.instance_name.clone(),
                    extra_ports,
                })
            }
            NodeDefKind::Node { registration_name } => {
                if self.strict {
                    validate_model_name(registration_name).map_err(LoaderError::new)?;
                    validate_strict_tag_name(registration_name)?;
                } else {
                    validate_xml_name(registration_name)?;
                }
                if registration_name == "SubTree" {
                    return Err(LoaderError::new(
                        "cannot serialize SubTree node: missing ID port",
                    ));
                }
                validate_ports(&node.ports, false, false, self.strict)?;
                let children = node
                    .children
                    .iter()
                    .map(|child| self.transform(child, depth + 1))
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(WriteNode::Element {
                    tag: registration_name.clone(),
                    instance_name: node.instance_name.clone(),
                    ports: node.ports.clone(),
                    children,
                })
            }
            NodeDefKind::SubTreeRef { tree_id } => Err(LoaderError::new(format!(
                "cannot serialize unresolved SubTreeRef node '{tree_id}'; expand the TreeDefinition first"
            ))),
        }
    }

    fn register_tree(&mut self, base: &str, node: WriteNode) -> String {
        if let Some((id, _)) = self
            .trees
            .iter()
            .find(|(id, root)| id == base && root == &node)
        {
            return id.clone();
        }
        if let Some((id, _)) = self.trees.iter().find(|(_, root)| root == &node) {
            return id.clone();
        }
        let mut candidate = base.to_string();
        let mut suffix = 1usize;
        while self.used_ids.contains(&candidate) {
            candidate = format!("{base}_{suffix}");
            suffix += 1;
        }
        self.used_ids.insert(candidate.clone());
        self.trees.push((candidate.clone(), node));
        candidate
    }
}

fn render_node(node: &WriteNode, indent: usize, out: &mut String) -> Result<(), LoaderError> {
    let pad = "  ".repeat(indent);
    match node {
        WriteNode::SubTreeRef {
            tree_id,
            instance_name,
            extra_ports,
        } => {
            out.push_str(&format!("{pad}<SubTree ID=\"{}\"", escape_attr(tree_id)?));
            if let Some(name) = instance_name {
                out.push_str(&format!(" name=\"{}\"", escape_attr(name)?));
            }
            for port in extra_ports {
                out.push_str(&format!(" {}=\"{}\"", port.port, escape_attr(&port.value)?));
            }
            out.push_str(" />\n");
        }
        WriteNode::Element {
            tag,
            instance_name,
            ports,
            children,
        } => {
            out.push_str(&format!("{pad}<{tag}"));
            if let Some(name) = instance_name {
                out.push_str(&format!(" name=\"{}\"", escape_attr(name)?));
            }
            for port in ports {
                out.push_str(&format!(" {}=\"{}\"", port.port, escape_attr(&port.value)?));
            }
            if children.is_empty() {
                out.push_str(" />\n");
            } else {
                out.push_str(">\n");
                for child in children {
                    render_node(child, indent + 1, out)?;
                }
                out.push_str(&format!("{pad}</{tag}>\n"));
            }
        }
    }
    Ok(())
}

fn render_model(
    model: &NodeModel,
    metadata: &[(String, String)],
    indent: usize,
    strict: bool,
    sorted_ports: bool,
    out: &mut String,
) -> Result<(), LoaderError> {
    for port in &model.ports {
        if strict {
            validate_port_name(&port.name).map_err(|message| {
                LoaderError::new(format!(
                    "port '{}' in node model '{}': {message}",
                    port.name, model.id
                ))
            })?;
        } else {
            validate_xml_name(&port.name)?;
        }
    }
    let mut ports: Vec<&playact2::PortModel> = model.ports.iter().collect();
    if sorted_ports {
        ports.sort_by(|a, b| a.name.cmp(&b.name));
    }
    let pad = "  ".repeat(indent);
    let kind = model.kind.element_name();
    out.push_str(&format!("{pad}<{kind} ID=\"{}\"", escape_attr(&model.id)?));
    let has_description = model
        .description
        .as_deref()
        .is_some_and(|value| !value.is_empty());
    if model.ports.is_empty() && !has_description && metadata.is_empty() {
        out.push_str(" />\n");
        return Ok(());
    }
    out.push_str(">\n");
    let child_pad = "  ".repeat(indent + 1);
    for port in ports {
        let tag = port.direction.element_name();
        out.push_str(&format!(
            "{child_pad}<{tag} name=\"{}\"",
            escape_attr(&port.name)?
        ));
        if let Some(type_name) = port.type_name.as_deref().filter(|value| !value.is_empty()) {
            out.push_str(&format!(" type=\"{}\"", escape_attr(type_name)?));
        }
        if let Some(default) = port.default_value.as_deref() {
            out.push_str(&format!(" default=\"{}\"", escape_attr(default)?));
        }
        if let Some(description) = port
            .description
            .as_deref()
            .filter(|value| !value.is_empty())
        {
            out.push_str(&format!(">{}</{tag}>\n", escape_attr(description)?));
        } else {
            out.push_str(" />\n");
        }
    }
    if let Some(description) = model
        .description
        .as_deref()
        .filter(|value| !value.is_empty())
    {
        out.push_str(&format!(
            "{child_pad}<description>{}</description>\n",
            escape_attr(description)?
        ));
    }
    if !metadata.is_empty() {
        let field_pad = "  ".repeat(indent + 2);
        out.push_str(&format!("{child_pad}<MetadataFields>\n"));
        for (name, value) in metadata {
            validate_xml_name(name)?;
            out.push_str(&format!(
                "{field_pad}<Metadata {name}=\"{}\" />\n",
                escape_attr(value)?
            ));
        }
        out.push_str(&format!("{child_pad}</MetadataFields>\n"));
    }
    out.push_str(&format!("{pad}</{kind}>\n"));
    Ok(())
}

fn collect_metadata(
    metadata_entries: &[ModelMetadata],
    model_id: &str,
) -> Result<Vec<(String, String)>, LoaderError> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut seen = HashSet::new();
    for entry in metadata_entries
        .iter()
        .filter(|entry| entry.model_id == model_id)
    {
        for (name, value) in &entry.fields {
            validate_xml_name(name)?;
            if !seen.insert(name.as_str()) {
                return Err(LoaderError::new(format!(
                    "duplicate metadata field '{name}' for node model '{model_id}'"
                )));
            }
            out.push((name.clone(), value.clone()));
        }
    }
    Ok(out)
}

fn validate_ports(
    ports: &[PortValueDef],
    allow_autoremap: bool,
    allow_id: bool,
    strict: bool,
) -> Result<(), LoaderError> {
    let mut seen = HashSet::new();
    for port in ports {
        if !seen.insert(port.port.as_str()) {
            return Err(LoaderError::new(format!(
                "duplicate port name '{}'",
                port.port
            )));
        }
        validate_writer_port_name(&port.port, allow_autoremap, allow_id, strict)?;
    }
    Ok(())
}

fn validate_models(models: &[NodeModel], strict: bool) -> Result<(), LoaderError> {
    let mut ids = HashSet::new();
    for model in models {
        if model.id.is_empty() {
            return Err(LoaderError::new("node model ID must not be empty"));
        }
        if strict {
            validate_model_name(&model.id).map_err(|message| {
                LoaderError::new(format!("node model '{}': {message}", model.id))
            })?;
        }
        if !ids.insert(model.id.as_str()) {
            return Err(LoaderError::new(format!(
                "duplicate node model ID '{}'",
                model.id
            )));
        }
        let mut ports = HashSet::new();
        for port in &model.ports {
            if strict {
                validate_port_name(&port.name).map_err(|message| {
                    LoaderError::new(format!(
                        "port '{}' in node model '{}': {message}",
                        port.name, model.id
                    ))
                })?;
            } else {
                validate_xml_name(&port.name)?;
            }
            if !ports.insert(port.name.as_str()) {
                return Err(LoaderError::new(format!(
                    "duplicate port name '{}' in node model '{}'",
                    port.name, model.id
                )));
            }
        }
    }
    Ok(())
}

fn validate_xml_name(name: &str) -> Result<(), LoaderError> {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return Err(LoaderError::new("invalid XML name: empty"));
    };
    let first_ok = first.is_ascii_alphabetic() || first == '_';
    let rest_ok = chars.all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.'));
    if !first_ok || !rest_ok || name == "xmlns" {
        return Err(LoaderError::new(format!("invalid XML name '{name}'")));
    }
    Ok(())
}

fn validate_strict_tag_name(name: &str) -> Result<(), LoaderError> {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return Err(LoaderError::new("invalid XML element name: empty"));
    };
    let first_ok = !first.is_ascii() || first.is_ascii_alphabetic() || first == '_';
    let rest_ok =
        chars.all(|ch| !ch.is_ascii() || ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-'));
    if !first_ok || !rest_ok {
        return Err(LoaderError::new(format!(
            "invalid XML element name '{name}'"
        )));
    }
    Ok(())
}

fn validate_writer_port_name(
    name: &str,
    allow_autoremap: bool,
    allow_id: bool,
    strict: bool,
) -> Result<(), LoaderError> {
    let is_metadata = matches!(name, "_description" | "_fullpath" | "_uid");
    if strict {
        if is_condition_attribute(name) || is_metadata || (allow_autoremap && name == "_autoremap")
        {
            return Ok(());
        }
        if allow_id && name == "ID" {
            return Ok(());
        }
        return validate_allowed_port_name(name).map_err(LoaderError::new);
    }
    validate_xml_name(name)?;
    if matches!(name, "name" | "xmlns")
        || (name == "ID" && !allow_id)
        || (name.starts_with('_')
            && !is_condition_attribute(name)
            && !is_metadata
            && !(allow_autoremap && name == "_autoremap"))
    {
        return Err(LoaderError::new(format!(
            "cannot serialize reserved port name '{name}'"
        )));
    }
    Ok(())
}

fn escape_attr(value: &str) -> Result<String, LoaderError> {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        if !is_valid_xml_char(ch) {
            return Err(LoaderError::new(format!(
                "invalid XML character U+{:04X}",
                ch as u32
            )));
        }
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\t' => out.push_str("&#9;"),
            '\n' => out.push_str("&#10;"),
            '\r' => out.push_str("&#13;"),
            other => out.push(other),
        }
    }
    Ok(out)
}

fn is_valid_xml_char(ch: char) -> bool {
    matches!(
        ch as u32,
        0x9 | 0xA | 0xD | 0x20..=0xD7FF | 0xE000..=0xFFFD | 0x10000..=0x10FFFF
    )
}
