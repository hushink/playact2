//! BehaviorTree.CPP v4-compatible XML loader and writer for playact2.
//!
//! Reads `<root PLAYACT_format="1" main_tree_to_execute="...">` documents:
//! - `<BehaviorTree ID="...">` tree definitions (multiple allowed);
//! - `<include path="..."/>` recursive inclusion (defaults to resolving relative to the including file's directory; cyclic includes are skipped automatically;
//!   inject a custom [`IncludeResolver`] via [`XmlLoader::with_include_resolver`]);
//! - Pluggable document validation: inject an [`XmlValidator`] via [`XmlLoader::with_validator`], called on the root document
//!   and every included document before parsing;
//! - `<SubTree ID="..." .../>` subtree expansion: port remapping (`{name}` pointer substitution and literal substitution),
//!   nested subtree composition, recursive subtree detection; expansion produces a `SubTree` node wrapping the subtree root;
//! - `<TreeNodesModel>` metadata parsed into `TreeDefinition.models` (Action/Condition/Control/Decorator/SubTree
//!   and input/output/inout port declarations; `MetadataFields` ignored);
//! - `_autoremap` keeps identity mapping under the shared-blackboard model and skips default SubTree model port remapping;
//! - Rejects pre/post-condition script attributes such as `_failureIf` by default; when enabled via [`XmlLoader::with_script_conditions`],
//!   these reserved attributes are stored in node `ports` in canonical order for compilation by `Factory` + `ConditionCompiler`.
//! - SubTree model required-port validation is off by default; [`XmlLoader::with_strict_subtree_ports`] enables errors on missing ports.
//!
//! Writing ([`XmlWriter`] / [`write_xml`]): serializes a `TreeDefinition` into BT.CPP v4-compatible XML;
//! expanded `SubTree` boundaries are extracted as standalone `<BehaviorTree>` definitions (auto-renamed on ID collisions with different content,
//! deduplicated for identical content) so they can be loaded back in a round trip.

mod schema;
mod writer;

pub use schema::{verify_xml, write_tree_schematron, write_tree_xsd};
pub use writer::{XmlWriter, write_nodes_model_xml, write_tree_xml, write_xml};

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use playact2::{
    LoaderError, ModelMetadata, NodeDef, NodeDefKind, NodeModel, NodeModelKind, PortModel,
    PortModelDirection, PortValueDef, PostconditionKind, PreconditionKind, TreeDefinition,
    TreeDocument, TreeLoader, is_condition_attribute, rewrite_script_keys,
    validate_allowed_port_name, validate_instance_name, validate_model_name, validate_port_name,
};

/// Result of resolving `<include path="...">`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedInclude {
    /// Canonical identifier used to deduplicate cyclic/repeated includes (each identifier is loaded only once).
    pub canonical_id: String,
    /// XML text of the included document.
    pub xml: String,
    /// Base directory passed when resolving nested `<include>` elements in that document.
    pub base_dir: Option<PathBuf>,
}

/// `<include>` content resolver abstraction (can replace the default filesystem resolution to support virtual paths/remote loading).
pub trait IncludeResolver: Send + Sync {
    /// Resolves `path` (relative to `base_dir`); errors are returned directly to the caller as `LoaderError`.
    fn resolve(&self, path: &str, base_dir: Option<&Path>) -> Result<ResolvedInclude, LoaderError>;
}

/// Pluggable XML document validator: called on the root document and every included document before parsing (can integrate XSD/Schematron or other external validators).
pub trait XmlValidator: Send + Sync {
    fn validate(&self, xml: &str) -> Result<(), LoaderError>;
}

const MAX_INCLUDE_DEPTH: usize = 64;
const MAX_INCLUDE_FILES: usize = 1024;
const MAX_INCLUDE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_XML_DEPTH: usize = 256;
const MAX_SUBTREE_DEPTH: usize = 256;
const MAX_EXPANDED_NODES: usize = 100_000;
const MAX_XML_NODES: u32 = 1_000_000;
const XML_NAMESPACE: &str = "http://www.w3.org/XML/1998/namespace";

fn resolve_filesystem_include(
    path: &str,
    base_dir: Option<&Path>,
    root_dir: Option<&Path>,
) -> Result<ResolvedInclude, LoaderError> {
    let base = base_dir.ok_or_else(|| {
        LoaderError::new(format!(
            "<include path=\"{path}\"> requires a base directory; \
             use XmlLoader::with_base_dir or XmlLoader::load_file"
        ))
    })?;
    let joined = base.join(path);
    let canonical = fs::canonicalize(&joined).map_err(|err| {
        LoaderError::new(format!(
            "failed to resolve include '{}': {err}",
            joined.display()
        ))
    })?;
    let root = match root_dir {
        Some(root) => root.to_path_buf(),
        None => fs::canonicalize(base).map_err(|err| {
            LoaderError::new(format!(
                "failed to resolve include base directory '{}': {err}",
                base.display()
            ))
        })?,
    };
    if !canonical.starts_with(&root) {
        return Err(LoaderError::new(format!(
            "<include path=\"{path}\"> escapes the configured base directory"
        )));
    }
    let metadata = fs::metadata(&canonical).map_err(|err| {
        LoaderError::new(format!(
            "failed to inspect include '{}': {err}",
            canonical.display()
        ))
    })?;
    if !metadata.is_file() {
        return Err(LoaderError::new(format!(
            "<include path=\"{path}\"> must reference a regular file"
        )));
    }
    if metadata.len() > MAX_INCLUDE_BYTES {
        return Err(LoaderError::new(format!(
            "<include path=\"{path}\"> exceeds the maximum include size of {MAX_INCLUDE_BYTES} bytes"
        )));
    }
    let xml = fs::read_to_string(&canonical).map_err(|err| {
        LoaderError::new(format!(
            "failed to read include '{}': {err}",
            canonical.display()
        ))
    })?;
    Ok(ResolvedInclude {
        canonical_id: canonical.to_string_lossy().into_owned(),
        xml,
        base_dir: canonical.parent().map(Path::to_path_buf),
    })
}

/// BehaviorTree.CPP v4-compatible XML loader.
#[derive(Clone, Default)]
pub struct XmlLoader {
    base_dir: Option<PathBuf>,
    script_conditions: bool,
    strict_subtree_ports: bool,
    allow_anonymous_trees: bool,
    runtime_subtrees: bool,
    name_validation: bool,
    default_main_tree: Option<String>,
    include_resolver: Option<Arc<dyn IncludeResolver>>,
    validator: Option<Arc<dyn XmlValidator>>,
}

impl fmt::Debug for XmlLoader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("XmlLoader")
            .field("base_dir", &self.base_dir)
            .field("script_conditions", &self.script_conditions)
            .field("strict_subtree_ports", &self.strict_subtree_ports)
            .field("allow_anonymous_trees", &self.allow_anonymous_trees)
            .field("runtime_subtrees", &self.runtime_subtrees)
            .field("name_validation", &self.name_validation)
            .field("default_main_tree", &self.default_main_tree)
            .field("include_resolver", &self.include_resolver.is_some())
            .field("validator", &self.validator.is_some())
            .finish()
    }
}

impl XmlLoader {
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the base directory for resolving `<include>` when loading from text ([`TreeLoader::load`]).
    pub fn with_base_dir(dir: impl Into<PathBuf>) -> Self {
        Self {
            base_dir: Some(dir.into()),
            ..Self::default()
        }
    }

    /// Uses a custom `<include>` resolver (replacing default filesystem resolution); the `base_dir` passed to the resolver
    /// comes from the top-level `with_base_dir`/`load_file` or the previous level's `ResolvedInclude::base_dir`.
    pub fn with_include_resolver<R>(mut self, resolver: R) -> Self
    where
        R: IncludeResolver + 'static,
    {
        self.include_resolver = Some(Arc::new(resolver));
        self
    }

    /// Binds an XML document validator; called on the root document and every included document before parsing, aborting loading on error.
    pub fn with_validator<V>(mut self, validator: V) -> Self
    where
        V: XmlValidator + 'static,
    {
        self.validator = Some(Arc::new(validator));
        self
    }

    /// Enables parsing of pre/post-condition script attributes (`_failureIf`, `_successIf`, `_skipIf`, `_while`, `_onlyIf`,
    /// `_onStart`, `_onSuccess`, `_onFailure`, `_onHalted`, `_post`).
    ///
    /// Off by default, preserving the existing error behavior; when enabled, attributes are written to node `ports` in canonical order and must be paired with
    /// `Factory::set_condition_compiler` to compile at instantiation time.
    pub fn with_script_conditions(mut self) -> Self {
        self.script_conditions = true;
        self
    }

    /// Enables required-port validation for `SubTree` models: when a non-`_autoremap` `<SubTree>` is used, model-declared ports
    /// without a `default` and not explicitly remapped produce an error. Off by default to preserve the existing permissive (shared-blackboard) behavior.
    pub fn with_strict_subtree_ports(mut self) -> Self {
        self.strict_subtree_ports = true;
        self
    }

    /// Allows `<BehaviorTree>` to omit `ID`: auto-generates `BehaviorTree_0`, `BehaviorTree_1`, ... following upstream rules.
    pub fn with_anonymous_trees(mut self) -> Self {
        self.allow_anonymous_trees = true;
        self
    }

    /// Keeps undefined `<SubTree>` as `NodeDefKind::SubTreeRef` for resolution at instantiation time by `Factory::register_tree_definition`
    /// (corresponding to the upstream usage of registering multiple trees across files).
    pub fn with_runtime_subtrees(mut self) -> Self {
        self.runtime_subtrees = true;
        self
    }

    /// Default main tree ID used when the XML does not specify `main_tree_to_execute`.
    pub fn with_main_tree(mut self, id: impl Into<String>) -> Self {
        self.default_main_tree = Some(id.into());
        self
    }

    /// Enables upstream-compatible name validation for model/node type names, tree/subtree IDs, port
    /// names, and instance names (Unicode names are allowed; forbidden characters, reserved names and
    /// invalid control characters are rejected). Off by default to preserve permissive legacy loading.
    pub fn with_name_validation(mut self) -> Self {
        self.name_validation = true;
        self
    }

    fn context(&self, base_dir: Option<PathBuf>) -> Result<ParseContext, LoaderError> {
        let include_root = match &base_dir {
            Some(dir) => Some(fs::canonicalize(dir).map_err(|err| {
                LoaderError::new(format!(
                    "failed to resolve base directory '{}': {err}",
                    dir.display()
                ))
            })?),
            None => None,
        };
        let mut ctx = ParseContext::new(
            base_dir,
            include_root,
            self.script_conditions,
            self.strict_subtree_ports,
            self.name_validation,
            self.include_resolver.clone(),
            self.validator.clone(),
        );
        ctx.allow_anonymous_trees = self.allow_anonymous_trees;
        ctx.runtime_subtrees = self.runtime_subtrees;
        Ok(ctx)
    }

    fn choose_main(&self, main: Option<String>) -> Option<String> {
        main.or_else(|| self.default_main_tree.clone())
    }

    /// Loads from a file; each `<include>` is resolved relative to the directory of the file that contains it.
    pub fn load_file(&self, path: impl AsRef<Path>) -> Result<TreeDefinition, LoaderError> {
        let (canonical, text) = read_source_file(path.as_ref())?;
        let base_dir = canonical.parent().map(Path::to_path_buf);
        let mut ctx = self.context(base_dir)?;
        ctx.visited.insert(canonical.to_string_lossy().into_owned());
        let main = ctx.parse_document(&text, true)?;
        let main = self.choose_main(main);
        ctx.finish(main)
    }

    /// Loads a multi-tree document from text: the main tree + the remaining `<BehaviorTree>` definitions in the document (all subtrees expanded).
    pub fn load_document(&self, xml: &str) -> Result<TreeDocument, LoaderError> {
        let mut ctx = self.context(self.base_dir.clone())?;
        let main = ctx.parse_document(xml, true)?;
        let main = self.choose_main(main);
        ctx.finish_document(main)
    }

    /// Loads a multi-tree document from a file; each `<include>` is resolved relative to the directory of the file that contains it.
    pub fn load_document_file(&self, path: impl AsRef<Path>) -> Result<TreeDocument, LoaderError> {
        let (canonical, text) = read_source_file(path.as_ref())?;
        let base_dir = canonical.parent().map(Path::to_path_buf);
        let mut ctx = self.context(base_dir)?;
        ctx.visited.insert(canonical.to_string_lossy().into_owned());
        let main = ctx.parse_document(&text, true)?;
        let main = self.choose_main(main);
        ctx.finish_document(main)
    }

    fn load_text(&self, xml: &str) -> Result<TreeDefinition, LoaderError> {
        let base_dir = self.base_dir.clone();
        let mut ctx = self.context(base_dir)?;
        let main = ctx.parse_document(xml, true)?;
        let main = self.choose_main(main);
        ctx.finish(main)
    }

    /// Extracts all `TreeNodesModel` models from a document (or model-only document) without requiring behavior tree definitions.
    pub fn load_models(&self, xml: &str) -> Result<Vec<NodeModel>, LoaderError> {
        let mut ctx = self.context(self.base_dir.clone())?;
        ctx.parse_document(xml, true)?;
        Ok(ctx.models)
    }

    /// Loads a file and extracts only `TreeNodesModel` models; each `<include>` is resolved relative to the directory of the file that contains it.
    pub fn load_models_file(&self, path: impl AsRef<Path>) -> Result<Vec<NodeModel>, LoaderError> {
        let (canonical, text) = read_source_file(path.as_ref())?;
        let base_dir = canonical.parent().map(Path::to_path_buf);
        let mut ctx = self.context(base_dir)?;
        ctx.visited.insert(canonical.to_string_lossy().into_owned());
        ctx.parse_document(&text, true)?;
        Ok(ctx.models)
    }
}

fn read_source_file(path: &Path) -> Result<(PathBuf, String), LoaderError> {
    let canonical = fs::canonicalize(path).map_err(|err| {
        LoaderError::new(format!("failed to resolve '{}': {err}", path.display()))
    })?;
    let metadata = fs::metadata(&canonical).map_err(|err| {
        LoaderError::new(format!(
            "failed to inspect '{}': {err}",
            canonical.display()
        ))
    })?;
    if !metadata.is_file() {
        return Err(LoaderError::new(format!(
            "XML source '{}' must be a regular file",
            canonical.display()
        )));
    }
    if metadata.len() > MAX_INCLUDE_BYTES {
        return Err(LoaderError::new(format!(
            "XML source '{}' exceeds the maximum size of {MAX_INCLUDE_BYTES} bytes",
            canonical.display()
        )));
    }
    let text = fs::read_to_string(&canonical).map_err(|err| {
        LoaderError::new(format!("failed to read '{}': {err}", canonical.display()))
    })?;
    if text.len() > MAX_INCLUDE_BYTES as usize {
        return Err(LoaderError::new(format!(
            "XML source '{}' exceeds the maximum size of {MAX_INCLUDE_BYTES} bytes",
            canonical.display()
        )));
    }
    Ok((canonical, text))
}

impl TreeLoader for XmlLoader {
    type Source = str;

    fn load(&self, xml: &str) -> Result<TreeDefinition, LoaderError> {
        self.load_text(xml)
    }
}

struct ParseContext {
    trees: HashMap<String, NodeDef>,
    models: Vec<NodeModel>,
    model_metadata: Vec<ModelMetadata>,
    model_ids: HashSet<String>,
    visited: HashSet<String>,
    reserved_tree_ids: HashSet<String>,
    base_dir: Option<PathBuf>,
    include_root: Option<PathBuf>,
    script_conditions: bool,
    strict_subtree_ports: bool,
    name_validation: bool,
    allow_anonymous_trees: bool,
    runtime_subtrees: bool,
    anonymous_counter: usize,
    include_depth: usize,
    include_count: usize,
    expanded_nodes: Cell<usize>,
    include_resolver: Option<Arc<dyn IncludeResolver>>,
    validator: Option<Arc<dyn XmlValidator>>,
}

impl ParseContext {
    fn new(
        base_dir: Option<PathBuf>,
        include_root: Option<PathBuf>,
        script_conditions: bool,
        strict_subtree_ports: bool,
        name_validation: bool,
        include_resolver: Option<Arc<dyn IncludeResolver>>,
        validator: Option<Arc<dyn XmlValidator>>,
    ) -> Self {
        Self {
            trees: HashMap::new(),
            models: Vec::new(),
            model_metadata: Vec::new(),
            model_ids: HashSet::new(),
            visited: HashSet::new(),
            reserved_tree_ids: HashSet::new(),
            base_dir,
            include_root,
            script_conditions,
            strict_subtree_ports,
            name_validation,
            allow_anonymous_trees: false,
            runtime_subtrees: false,
            anonymous_counter: 0,
            include_depth: 0,
            include_count: 0,
            expanded_nodes: Cell::new(0),
            include_resolver,
            validator,
        }
    }

    fn parse_document(&mut self, xml: &str, is_top: bool) -> Result<Option<String>, LoaderError> {
        if xml.len() > MAX_INCLUDE_BYTES as usize {
            return Err(LoaderError::new(format!(
                "XML document exceeds the maximum size of {MAX_INCLUDE_BYTES} bytes"
            )));
        }
        if let Some(validator) = &self.validator {
            validator.validate(xml)?;
        }
        let doc = roxmltree::Document::parse_with_options(
            xml,
            roxmltree::ParsingOptions {
                allow_dtd: false,
                nodes_limit: MAX_XML_NODES,
                entity_resolver: None,
            },
        )
        .map_err(|err| LoaderError::new(format!("XML parse error: {err}")))?;
        let root = doc.root_element();
        let root_tag = root.tag_name().name();
        check_element_attributes(&root, root_tag)?;
        if root_tag != "root" {
            return Err(LoaderError::new(format!(
                "expected root element <root>, found <{root_tag}>"
            )));
        }
        match root.attribute("PLAYACT_format") {
            Some("1") => {}
            Some(other) => {
                return Err(LoaderError::new(format!(
                    "unsupported PLAYACT_format=\"{other}\"; expected PLAYACT_format=\"1\""
                )));
            }
            None => {
                return Err(LoaderError::new(
                    "missing PLAYACT_format attribute; expected PLAYACT_format=\"1\"",
                ));
            }
        }

        let main = if is_top {
            root.attribute("main_tree_to_execute")
                .map(ToString::to_string)
        } else {
            None
        };

        for child in root.children().filter(|node| node.is_element()) {
            if child.tag_name().name() == "BehaviorTree"
                && let Some(id) = child.attribute("ID").filter(|id| !id.is_empty())
            {
                self.reserved_tree_ids.insert(id.to_string());
            }
        }

        let mut model_sections = 0usize;
        for child in root.children().filter(|node| node.is_element()) {
            match child.tag_name().name() {
                "include" => self.parse_include(&child)?,
                "BehaviorTree" => self.parse_behavior_tree(&child)?,
                "TreeNodesModel" => {
                    check_element_attributes(&child, "TreeNodesModel")?;
                    model_sections += 1;
                    if model_sections > 1 {
                        return Err(LoaderError::new(
                            "only one <TreeNodesModel> element is allowed per document",
                        ));
                    }
                    self.parse_tree_nodes_model(&child)?;
                }
                other => {
                    return Err(LoaderError::new(format!(
                        "unknown element <{other}> inside <root>"
                    )));
                }
            }
        }
        Ok(main)
    }

    fn parse_tree_nodes_model(
        &mut self,
        element: &roxmltree::Node<'_, '_>,
    ) -> Result<(), LoaderError> {
        for model_element in element.children().filter(|node| node.is_element()) {
            let tag = model_element.tag_name().name();
            let kind = NodeModelKind::from_element_name(tag).ok_or_else(|| {
                LoaderError::new(format!("unknown element <{tag}> inside <TreeNodesModel>"))
            })?;
            let id = model_element
                .attribute("ID")
                .filter(|id| !id.is_empty())
                .ok_or_else(|| {
                    LoaderError::new(format!(
                        "<{tag}> in <TreeNodesModel> requires a non-empty ID attribute"
                    ))
                })?;
            check_element_attributes(&model_element, tag)?;
            if self.name_validation {
                validate_model_name(id)
                    .map_err(|message| LoaderError::new(format!("node model '{id}': {message}")))?;
            }
            if !self.model_ids.insert(id.to_string()) {
                return Err(LoaderError::new(format!("duplicate node model ID '{id}'")));
            }
            let attr_description = model_element
                .attribute("description")
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(ToString::to_string);
            let mut child_description: Option<String> = None;
            let mut ports: Vec<PortModel> = Vec::new();
            let mut metadata_fields: Vec<(String, String)> = Vec::new();
            for child in model_element.children().filter(|node| node.is_element()) {
                let child_tag = child.tag_name().name();
                if child_tag == "MetadataFields" {
                    for metadata_element in child.children().filter(|node| node.is_element()) {
                        let metadata_tag = metadata_element.tag_name().name();
                        if metadata_tag != "Metadata" {
                            return Err(LoaderError::new(format!(
                                "unknown element <{metadata_tag}> inside <MetadataFields> in node model '{id}'"
                            )));
                        }
                        if metadata_element.children().any(|node| node.is_element()) {
                            return Err(LoaderError::new(format!(
                                "<Metadata> in node model '{id}' must not have child elements"
                            )));
                        }
                        check_element_attributes(&metadata_element, "Metadata")?;
                        for attr in metadata_element.attributes() {
                            if attr.namespace() == Some(XML_NAMESPACE) {
                                continue;
                            }
                            metadata_fields
                                .push((attr.name().to_string(), attr.value().to_string()));
                        }
                    }
                    continue;
                }
                if child_tag == "description" {
                    if child.children().any(|node| node.is_element()) {
                        return Err(LoaderError::new(
                            "<description> in <TreeNodesModel> must contain only text",
                        ));
                    }
                    if child_description.is_some() {
                        return Err(LoaderError::new(format!(
                            "duplicate <description> in node model '{id}'"
                        )));
                    }
                    child_description = trimmed_text(&child);
                    continue;
                }
                let Some(direction) = PortModelDirection::from_element_name(child_tag) else {
                    return Err(LoaderError::new(format!(
                        "unknown element <{child_tag}> inside node model '{id}'"
                    )));
                };
                if child.children().any(|node| node.is_element()) {
                    return Err(LoaderError::new(format!(
                        "port element <{child_tag}> must not have child elements"
                    )));
                }
                let name = child
                    .attribute("name")
                    .filter(|name| !name.is_empty())
                    .ok_or_else(|| {
                        LoaderError::new(format!(
                            "<{child_tag}> in node model '{id}' requires a non-empty 'name' attribute"
                        ))
                    })?;
                check_element_attributes(&child, child_tag)?;
                if self.name_validation {
                    validate_port_name(name).map_err(|message| {
                        LoaderError::new(format!("port '{name}' in node model '{id}': {message}"))
                    })?;
                }
                if ports.iter().any(|port| port.name == name) {
                    return Err(LoaderError::new(format!(
                        "duplicate port name '{name}' in node model '{id}'"
                    )));
                }
                let attr_port_description = child
                    .attribute("description")
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(ToString::to_string);
                let description = match (attr_port_description, trimmed_text(&child)) {
                    (Some(_), Some(_)) => {
                        return Err(LoaderError::new(format!(
                            "port '{name}' in node model '{id}' has conflicting descriptions"
                        )));
                    }
                    (Some(value), None) | (None, Some(value)) => Some(value),
                    (None, None) => None,
                };
                ports.push(PortModel {
                    direction,
                    name: name.to_string(),
                    type_name: child
                        .attribute("type")
                        .filter(|value| !value.is_empty())
                        .map(ToString::to_string),
                    default_value: child.attribute("default").map(ToString::to_string),
                    description,
                });
            }
            let description = match (attr_description, child_description) {
                (Some(_), Some(_)) => {
                    return Err(LoaderError::new(format!(
                        "node model '{id}' has conflicting descriptions"
                    )));
                }
                (Some(value), None) | (None, Some(value)) => Some(value),
                (None, None) => None,
            };
            self.models.push(NodeModel {
                kind,
                id: id.to_string(),
                description,
                ports,
            });
            if !metadata_fields.is_empty() {
                self.model_metadata.push(ModelMetadata {
                    model_id: id.to_string(),
                    fields: metadata_fields,
                });
            }
        }
        Ok(())
    }

    fn parse_include(&mut self, element: &roxmltree::Node<'_, '_>) -> Result<(), LoaderError> {
        let path_attr = element
            .attribute("path")
            .ok_or_else(|| LoaderError::new("<include> requires a non-empty 'path' attribute"))?;
        check_element_attributes(element, "include")?;
        if path_attr.is_empty() {
            return Err(LoaderError::new(
                "<include> requires a non-empty 'path' attribute",
            ));
        }
        if self.include_depth >= MAX_INCLUDE_DEPTH {
            return Err(LoaderError::new(format!(
                "<include> nesting depth exceeds maximum {MAX_INCLUDE_DEPTH}"
            )));
        }
        if self.include_count >= MAX_INCLUDE_FILES {
            return Err(LoaderError::new(format!(
                "<include> count exceeds maximum {MAX_INCLUDE_FILES}"
            )));
        }
        self.include_depth += 1;
        let result = self.parse_include_inner(path_attr);
        self.include_depth -= 1;
        result
    }

    fn parse_include_inner(&mut self, path_attr: &str) -> Result<(), LoaderError> {
        let resolved = match &self.include_resolver {
            Some(resolver) => resolver.resolve(path_attr, self.base_dir.as_deref())?,
            None => resolve_filesystem_include(
                path_attr,
                self.base_dir.as_deref(),
                self.include_root.as_deref(),
            )?,
        };
        self.include_count += 1;
        if !self.visited.insert(resolved.canonical_id) {
            // Documents already loaded (including cyclic includes) are skipped.
            return Ok(());
        }
        let previous_base = self.base_dir.clone();
        self.base_dir = resolved.base_dir;
        let result = self.parse_document(&resolved.xml, false);
        self.base_dir = previous_base;
        result.map(|_| ())
    }

    fn parse_behavior_tree(
        &mut self,
        element: &roxmltree::Node<'_, '_>,
    ) -> Result<(), LoaderError> {
        check_element_attributes(element, "BehaviorTree")?;
        let id = match element.attribute("ID").filter(|id| !id.is_empty()) {
            Some(id) => id.to_string(),
            None if self.allow_anonymous_trees => loop {
                let id = format!("BehaviorTree_{}", self.anonymous_counter);
                self.anonymous_counter += 1;
                if !self.trees.contains_key(&id) && !self.reserved_tree_ids.contains(&id) {
                    break id;
                }
            },
            None => {
                return Err(LoaderError::new(
                    "<BehaviorTree> requires a non-empty ID attribute",
                ));
            }
        };
        if self.name_validation {
            validate_model_name(&id)
                .map_err(|message| LoaderError::new(format!("BehaviorTree '{id}': {message}")))?;
        }
        let mut children = element.children().filter(|node| node.is_element());
        let Some(root_element) = children.next() else {
            return Err(LoaderError::new(format!(
                "BehaviorTree '{id}' has no root node"
            )));
        };
        if children.next().is_some() {
            return Err(LoaderError::new(format!(
                "BehaviorTree '{id}' must have exactly one root node"
            )));
        }
        let root_node = parse_node(
            &root_element,
            self.script_conditions,
            self.name_validation,
            1,
        )?;
        if self.trees.contains_key(&id) {
            return Err(LoaderError::new(format!(
                "duplicate BehaviorTree ID '{id}'"
            )));
        }
        self.trees.insert(id, root_node);
        Ok(())
    }

    fn resolve_main_id(&self, main: Option<String>) -> Result<String, LoaderError> {
        let main_id = match main {
            Some(id) => id,
            None => {
                if self.trees.len() == 1 {
                    self.trees.keys().next().unwrap().clone()
                } else {
                    return Err(LoaderError::new(
                        "main_tree_to_execute is required when multiple BehaviorTrees are defined",
                    ));
                }
            }
        };
        if !self.trees.contains_key(&main_id) {
            return Err(LoaderError::new(format!(
                "main_tree_to_execute references unknown BehaviorTree '{main_id}'"
            )));
        }
        Ok(main_id)
    }

    fn finish(self, main: Option<String>) -> Result<TreeDefinition, LoaderError> {
        let main_id = self.resolve_main_id(main)?;
        let raw_root = &self.trees[&main_id];
        let mut stack = vec![main_id.clone()];
        let remap = HashMap::new();
        let expanded = self.expand_node(raw_root, &remap, &mut stack, 1)?;
        Ok(TreeDefinition::new(main_id, expanded)
            .with_models(self.models)
            .with_model_metadata(self.model_metadata))
    }

    fn finish_document(self, main: Option<String>) -> Result<TreeDocument, LoaderError> {
        let main_id = self.resolve_main_id(main)?;
        let raw_root = &self.trees[&main_id];
        let mut stack = vec![main_id.clone()];
        let expanded_main = self.expand_node(raw_root, &HashMap::new(), &mut stack, 1)?;
        let models = self.models.clone();
        let metadata = self.model_metadata.clone();
        let main_def = TreeDefinition::new(main_id.clone(), expanded_main)
            .with_models(models)
            .with_model_metadata(metadata);
        let models_by_id: HashMap<&str, &NodeModel> = self
            .models
            .iter()
            .map(|model| (model.id.as_str(), model))
            .collect();
        let metadata_by_id: HashMap<&str, &ModelMetadata> = self
            .model_metadata
            .iter()
            .map(|entry| (entry.model_id.as_str(), entry))
            .collect();
        let mut subtree_ids: Vec<String> = self
            .trees
            .keys()
            .filter(|id| **id != main_id)
            .cloned()
            .collect();
        subtree_ids.sort();
        let mut document = TreeDocument::new(main_def);
        for id in subtree_ids {
            let root = &self.trees[&id];
            let mut stack = vec![id.clone()];
            let expanded = self.expand_node(root, &HashMap::new(), &mut stack, 1)?;
            let subtree_models = models_by_id
                .get(id.as_str())
                .map(|model| vec![(*model).clone()])
                .unwrap_or_default();
            let subtree_metadata = metadata_by_id
                .get(id.as_str())
                .map(|entry| vec![(*entry).clone()])
                .unwrap_or_default();
            document.subtrees.push(
                TreeDefinition::new(id, expanded)
                    .with_models(subtree_models)
                    .with_model_metadata(subtree_metadata),
            );
        }
        Ok(document)
    }

    fn expand_node(
        &self,
        node: &NodeDef,
        remap: &HashMap<String, String>,
        stack: &mut Vec<String>,
        depth: usize,
    ) -> Result<NodeDef, LoaderError> {
        if depth > MAX_SUBTREE_DEPTH {
            return Err(LoaderError::new(format!(
                "tree nesting depth exceeds maximum {MAX_SUBTREE_DEPTH}"
            )));
        }
        let expanded = self.expanded_nodes.get().saturating_add(1);
        if expanded > MAX_EXPANDED_NODES {
            return Err(LoaderError::new(format!(
                "subtree expansion node limit exceeded (maximum {MAX_EXPANDED_NODES})"
            )));
        }
        self.expanded_nodes.set(expanded);
        match &node.kind {
            NodeDefKind::Node { registration_name } => {
                let script_ports = match registration_name.as_str() {
                    "Script" | "ScriptCondition" => &["code"][..],
                    "Precondition" => &["if"][..],
                    _ => &[][..],
                };
                let ports: Vec<PortValueDef> = node
                    .ports
                    .iter()
                    .map(|port| PortValueDef {
                        port: port.port.clone(),
                        value: if is_condition_attribute(&port.port)
                            || script_ports.contains(&port.port.as_str())
                        {
                            rewrite_script_keys(&port.value, remap)
                        } else {
                            substitute(&port.value, remap)
                        },
                    })
                    .collect();
                let children = node
                    .children
                    .iter()
                    .map(|child| self.expand_node(child, remap, stack, depth + 1))
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(NodeDef {
                    kind: NodeDefKind::Node {
                        registration_name: registration_name.clone(),
                    },
                    instance_name: node.instance_name.clone(),
                    ports,
                    children,
                })
            }
            NodeDefKind::SubTreeRef { tree_id } => {
                let ports: Vec<PortValueDef> = node
                    .ports
                    .iter()
                    .map(|port| PortValueDef {
                        port: port.port.clone(),
                        value: if is_condition_attribute(&port.port) {
                            port.value.clone()
                        } else {
                            substitute(&port.value, remap)
                        },
                    })
                    .collect();
                if stack.iter().any(|id| id == tree_id) {
                    return Err(LoaderError::new(format!(
                        "recursive subtree reference detected: {} -> {tree_id}",
                        stack.join(" -> ")
                    )));
                }
                if stack.len() >= MAX_SUBTREE_DEPTH {
                    return Err(LoaderError::new(format!(
                        "subtree expansion depth exceeds maximum {MAX_SUBTREE_DEPTH}"
                    )));
                }
                let Some(tree_root) = self.trees.get(tree_id) else {
                    if self.runtime_subtrees {
                        return Ok(NodeDef {
                            kind: NodeDefKind::SubTreeRef {
                                tree_id: tree_id.clone(),
                            },
                            instance_name: node.instance_name.clone(),
                            ports,
                            children: Vec::new(),
                        });
                    }
                    return Err(LoaderError::new(format!("unknown subtree '{tree_id}'")));
                };
                let autoremap = ports
                    .iter()
                    .find(|port| port.port == "_autoremap")
                    .is_some_and(|port| {
                        !port.value.eq_ignore_ascii_case("false") && port.value != "0"
                    });
                let mut inner_remap: HashMap<String, String> = ports
                    .iter()
                    .filter(|port| !is_condition_attribute(&port.port) && port.port != "_autoremap")
                    .map(|port| (port.port.clone(), port.value.clone()))
                    .collect();
                if !autoremap
                    && let Some(model) = self.models.iter().find(|model| {
                        model.kind == NodeModelKind::SubTree && model.id == tree_id.as_str()
                    })
                {
                    for model_port in &model.ports {
                        if inner_remap.contains_key(&model_port.name) {
                            continue;
                        }
                        if let Some(default) = &model_port.default_value {
                            inner_remap.insert(model_port.name.clone(), substitute(default, remap));
                        } else if self.strict_subtree_ports {
                            return Err(LoaderError::new(format!(
                                "subtree '{tree_id}' is missing mandatory port '{}' declared in <TreeNodesModel>",
                                model_port.name
                            )));
                        }
                    }
                }
                stack.push(tree_id.clone());
                // Upstream counts a SubTree as two nesting levels (the node plus the recursive
                // subtree frame), so deeply chained subtrees consume the depth limit twice as fast.
                let expanded_child = self.expand_node(tree_root, &inner_remap, stack, depth + 2);
                stack.pop();
                let expanded_child = expanded_child?;

                let mut wrapper_ports = vec![PortValueDef {
                    port: "ID".into(),
                    value: tree_id.clone(),
                }];
                wrapper_ports.extend(
                    ports
                        .iter()
                        .filter(|port| is_condition_attribute(&port.port))
                        .cloned(),
                );
                Ok(NodeDef {
                    kind: NodeDefKind::Node {
                        registration_name: "SubTree".into(),
                    },
                    instance_name: node.instance_name.clone().or_else(|| Some(tree_id.clone())),
                    ports: wrapper_ports,
                    children: vec![expanded_child],
                })
            }
        }
    }
}

fn parse_node(
    element: &roxmltree::Node<'_, '_>,
    allow_conditions: bool,
    name_validation: bool,
    depth: usize,
) -> Result<NodeDef, LoaderError> {
    if depth > MAX_XML_DEPTH {
        return Err(LoaderError::new(format!(
            "XML element nesting depth exceeds maximum {MAX_XML_DEPTH}"
        )));
    }
    // Keep this recursive frame small: attribute parsing lives in a non-recursive helper.
    let (kind, instance_name, ports) =
        parse_node_attributes(element, allow_conditions, name_validation)?;
    if matches!(kind, NodeDefKind::SubTreeRef { .. }) {
        return Ok(NodeDef {
            kind,
            instance_name,
            ports,
            children: Vec::new(),
        });
    }
    let mut children = Vec::new();
    for child in element.children().filter(|node| node.is_element()) {
        children.push(parse_node(
            &child,
            allow_conditions,
            name_validation,
            depth + 1,
        )?);
    }
    Ok(NodeDef {
        kind,
        instance_name,
        ports,
        children,
    })
}

fn parse_node_attributes(
    element: &roxmltree::Node<'_, '_>,
    allow_conditions: bool,
    name_validation: bool,
) -> Result<(NodeDefKind, Option<String>, Vec<PortValueDef>), LoaderError> {
    let tag = element.tag_name().name();
    let mut instance_name = None;

    if tag == "SubTree" {
        let mut tree_id: Option<String> = None;
        let mut ports = Vec::new();
        let mut condition_ports = Vec::new();
        let mut seen_attrs = HashSet::new();
        for attr in element.attributes() {
            if attr.namespace() == Some(XML_NAMESPACE) {
                continue;
            }
            check_duplicate_attr(&mut seen_attrs, &attr, tag)?;
            match attr.name() {
                "name" => {
                    if name_validation {
                        validate_instance_name(attr.value())
                            .map_err(|message| LoaderError::new(format!("<SubTree>: {message}")))?;
                    }
                    instance_name = Some(attr.value().to_string());
                }
                "ID" => {
                    if attr.value().is_empty() {
                        return Err(LoaderError::new(
                            "<SubTree> requires a non-empty ID attribute",
                        ));
                    }
                    tree_id = Some(attr.value().to_string());
                }
                "_autoremap" => {
                    // Keep identity mapping under the shared-blackboard model; also prevents model default ports from overriding parent keys of the same name.
                    ports.push(PortValueDef {
                        port: "_autoremap".into(),
                        value: attr.value().to_string(),
                    });
                }
                name if is_condition_attribute(name) => {
                    if !allow_conditions {
                        return Err(unsupported_reserved_attribute(name));
                    }
                    condition_ports.push(PortValueDef {
                        port: name.to_string(),
                        value: attr.value().to_string(),
                    });
                }
                "_description" | "_fullpath" | "_uid" => {
                    // Upstream metadata attributes; ignored.
                }
                name if name.starts_with('_') => {
                    return Err(unsupported_reserved_attribute(name));
                }
                name => {
                    if name_validation {
                        validate_allowed_port_name(name)
                            .map_err(|message| LoaderError::new(format!("<SubTree>: {message}")))?;
                    }
                    ports.push(PortValueDef {
                        port: name.to_string(),
                        value: attr.value().to_string(),
                    });
                }
            }
        }
        append_ordered_conditions(&mut ports, condition_ports);
        let tree_id = tree_id
            .ok_or_else(|| LoaderError::new("<SubTree> requires a non-empty ID attribute"))?;
        if name_validation {
            validate_model_name(&tree_id).map_err(|message| {
                LoaderError::new(format!("<SubTree> ID '{tree_id}': {message}"))
            })?;
        }
        if element.children().any(|node| node.is_element()) {
            return Err(LoaderError::new(format!(
                "<SubTree ID=\"{tree_id}\"> must not have child elements"
            )));
        }
        return Ok((NodeDefKind::SubTreeRef { tree_id }, instance_name, ports));
    }

    let explicit_kind = matches!(tag, "Action" | "Condition" | "Control" | "Decorator");
    let mut registration_name: Option<String> = None;
    let mut ports = Vec::new();
    let mut condition_ports = Vec::new();
    let mut seen_attrs = HashSet::new();
    for attr in element.attributes() {
        if attr.namespace() == Some(XML_NAMESPACE) {
            continue;
        }
        check_duplicate_attr(&mut seen_attrs, &attr, tag)?;
        match attr.name() {
            "ID" if explicit_kind => {
                if attr.value().is_empty() {
                    return Err(LoaderError::new(format!(
                        "<{tag}> requires a non-empty ID attribute"
                    )));
                }
                registration_name = Some(attr.value().to_string());
            }
            "ID" => {
                return Err(LoaderError::new(format!(
                    "attribute [ID] is not allowed on <{tag}>"
                )));
            }
            "name" => {
                if name_validation {
                    validate_instance_name(attr.value())
                        .map_err(|message| LoaderError::new(format!("<{tag}>: {message}")))?;
                }
                instance_name = Some(attr.value().to_string());
            }
            name if is_condition_attribute(name) => {
                if !allow_conditions {
                    return Err(unsupported_reserved_attribute(name));
                }
                condition_ports.push(PortValueDef {
                    port: name.to_string(),
                    value: attr.value().to_string(),
                });
            }
            "_description" | "_fullpath" | "_uid" => {
                // Upstream metadata attributes; ignored.
            }
            name if name.starts_with('_') => {
                return Err(unsupported_reserved_attribute(name));
            }
            name => {
                if name_validation {
                    validate_allowed_port_name(name)
                        .map_err(|message| LoaderError::new(format!("<{tag}>: {message}")))?;
                }
                ports.push(PortValueDef {
                    port: name.to_string(),
                    value: attr.value().to_string(),
                });
            }
        }
    }
    let registration_name = if explicit_kind {
        let id = registration_name.ok_or_else(|| {
            LoaderError::new(format!("<{tag}> requires a non-empty ID attribute"))
        })?;
        if name_validation {
            validate_model_name(&id)
                .map_err(|message| LoaderError::new(format!("<{tag}> ID '{id}': {message}")))?;
        }
        id
    } else {
        if name_validation {
            validate_model_name(tag)
                .map_err(|message| LoaderError::new(format!("<{tag}>: {message}")))?;
        }
        tag.to_string()
    };
    append_ordered_conditions(&mut ports, condition_ports);
    Ok((
        NodeDefKind::Node { registration_name },
        instance_name,
        ports,
    ))
}

fn check_duplicate_attr(
    seen: &mut HashSet<String>,
    attr: &roxmltree::Attribute<'_, '_>,
    tag: &str,
) -> Result<(), LoaderError> {
    if !seen.insert(attr.name().to_string()) {
        return Err(LoaderError::new(format!(
            "duplicate attribute '{}' on <{tag}>",
            attr.name()
        )));
    }
    Ok(())
}

fn check_element_attributes(
    element: &roxmltree::Node<'_, '_>,
    tag: &str,
) -> Result<HashSet<String>, LoaderError> {
    let mut seen = HashSet::new();
    for attr in element.attributes() {
        if attr.namespace() == Some(XML_NAMESPACE) {
            continue;
        }
        check_duplicate_attr(&mut seen, &attr, tag)?;
    }
    Ok(seen)
}

fn append_ordered_conditions(ports: &mut Vec<PortValueDef>, mut conditions: Vec<PortValueDef>) {
    conditions.sort_by_key(|port| {
        if let Some(kind) = PreconditionKind::from_attribute_name(&port.port) {
            PreconditionKind::ALL
                .iter()
                .position(|candidate| *candidate == kind)
                .unwrap_or(0)
        } else if let Some(kind) = PostconditionKind::from_attribute_name(&port.port) {
            PreconditionKind::ALL.len()
                + PostconditionKind::ALL
                    .iter()
                    .position(|candidate| *candidate == kind)
                    .unwrap_or(0)
        } else {
            usize::MAX
        }
    });
    ports.extend(conditions);
}

fn trimmed_text(element: &roxmltree::Node<'_, '_>) -> Option<String> {
    let text: String = element
        .children()
        .filter(|child| child.is_text())
        .filter_map(|child| child.text())
        .collect();
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

fn unsupported_reserved_attribute(name: &str) -> LoaderError {
    LoaderError::new(format!(
        "condition attribute '{name}' is not supported by default; \
         enable it with XmlLoader::with_script_conditions"
    ))
}

fn substitute(value: &str, remap: &HashMap<String, String>) -> String {
    let Some(inner) = pointer_inner(value) else {
        return value.to_string();
    };
    match remap.get(inner) {
        Some(mapped) => mapped.clone(),
        None => value.to_string(),
    }
}

fn pointer_inner(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    if trimmed.len() >= 3 && trimmed.starts_with('{') && trimmed.ends_with('}') {
        let inner = &trimmed[1..trimmed.len() - 1];
        if inner != "=" {
            return Some(inner);
        }
    }
    None
}
