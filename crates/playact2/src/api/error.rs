//! 统一错误类型与节点执行错误。

use std::error::Error as StdError;
use std::fmt;

use crate::api::port::PortDirection;

/// 节点执行错误：可包裹任意用户错误，并可附带出错节点的完整路径。
#[derive(Debug)]
pub struct NodeError {
    node: Option<String>,
    source: Box<dyn StdError + Send + Sync + 'static>,
}

impl NodeError {
    /// 从消息创建。
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            node: None,
            source: Box::new(MessageError(message.into())),
        }
    }

    /// 包裹一个标准错误作为 source。
    pub fn with_source<E>(source: E) -> Self
    where
        E: StdError + Send + Sync + 'static,
    {
        Self {
            node: None,
            source: Box::new(source),
        }
    }

    /// 附带出错节点的完整路径。
    pub fn at(mut self, path: impl Into<String>) -> Self {
        self.node = Some(path.into());
        self
    }

    /// 已附带的节点路径。
    pub fn node(&self) -> Option<&str> {
        self.node.as_deref()
    }
}

impl fmt::Display for NodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.node {
            Some(path) => write!(f, "node '{path}': {}", self.source),
            None => write!(f, "{}", self.source),
        }
    }
}

impl StdError for NodeError {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        Some(self.source.as_ref())
    }
}

#[derive(Debug)]
struct MessageError(String);

impl fmt::Display for MessageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl StdError for MessageError {}

/// 端口值语义错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PortError {
    /// `get()` 时黑板无值且没有默认值。
    MissingValue { port: String },
    /// `get_optional()` 时必填端口无值且没有默认值。
    MissingRequired { port: String },
    /// 定义中提供了 manifest 未声明的端口。
    UnknownPort { port: String },
    /// 输出端口只接受 `{blackboard_key}` 指针，不接受字面量。
    LiteralNotAllowed { port: String },
    /// 端口类型没有注册文本转换能力（`PortValue` / manifest `parse`）。
    NoTextConverter {
        port: String,
        type_name: &'static str,
    },
    /// 文本转换失败。
    ParseFailed { port: String, message: String },
    /// 转换器返回了错误的类型。
    TypeMismatch {
        port: String,
        expected: &'static str,
    },
    /// 端口方向不允许该操作（例如执行 `get` 读取纯输出端口）。
    WrongDirection {
        port: String,
        expected: PortDirection,
    },
}

impl fmt::Display for PortError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PortError::MissingValue { port } => write!(f, "port '{port}': missing value"),
            PortError::MissingRequired { port } => {
                write!(f, "required port '{port}' is missing")
            }
            PortError::UnknownPort { port } => write!(f, "unknown port '{port}'"),
            PortError::LiteralNotAllowed { port } => write!(
                f,
                "port '{port}': literal value is not allowed (expected a '{{blackboard_key}}' pointer)"
            ),
            PortError::NoTextConverter { port, type_name } => write!(
                f,
                "port '{port}': no text converter registered for type '{type_name}'"
            ),
            PortError::ParseFailed { port, message } => {
                write!(f, "port '{port}': cannot parse value: {message}")
            }
            PortError::TypeMismatch { port, expected } => write!(
                f,
                "port '{port}': converter returned a value not of type '{expected}'"
            ),
            PortError::WrongDirection { port, expected } => {
                write!(f, "port '{port}': operation requires a {} port", expected)
            }
        }
    }
}

impl StdError for PortError {}

/// 黑板类型错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlackboardError {
    TypeMismatch {
        key: String,
        expected: &'static str,
        actual: &'static str,
    },
}

impl fmt::Display for BlackboardError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BlackboardError::TypeMismatch {
                key,
                expected,
                actual,
            } => write!(
                f,
                "blackboard key '{key}': expected type '{expected}', found '{actual}'"
            ),
        }
    }
}

impl StdError for BlackboardError {}

/// 注册表错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegistryError {
    DuplicateName { name: String },
    UnknownNode { name: String },
}

impl fmt::Display for RegistryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RegistryError::DuplicateName { name } => {
                write!(f, "node '{name}' is already registered")
            }
            RegistryError::UnknownNode { name } => write!(f, "node '{name}' is not registered"),
        }
    }
}

impl StdError for RegistryError {}

/// 构建/结构错误（消息型）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildError {
    message: String,
}

impl BuildError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for BuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl StdError for BuildError {}

/// 外部格式加载错误（消息型）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoaderError {
    message: String,
}

impl LoaderError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for LoaderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl StdError for LoaderError {}

/// 核心库统一公开错误枚举。
#[derive(Debug)]
pub enum Error {
    Port(PortError),
    Blackboard(BlackboardError),
    Registry(RegistryError),
    Build(BuildError),
    Node(NodeError),
    Loader(LoaderError),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Port(e) => e.fmt(f),
            Error::Blackboard(e) => e.fmt(f),
            Error::Registry(e) => e.fmt(f),
            Error::Build(e) => e.fmt(f),
            Error::Node(e) => e.fmt(f),
            Error::Loader(e) => e.fmt(f),
        }
    }
}

impl StdError for Error {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        match self {
            Error::Port(e) => Some(e),
            Error::Blackboard(e) => Some(e),
            Error::Registry(e) => Some(e),
            Error::Build(e) => Some(e),
            Error::Node(e) => Some(e),
            Error::Loader(e) => Some(e),
        }
    }
}

impl From<PortError> for Error {
    fn from(e: PortError) -> Self {
        Error::Port(e)
    }
}

impl From<BlackboardError> for Error {
    fn from(e: BlackboardError) -> Self {
        Error::Blackboard(e)
    }
}

impl From<RegistryError> for Error {
    fn from(e: RegistryError) -> Self {
        Error::Registry(e)
    }
}

impl From<BuildError> for Error {
    fn from(e: BuildError) -> Self {
        Error::Build(e)
    }
}

impl From<NodeError> for Error {
    fn from(e: NodeError) -> Self {
        Error::Node(e)
    }
}

impl From<LoaderError> for Error {
    fn from(e: LoaderError) -> Self {
        Error::Loader(e)
    }
}

impl From<Error> for NodeError {
    fn from(err: Error) -> Self {
        NodeError::with_source(err)
    }
}

impl From<BlackboardError> for NodeError {
    fn from(err: BlackboardError) -> Self {
        NodeError::with_source(err)
    }
}

impl From<PortError> for NodeError {
    fn from(err: PortError) -> Self {
        NodeError::with_source(err)
    }
}
