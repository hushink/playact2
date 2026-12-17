//! playact2 的 BehaviorTree.CPP v4 兼容 XML 加载器与写出器。
//!
//! 读取 `<root BTCPP_format="4" main_tree_to_execute="...">` 文档：
//! - `<BehaviorTree ID="...">` 树定义（可多个）；
//! - `<include path="..."/>` 递归包含（相对被包含文件所在目录解析，循环包含自动跳过）；
//! - `<SubTree ID="..." .../>` 子树展开：端口重映射（`{name}` 指针替换与字面量替换）、
//!   嵌套子树组合、递归子树检测；展开后生成 `SubTree` 节点包裹子树根；
//! - `<TreeNodesModel>` 元数据忽略；
//! - `_autoremap` 在共享黑板模型下等价于恒等映射，接受但忽略；
//! - `_failureIf` 等前置/后置条件脚本属性在 v1 不受支持，返回错误。
//!
//! 写出（[`XmlWriter`] / [`write_xml`]）：把 `TreeDefinition` 序列化为 BT.CPP v4 兼容 XML，
//! 展开后的 `SubTree` 边界会被提取为独立的 `<BehaviorTree>` 定义（同 ID 不同内容自动改名，
//! 相同内容去重），以便再次加载往返。

mod writer;

pub use writer::{XmlWriter, write_xml};

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use playact2::{LoaderError, NodeDef, NodeDefKind, PortValueDef, TreeDefinition, TreeLoader};

/// BehaviorTree.CPP v4 兼容 XML 加载器。
#[derive(Debug, Clone, Default)]
pub struct XmlLoader {
    base_dir: Option<PathBuf>,
}

impl XmlLoader {
    pub fn new() -> Self {
        Self::default()
    }

    /// 为文本加载（[`TreeLoader::load`]）设置解析 `<include>` 的基准目录。
    pub fn with_base_dir(dir: impl Into<PathBuf>) -> Self {
        Self {
            base_dir: Some(dir.into()),
        }
    }

    /// 从文件加载；`<include>` 相对各自所在文件目录解析。
    pub fn load_file(&self, path: impl AsRef<Path>) -> Result<TreeDefinition, LoaderError> {
        let canonical = fs::canonicalize(path.as_ref()).map_err(|err| {
            LoaderError::new(format!(
                "failed to resolve '{}': {err}",
                path.as_ref().display()
            ))
        })?;
        let base_dir = canonical.parent().map(Path::to_path_buf);
        let text = fs::read_to_string(&canonical).map_err(|err| {
            LoaderError::new(format!("failed to read '{}': {err}", canonical.display()))
        })?;
        let mut ctx = ParseContext::new(base_dir);
        ctx.visited.insert(canonical);
        let main = ctx.parse_document(&text, true)?;
        ctx.finish(main)
    }

    fn load_text(&self, xml: &str) -> Result<TreeDefinition, LoaderError> {
        let base_dir = self.base_dir.clone();
        let mut ctx = ParseContext::new(base_dir);
        let main = ctx.parse_document(xml, true)?;
        ctx.finish(main)
    }
}

impl TreeLoader for XmlLoader {
    type Source = str;

    fn load(&self, xml: &str) -> Result<TreeDefinition, LoaderError> {
        self.load_text(xml)
    }
}

struct ParseContext {
    trees: HashMap<String, NodeDef>,
    visited: HashSet<PathBuf>,
    base_dir: Option<PathBuf>,
}

impl ParseContext {
    fn new(base_dir: Option<PathBuf>) -> Self {
        Self {
            trees: HashMap::new(),
            visited: HashSet::new(),
            base_dir,
        }
    }

    fn parse_document(&mut self, xml: &str, is_top: bool) -> Result<Option<String>, LoaderError> {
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

        for child in root.children().filter(|node| node.is_element()) {
            match child.tag_name().name() {
                "include" => self.parse_include(&child)?,
                "BehaviorTree" => self.parse_behavior_tree(&child)?,
                "TreeNodesModel" => {}
                other => {
                    return Err(LoaderError::new(format!(
                        "unknown element <{other}> inside <root>"
                    )));
                }
            }
        }
        Ok(main)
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
        let base = self.base_dir.clone().ok_or_else(|| {
            LoaderError::new(format!(
                "<include path=\"{path_attr}\"> requires a base directory; \
                 use XmlLoader::with_base_dir or XmlLoader::load_file"
            ))
        })?;
        let joined = base.join(path_attr);
        let canonical = fs::canonicalize(&joined).map_err(|err| {
            LoaderError::new(format!(
                "failed to resolve include '{}': {err}",
                joined.display()
            ))
        })?;
        if !self.visited.insert(canonical.clone()) {
            // 已加载过的文件（包括循环包含）直接跳过。
            return Ok(());
        }
        let text = fs::read_to_string(&canonical).map_err(|err| {
            LoaderError::new(format!(
                "failed to read include '{}': {err}",
                canonical.display()
            ))
        })?;
        let previous_base = self.base_dir.clone();
        self.base_dir = canonical.parent().map(Path::to_path_buf);
        let result = self.parse_document(&text, false);
        self.base_dir = previous_base;
        result.map(|_| ())
    }

    fn parse_behavior_tree(
        &mut self,
        element: &roxmltree::Node<'_, '_>,
    ) -> Result<(), LoaderError> {
        let id = element
            .attribute("ID")
            .filter(|id| !id.is_empty())
            .ok_or_else(|| LoaderError::new("<BehaviorTree> requires a non-empty ID attribute"))?;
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
        let root_node = parse_node(&root_element)?;
        if self.trees.contains_key(id) {
            return Err(LoaderError::new(format!(
                "duplicate BehaviorTree ID '{id}'"
            )));
        }
        self.trees.insert(id.to_string(), root_node);
        Ok(())
    }

    fn finish(self, main: Option<String>) -> Result<TreeDefinition, LoaderError> {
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
        let Some(raw_root) = self.trees.get(&main_id) else {
            return Err(LoaderError::new(format!(
                "main_tree_to_execute references unknown BehaviorTree '{main_id}'"
            )));
        };
        let mut stack = vec![main_id.clone()];
        let remap = HashMap::new();
        let expanded = self.expand_node(raw_root, &remap, &mut stack)?;
        Ok(TreeDefinition::new(main_id, expanded))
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
                value: substitute(&port.value, remap),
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
                    return Err(LoaderError::new(format!("unknown subtree '{tree_id}'")));
                };
                let inner_remap: HashMap<String, String> = ports
                    .iter()
                    .map(|port| (port.port.clone(), port.value.clone()))
                    .collect();
                stack.push(tree_id.clone());
                let expanded_child = self.expand_node(tree_root, &inner_remap, stack)?;
                stack.pop();

                Ok(NodeDef {
                    kind: NodeDefKind::Node {
                        registration_name: "SubTree".into(),
                    },
                    instance_name: node.instance_name.clone().or_else(|| Some(tree_id.clone())),
                    ports: vec![PortValueDef {
                        port: "ID".into(),
                        value: tree_id.clone(),
                    }],
                    children: vec![expanded_child],
                })
            }
        }
    }
}

fn parse_node(element: &roxmltree::Node<'_, '_>) -> Result<NodeDef, LoaderError> {
    let tag = element.tag_name().name();
    let mut instance_name = None;

    if tag == "SubTree" {
        let mut tree_id: Option<String> = None;
        let mut ports = Vec::new();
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
                    // 共享黑板模型下与恒等映射等价，接受并忽略。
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
    for attr in element.attributes() {
        match attr.name() {
            "name" => instance_name = Some(attr.value().to_string()),
            name if name.starts_with('_') => {
                return Err(unsupported_reserved_attribute(name));
            }
            name => ports.push(PortValueDef {
                port: name.to_string(),
                value: attr.value().to_string(),
            }),
        }
    }
    let children = element
        .children()
        .filter(|node| node.is_element())
        .map(|child| parse_node(&child))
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

fn unsupported_reserved_attribute(name: &str) -> LoaderError {
    LoaderError::new(format!(
        "attribute '{name}' is not supported: pre/post condition scripts and reserved \
         attributes are not part of playact2 v1"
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
