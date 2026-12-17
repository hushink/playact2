//! playact2 的 BehaviorTree.CPP v4 兼容 XML 加载器与写出器。
//!
//! 读取 `<root BTCPP_format="4" main_tree_to_execute="...">` 文档：
//! - `<BehaviorTree ID="...">` 树定义（可多个）；
//! - `<include path="..."/>` 递归包含（默认相对被包含文件所在目录解析，循环包含自动跳过；
//!   可通过 [`XmlLoader::with_include_resolver`] 注入自定义 [`IncludeResolver`]）；
//! - 可插拔文档校验：通过 [`XmlLoader::with_validator`] 注入 [`XmlValidator`]，在解析前对根文档
//!   与每个被包含文档调用；
//! - `<SubTree ID="..." .../>` 子树展开：端口重映射（`{name}` 指针替换与字面量替换）、
//!   嵌套子树组合、递归子树检测；展开后生成 `SubTree` 节点包裹子树根；
//! - `<TreeNodesModel>` 元数据解析为 `TreeDefinition.models`（Action/Condition/Control/Decorator/SubTree
//!   及 input/output/inout 端口声明；`MetadataFields` 忽略）；
//! - `_autoremap` 在共享黑板模型下保持恒等映射，并跳过 `SubTree` 模型默认端口重映射；
//! - 默认拒绝 `_failureIf` 等前后置条件脚本属性；通过 [`XmlLoader::with_script_conditions`]
//!   启用后，这些保留属性按规范顺序保存在节点 `ports` 中，供 `Factory` + `ConditionCompiler` 编译。
//! - `SubTree` 模型必填端口校验默认关闭；[`XmlLoader::with_strict_subtree_ports`] 启用缺失时报错。
//!
//! 写出（[`XmlWriter`] / [`write_xml`]）：把 `TreeDefinition` 序列化为 BT.CPP v4 兼容 XML，
//! 展开后的 `SubTree` 边界会被提取为独立的 `<BehaviorTree>` 定义（同 ID 不同内容自动改名，
//! 相同内容去重），以便再次加载往返。

mod writer;

pub use writer::{XmlWriter, write_nodes_model_xml, write_xml};

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use playact2::{
    LoaderError, ModelMetadata, NodeDef, NodeDefKind, NodeModel, NodeModelKind, PortModel,
    PortModelDirection, PortValueDef, PostconditionKind, PreconditionKind, TreeDefinition,
    TreeDocument, TreeLoader, is_condition_attribute,
};

/// `<include path="...">` 解析结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedInclude {
    /// 用于循环/重复包含去重的规范标识（相同标识只加载一次）。
    pub canonical_id: String,
    /// 被包含文档的 XML 文本。
    pub xml: String,
    /// 解析该文档内嵌套 `<include>` 时传入的基准目录。
    pub base_dir: Option<PathBuf>,
}

/// `<include>` 内容解析器抽象（可替换默认的文件系统解析，以支持虚拟路径/远程加载）。
pub trait IncludeResolver: Send + Sync {
    /// 解析 `path`（相对 `base_dir`）；错误由调用方直接作为 `LoaderError` 返回。
    fn resolve(&self, path: &str, base_dir: Option<&Path>) -> Result<ResolvedInclude, LoaderError>;
}

/// 可插拔 XML 文档校验器：在解析前对根文档与每个被包含文档调用（可接入 XSD/Schematron 等外部校验）。
pub trait XmlValidator: Send + Sync {
    fn validate(&self, xml: &str) -> Result<(), LoaderError>;
}

fn resolve_filesystem_include(
    path: &str,
    base_dir: Option<&Path>,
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

/// BehaviorTree.CPP v4 兼容 XML 加载器。
#[derive(Clone, Default)]
pub struct XmlLoader {
    base_dir: Option<PathBuf>,
    script_conditions: bool,
    strict_subtree_ports: bool,
    allow_anonymous_trees: bool,
    runtime_subtrees: bool,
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

    /// 为文本加载（[`TreeLoader::load`]）设置解析 `<include>` 的基准目录。
    pub fn with_base_dir(dir: impl Into<PathBuf>) -> Self {
        Self {
            base_dir: Some(dir.into()),
            ..Self::default()
        }
    }

    /// 使用自定义 `<include>` 解析器（替代默认文件系统解析）；解析器接收的 `base_dir`
    /// 来自顶层 `with_base_dir`/`load_file` 或上一层 `ResolvedInclude::base_dir`。
    pub fn with_include_resolver<R>(mut self, resolver: R) -> Self
    where
        R: IncludeResolver + 'static,
    {
        self.include_resolver = Some(Arc::new(resolver));
        self
    }

    /// 绑定 XML 文档校验器；在解析前对根文档与每个被包含文档调用，返回错误时中止加载。
    pub fn with_validator<V>(mut self, validator: V) -> Self
    where
        V: XmlValidator + 'static,
    {
        self.validator = Some(Arc::new(validator));
        self
    }

    /// 启用前后置条件脚本属性（`_failureIf`、`_successIf`、`_skipIf`、`_while`、`_onlyIf`、
    /// `_onStart`、`_onSuccess`、`_onFailure`、`_onHalted`、`_post`）的解析。
    ///
    /// 默认关闭并沿用原有报错行为；启用后属性按规范顺序写入节点 `ports`，需配合
    /// `Factory::set_condition_compiler` 在实例化时编译。
    pub fn with_script_conditions(mut self) -> Self {
        self.script_conditions = true;
        self
    }

    /// 启用 `SubTree` 模型必填端口校验：非 `_autoremap` 的 `<SubTree>` 使用时，模型声明中
    /// 没有 `default` 且未显式重映射的端口会报错。默认关闭以保持既有的宽松（共享黑板）行为。
    pub fn with_strict_subtree_ports(mut self) -> Self {
        self.strict_subtree_ports = true;
        self
    }

    /// 允许 `<BehaviorTree>` 省略 `ID`：按上游规则自动生成 `BehaviorTree_0`、`BehaviorTree_1`…。
    pub fn with_anonymous_trees(mut self) -> Self {
        self.allow_anonymous_trees = true;
        self
    }

    /// 保留未定义的 `<SubTree>` 为 `NodeDefKind::SubTreeRef`，供 `Factory::register_tree_definition`
    /// 在实例化期解析（对应上游分文件注册多棵树的用法）。
    pub fn with_runtime_subtrees(mut self) -> Self {
        self.runtime_subtrees = true;
        self
    }

    /// 当 XML 未指定 `main_tree_to_execute` 时使用的默认主树 ID。
    pub fn with_main_tree(mut self, id: impl Into<String>) -> Self {
        self.default_main_tree = Some(id.into());
        self
    }

    fn context(&self, base_dir: Option<PathBuf>) -> ParseContext {
        let mut ctx = ParseContext::new(
            base_dir,
            self.script_conditions,
            self.strict_subtree_ports,
            self.include_resolver.clone(),
            self.validator.clone(),
        );
        ctx.allow_anonymous_trees = self.allow_anonymous_trees;
        ctx.runtime_subtrees = self.runtime_subtrees;
        ctx
    }

    fn choose_main(&self, main: Option<String>) -> Option<String> {
        main.or_else(|| self.default_main_tree.clone())
    }

    /// 从文件加载；`<include>` 相对各自所在文件目录解析。
    pub fn load_file(&self, path: impl AsRef<Path>) -> Result<TreeDefinition, LoaderError> {
        let (canonical, text) = read_source_file(path.as_ref())?;
        let base_dir = canonical.parent().map(Path::to_path_buf);
        let mut ctx = self.context(base_dir);
        ctx.visited.insert(canonical.to_string_lossy().into_owned());
        let main = ctx.parse_document(&text, true)?;
        let main = self.choose_main(main);
        ctx.finish(main)
    }

    /// 从文本加载多树文档：主树 + 文档中其余 `<BehaviorTree>` 定义（子树均已展开）。
    pub fn load_document(&self, xml: &str) -> Result<TreeDocument, LoaderError> {
        let mut ctx = self.context(self.base_dir.clone());
        let main = ctx.parse_document(xml, true)?;
        let main = self.choose_main(main);
        ctx.finish_document(main)
    }

    /// 从文件加载多树文档；`<include>` 相对各自所在文件目录解析。
    pub fn load_document_file(&self, path: impl AsRef<Path>) -> Result<TreeDocument, LoaderError> {
        let (canonical, text) = read_source_file(path.as_ref())?;
        let base_dir = canonical.parent().map(Path::to_path_buf);
        let mut ctx = self.context(base_dir);
        ctx.visited.insert(canonical.to_string_lossy().into_owned());
        let main = ctx.parse_document(&text, true)?;
        let main = self.choose_main(main);
        ctx.finish_document(main)
    }

    fn load_text(&self, xml: &str) -> Result<TreeDefinition, LoaderError> {
        let base_dir = self.base_dir.clone();
        let mut ctx = self.context(base_dir);
        let main = ctx.parse_document(xml, true)?;
        let main = self.choose_main(main);
        ctx.finish(main)
    }

    /// 仅提取文档（或仅模型文档）中的所有 `TreeNodesModel` 模型，不要求定义行为树。
    pub fn load_models(&self, xml: &str) -> Result<Vec<NodeModel>, LoaderError> {
        let mut ctx = self.context(self.base_dir.clone());
        ctx.parse_document(xml, true)?;
        Ok(ctx.models)
    }

    /// 从文件加载并仅提取 `TreeNodesModel` 模型；`<include>` 相对各自所在文件目录解析。
    pub fn load_models_file(&self, path: impl AsRef<Path>) -> Result<Vec<NodeModel>, LoaderError> {
        let (canonical, text) = read_source_file(path.as_ref())?;
        let base_dir = canonical.parent().map(Path::to_path_buf);
        let mut ctx = self.context(base_dir);
        ctx.visited.insert(canonical.to_string_lossy().into_owned());
        ctx.parse_document(&text, true)?;
        Ok(ctx.models)
    }
}

fn read_source_file(path: &Path) -> Result<(PathBuf, String), LoaderError> {
    let canonical = fs::canonicalize(path).map_err(|err| {
        LoaderError::new(format!("failed to resolve '{}': {err}", path.display()))
    })?;
    let text = fs::read_to_string(&canonical).map_err(|err| {
        LoaderError::new(format!("failed to read '{}': {err}", canonical.display()))
    })?;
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
    visited: HashSet<String>,
    base_dir: Option<PathBuf>,
    script_conditions: bool,
    strict_subtree_ports: bool,
    allow_anonymous_trees: bool,
    runtime_subtrees: bool,
    anonymous_counter: usize,
    include_resolver: Option<Arc<dyn IncludeResolver>>,
    validator: Option<Arc<dyn XmlValidator>>,
}

impl ParseContext {
    fn new(
        base_dir: Option<PathBuf>,
        script_conditions: bool,
        strict_subtree_ports: bool,
        include_resolver: Option<Arc<dyn IncludeResolver>>,
        validator: Option<Arc<dyn XmlValidator>>,
    ) -> Self {
        Self {
            trees: HashMap::new(),
            models: Vec::new(),
            model_metadata: Vec::new(),
            visited: HashSet::new(),
            base_dir,
            script_conditions,
            strict_subtree_ports,
            allow_anonymous_trees: false,
            runtime_subtrees: false,
            anonymous_counter: 0,
            include_resolver,
            validator,
        }
    }

    fn parse_document(&mut self, xml: &str, is_top: bool) -> Result<Option<String>, LoaderError> {
        if let Some(validator) = &self.validator {
            validator.validate(xml)?;
        }
        let doc = roxmltree::Document::parse(xml)
            .map_err(|err| LoaderError::new(format!("XML parse error: {err}")))?;
        let root = doc.root_element();
        let root_tag = root.tag_name().name();
        if root_tag != "root" {
            return Err(LoaderError::new(format!(
                "expected root element <root>, found <{root_tag}>"
            )));
        }
        match root.attribute("BTCPP_format") {
            Some("4") => {}
            Some(other) => {
                return Err(LoaderError::new(format!(
                    "unsupported BTCPP_format=\"{other}\"; expected BTCPP_format=\"4\""
                )));
            }
            None => {
                return Err(LoaderError::new(
                    "missing BTCPP_format attribute; expected BTCPP_format=\"4\"",
                ));
            }
        }

        let main = if is_top {
            root.attribute("main_tree_to_execute")
                .map(ToString::to_string)
        } else {
            None
        };

        let mut model_sections = 0usize;
        for child in root.children().filter(|node| node.is_element()) {
            match child.tag_name().name() {
                "include" => self.parse_include(&child)?,
                "BehaviorTree" => self.parse_behavior_tree(&child)?,
                "TreeNodesModel" => {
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
            if self.models.iter().any(|model| model.id == id) {
                return Err(LoaderError::new(format!("duplicate node model ID '{id}'")));
            }
            let attr_description = model_element
                .attribute("description")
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
                        for attr in metadata_element.attributes() {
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
                if ports.iter().any(|port| port.name == name) {
                    return Err(LoaderError::new(format!(
                        "duplicate port name '{name}' in node model '{id}'"
                    )));
                }
                let attr_port_description = child
                    .attribute("description")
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
        if path_attr.is_empty() {
            return Err(LoaderError::new(
                "<include> requires a non-empty 'path' attribute",
            ));
        }
        let resolved = match &self.include_resolver {
            Some(resolver) => resolver.resolve(path_attr, self.base_dir.as_deref())?,
            None => resolve_filesystem_include(path_attr, self.base_dir.as_deref())?,
        };
        if !self.visited.insert(resolved.canonical_id) {
            // 已加载过的文档（包括循环包含）直接跳过。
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
        let id = match element.attribute("ID").filter(|id| !id.is_empty()) {
            Some(id) => id.to_string(),
            None if self.allow_anonymous_trees => {
                let id = format!("BehaviorTree_{}", self.anonymous_counter);
                self.anonymous_counter += 1;
                id
            }
            None => {
                return Err(LoaderError::new(
                    "<BehaviorTree> requires a non-empty ID attribute",
                ));
            }
        };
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
        let root_node = parse_node(&root_element, self.script_conditions)?;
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
        let expanded = self.expand_node(raw_root, &remap, &mut stack)?;
        Ok(TreeDefinition::new(main_id, expanded)
            .with_models(self.models)
            .with_model_metadata(self.model_metadata))
    }

    fn finish_document(self, main: Option<String>) -> Result<TreeDocument, LoaderError> {
        let main_id = self.resolve_main_id(main)?;
        let raw_root = &self.trees[&main_id];
        let mut stack = vec![main_id.clone()];
        let expanded_main = self.expand_node(raw_root, &HashMap::new(), &mut stack)?;
        let models = self.models.clone();
        let metadata = self.model_metadata.clone();
        let main_def = TreeDefinition::new(main_id.clone(), expanded_main)
            .with_models(models.clone())
            .with_model_metadata(metadata.clone());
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
            let expanded = self.expand_node(root, &HashMap::new(), &mut stack)?;
            document.subtrees.push(
                TreeDefinition::new(id, expanded)
                    .with_models(models.clone())
                    .with_model_metadata(metadata.clone()),
            );
        }
        Ok(document)
    }

    fn expand_node(
        &self,
        node: &NodeDef,
        remap: &HashMap<String, String>,
        stack: &mut Vec<String>,
    ) -> Result<NodeDef, LoaderError> {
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

        match &node.kind {
            NodeDefKind::Node { registration_name } => {
                let children = node
                    .children
                    .iter()
                    .map(|child| self.expand_node(child, remap, stack))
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
                if stack.iter().any(|id| id == tree_id) {
                    return Err(LoaderError::new(format!(
                        "recursive subtree reference detected: {} -> {tree_id}",
                        stack.join(" -> ")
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
                let expanded_child = self.expand_node(tree_root, &inner_remap, stack)?;
                stack.pop();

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
) -> Result<NodeDef, LoaderError> {
    let tag = element.tag_name().name();
    let mut instance_name = None;

    if tag == "SubTree" {
        let mut tree_id: Option<String> = None;
        let mut ports = Vec::new();
        let mut condition_ports = Vec::new();
        for attr in element.attributes() {
            match attr.name() {
                "name" => instance_name = Some(attr.value().to_string()),
                "ID" => {
                    if attr.value().is_empty() {
                        return Err(LoaderError::new(
                            "<SubTree> requires a non-empty ID attribute",
                        ));
                    }
                    tree_id = Some(attr.value().to_string());
                }
                "_autoremap" => {
                    // 共享黑板模型下保持恒等映射；同时让模型默认端口不覆盖同名父键。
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
                    // 上游元数据属性，忽略。
                }
                name if name.starts_with('_') => {
                    return Err(unsupported_reserved_attribute(name));
                }
                name => ports.push(PortValueDef {
                    port: name.to_string(),
                    value: attr.value().to_string(),
                }),
            }
        }
        append_ordered_conditions(&mut ports, condition_ports);
        let tree_id = tree_id
            .ok_or_else(|| LoaderError::new("<SubTree> requires a non-empty ID attribute"))?;
        if element.children().any(|node| node.is_element()) {
            return Err(LoaderError::new(format!(
                "<SubTree ID=\"{tree_id}\"> must not have child elements"
            )));
        }
        return Ok(NodeDef {
            kind: NodeDefKind::SubTreeRef { tree_id },
            instance_name,
            ports,
            children: Vec::new(),
        });
    }

    let mut ports = Vec::new();
    let mut condition_ports = Vec::new();
    for attr in element.attributes() {
        match attr.name() {
            "name" => instance_name = Some(attr.value().to_string()),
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
                // 上游元数据属性，忽略。
            }
            name if name.starts_with('_') => {
                return Err(unsupported_reserved_attribute(name));
            }
            name => ports.push(PortValueDef {
                port: name.to_string(),
                value: attr.value().to_string(),
            }),
        }
    }
    append_ordered_conditions(&mut ports, condition_ports);
    let children = element
        .children()
        .filter(|node| node.is_element())
        .map(|child| parse_node(&child, allow_conditions))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(NodeDef {
        kind: NodeDefKind::Node {
            registration_name: tag.to_string(),
        },
        instance_name,
        ports,
        children,
    })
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
