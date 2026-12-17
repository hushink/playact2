//! 节点清单与端口元数据。

use std::any::{Any, TypeId};
use std::fmt;

use crate::api::port::{PortDirection, PortValue};

/// 节点分类（与节点分类 trait 对应）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NodeKind {
    Action,
    Condition,
    Control,
    Decorator,
}

/// 文本 → 类型擦除值的转换函数。
pub type PortParseFn = fn(&str) -> Result<Box<dyn Any + Send + Sync>, String>;
/// 类型擦除值 → 文本的转换函数。
pub type PortFormatFn = fn(&dyn Any) -> Result<String, String>;
/// 延迟获取具体 Rust 类型名（保持 `PortManifest` 可在 const 中构造）。
pub type TypeNameFn = fn() -> &'static str;

/// 单一端口的静态元数据。
#[derive(Clone, Copy)]
pub struct PortManifest {
    pub name: &'static str,
    pub direction: PortDirection,
    pub type_id: TypeId,
    pub type_name: TypeNameFn,
    pub required: bool,
    pub default_value: Option<&'static str>,
    pub description: &'static str,
    pub parse: Option<PortParseFn>,
    pub format: Option<PortFormatFn>,
}

impl PortManifest {
    /// 创建无文本转换器的端口元数据。
    pub const fn new<T: 'static>(name: &'static str, direction: PortDirection) -> Self {
        Self {
            name,
            direction,
            type_id: TypeId::of::<T>(),
            type_name: std::any::type_name::<T>,
            required: true,
            default_value: None,
            description: "",
            parse: None,
            format: None,
        }
    }

    /// 具体 Rust 类型名。
    pub fn type_name(&self) -> &'static str {
        (self.type_name)()
    }

    /// 创建带文本转换器的端口元数据（要求 `T: PortValue`）。
    pub const fn convertible<T: PortValue>(name: &'static str, direction: PortDirection) -> Self {
        let mut manifest = Self::new::<T>(name, direction);
        manifest.parse = Some(parse_port_value::<T>);
        manifest.format = Some(format_port_value::<T>);
        manifest
    }

    pub const fn required(mut self, required: bool) -> Self {
        self.required = required;
        self
    }

    pub const fn default_value(mut self, value: &'static str) -> Self {
        self.default_value = Some(value);
        self
    }

    pub const fn description(mut self, description: &'static str) -> Self {
        self.description = description;
        self
    }
}

impl fmt::Debug for PortManifest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PortManifest")
            .field("name", &self.name)
            .field("direction", &self.direction)
            .field("type_name", &self.type_name())
            .field("required", &self.required)
            .field("default_value", &self.default_value)
            .field("description", &self.description)
            .field("has_converter", &self.parse.is_some())
            .finish()
    }
}

fn parse_port_value<T: PortValue>(text: &str) -> Result<Box<dyn Any + Send + Sync>, String> {
    T::from_port_str(text).map(|value| Box::new(value) as Box<dyn Any + Send + Sync>)
}

fn format_port_value<T: PortValue>(value: &dyn Any) -> Result<String, String> {
    let typed = value.downcast_ref::<T>().ok_or_else(|| {
        format!(
            "expected type '{}', got a different type",
            std::any::type_name::<T>()
        )
    })?;
    typed.to_port_str()
}

/// 节点静态清单数据。
#[derive(Debug, Clone, Copy)]
pub struct NodeManifestInfo {
    pub name: &'static str,
    pub kind: NodeKind,
    pub ports: &'static [PortManifest],
    pub description: &'static str,
}

impl NodeManifestInfo {
    pub const fn new(name: &'static str, kind: NodeKind, ports: &'static [PortManifest]) -> Self {
        Self {
            name,
            kind,
            ports,
            description: "",
        }
    }

    pub const fn description(mut self, description: &'static str) -> Self {
        self.description = description;
        self
    }

    /// 按名称查找端口元数据。
    pub fn port(&self, name: &str) -> Option<&PortManifest> {
        self.ports.iter().find(|port| port.name == name)
    }
}

/// 节点类型提供静态 [`NodeManifestInfo`]（通常由过程宏生成）。
pub trait NodeManifest {
    const MANIFEST: NodeManifestInfo;
}
