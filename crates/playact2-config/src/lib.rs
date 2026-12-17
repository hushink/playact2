//! playact2 的 JSON / YAML / TOML / RON 树定义加载器与写出器。
//!
//! 统一配置结构（各格式字段一致）：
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
//! - `type` 对应 `NodeDefKind::Node { registration_name }`；`subtree` 对应
//!   `NodeDefKind::SubTreeRef { tree_id }`（两者必须且只能出现一个）。
//! - `name` 可选（`NodeDef::instance_name`）；`ports` 为字符串到字符串的映射（保留顺序）；
//!   `children` 可选。
//! - 端口值必须为字符串；保留属性（`_failureIf` 等）作为普通端口键写入 `ports` 即可。

use std::collections::HashSet;
use std::fmt;
use std::fs;
use std::path::Path;

use playact2::{
    Factory, LoaderError, NodeDef, NodeDefKind, PortValueDef, TreeDefinition, TreeLoader,
};
use serde::de::{MapAccess, Visitor};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// 支持的配置文件格式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigFormat {
    Json,
    Yaml,
    Toml,
    Ron,
}

impl ConfigFormat {
    /// 根据小写扩展名推断格式（`json` / `yaml` / `yml` / `toml` / `ron`）。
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

/// 保留端口顺序的 `port -> value` 映射。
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
                while let Some((key, value)) = map.next_entry::<String, String>()? {
                    entries.push((key, value));
                }
                Ok(PortMap(entries))
            }
        }

        deserializer.deserialize_map(PortMapVisitor)
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TreeConfig {
    id: String,
    root: NodeConfig,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    subtrees: Vec<TreeConfig>,
}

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

fn node_to_def(node: NodeConfig, path: &str) -> Result<NodeDef, LoaderError> {
    match (node.node_type.is_empty(), node.subtree.is_empty()) {
        (false, true) => {
            let mut def = NodeDef::new(node.node_type);
            def.instance_name = (!node.name.is_empty()).then_some(node.name);
            def.ports = port_values(node.ports);
            for (index, child) in node.children.into_iter().enumerate() {
                def.children
                    .push(node_to_def(child, &format!("{path}.children[{index}]"))?);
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
            let mut def = NodeDef::subtree_ref(node.subtree);
            def.instance_name = (!node.name.is_empty()).then_some(node.name);
            def.ports = port_values(node.ports);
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

fn def_to_node(def: &NodeDef, path: &str) -> Result<NodeConfig, LoaderError> {
    let ports = PortMap(
        def.ports
            .iter()
            .map(|port| (port.port.clone(), port.value.clone()))
            .collect(),
    );
    let name = def.instance_name.clone().unwrap_or_default();
    match &def.kind {
        NodeDefKind::Node { registration_name } => {
            let mut children = Vec::with_capacity(def.children.len());
            for (index, child) in def.children.iter().enumerate() {
                children.push(def_to_node(child, &format!("{path}.children[{index}]"))?);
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
    match format {
        ConfigFormat::Json => serde_json::from_str(text).map_err(|err| format.parse_error(err)),
        ConfigFormat::Yaml => serde_yaml_ng::from_str(text).map_err(|err| format.parse_error(err)),
        ConfigFormat::Toml => toml::from_str(text).map_err(|err| format.parse_error(err)),
        ConfigFormat::Ron => ron::from_str(text).map_err(|err| format.parse_error(err)),
    }
}

fn single_tree(config: TreeConfig, path: &str) -> Result<TreeDefinition, LoaderError> {
    if !config.subtrees.is_empty() {
        return Err(LoaderError::new(format!(
            "{path}: nested subtrees are not supported; list all subtrees at the top level"
        )));
    }
    if config.id.is_empty() {
        return Err(LoaderError::new(format!(
            "{path}: tree id must not be empty"
        )));
    }
    let root = node_to_def(config.root, &format!("{path}.root"))?;
    Ok(TreeDefinition::new(config.id, root))
}

fn config_to_document(config: TreeConfig) -> Result<TreeDocument, LoaderError> {
    let main_id = config.id;
    if main_id.is_empty() {
        return Err(LoaderError::new("root: tree id must not be empty"));
    }
    let root = node_to_def(config.root, "root")?;
    let main = TreeDefinition::new(main_id.clone(), root);
    let mut ids = HashSet::from([main_id]);
    let mut subtrees = Vec::with_capacity(config.subtrees.len());
    for (index, subtree_config) in config.subtrees.into_iter().enumerate() {
        if !ids.insert(subtree_config.id.clone()) {
            return Err(LoaderError::new(format!(
                "duplicate tree ID '{}' in config document",
                subtree_config.id
            )));
        }
        subtrees.push(single_tree(subtree_config, &format!("subtrees[{index}]"))?);
    }
    Ok(TreeDocument { main, subtrees })
}

fn def_to_tree_config(
    def: &TreeDefinition,
    subtrees: Vec<TreeConfig>,
) -> Result<TreeConfig, LoaderError> {
    if def.id.is_empty() {
        return Err(LoaderError::new("cannot serialize tree with an empty id"));
    }
    Ok(TreeConfig {
        id: def.id.clone(),
        root: def_to_node(&def.root, "root")?,
        subtrees,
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

/// 配置加载器：实现 `TreeLoader<Source = str>` 与按文件加载。
#[derive(Debug, Clone, Copy)]
pub struct ConfigLoader {
    format: ConfigFormat,
}

impl ConfigLoader {
    pub fn new(format: ConfigFormat) -> Self {
        Self { format }
    }

    pub fn format(&self) -> ConfigFormat {
        self.format
    }

    /// 解析文本为 `TreeDefinition`（要求文档不含 `subtrees`）。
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

    /// 解析文本为多树文档（主树 + 可选子树定义）。
    pub fn load_document(&self, text: &str) -> Result<TreeDocument, LoaderError> {
        let config = parse_config(self.format, text)?;
        config_to_document(config)
    }

    /// 读取文件并解析为 `TreeDefinition`（不检查扩展名，使用构造时指定的格式）。
    pub fn load_file(&self, path: impl AsRef<Path>) -> Result<TreeDefinition, LoaderError> {
        let path = path.as_ref();
        let text = fs::read_to_string(path).map_err(|err| {
            LoaderError::new(format!("failed to read '{}': {err}", path.display()))
        })?;
        self.load_text(&text)
    }

    /// 读取文件并解析为多树文档（不检查扩展名，使用构造时指定的格式）。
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

/// 配置写出器：把 `TreeDefinition` 序列化为指定格式。
#[derive(Debug, Clone, Copy)]
pub struct ConfigWriter {
    format: ConfigFormat,
}

impl ConfigWriter {
    pub fn new(format: ConfigFormat) -> Self {
        Self { format }
    }

    pub fn format(&self) -> ConfigFormat {
        self.format
    }

    /// 序列化为文本。
    pub fn write(&self, def: &TreeDefinition) -> Result<String, LoaderError> {
        let config = def_to_tree_config(def, Vec::new())?;
        render_config(self.format, &config)
    }

    /// 序列化多树文档为文本（包含 `subtrees` 列表）。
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
            subtrees.push(def_to_tree_config(subtree, Vec::new())?);
        }
        let config = def_to_tree_config(&document.main, subtrees)?;
        render_config(self.format, &config)
    }

    /// 序列化并写入文件。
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

    /// 序列化多树文档并写入文件。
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

/// 按扩展名推断格式并读取文件。
pub fn load_tree_file(path: impl AsRef<Path>) -> Result<TreeDefinition, LoaderError> {
    let path = path.as_ref();
    let format = ConfigFormat::from_path(path)?;
    ConfigLoader::new(format).load_file(path)
}

/// 按目标扩展名推断格式并写出文件。
pub fn write_tree_file(def: &TreeDefinition, path: impl AsRef<Path>) -> Result<(), LoaderError> {
    let path = path.as_ref();
    let format = ConfigFormat::from_path(path)?;
    ConfigWriter::new(format).write_file(def, path)
}

/// 按扩展名推断格式并读取多树文档文件。
pub fn load_tree_document_file(path: impl AsRef<Path>) -> Result<TreeDocument, LoaderError> {
    let path = path.as_ref();
    let format = ConfigFormat::from_path(path)?;
    ConfigLoader::new(format).load_document_file(path)
}

/// 按目标扩展名推断格式并写出多树文档文件。
pub fn write_tree_document_file(
    document: &TreeDocument,
    path: impl AsRef<Path>,
) -> Result<(), LoaderError> {
    let path = path.as_ref();
    let format = ConfigFormat::from_path(path)?;
    ConfigWriter::new(format).write_document_file(document, path)
}
