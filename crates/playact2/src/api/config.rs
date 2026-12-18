//! 从格式无关的原始端口值构造节点的能力（供注册表与加载器使用）。

use crate::api::error::{Error, PortError};
use crate::api::key::Key;
use crate::api::loader::PortValueDef;
use crate::api::manifest::{NodeManifest, NodeManifestInfo, PortManifest};
use crate::api::port::{Input, PortValue};

/// 节点可由「端口名 → 原始字符串值」构造（通常由 `#[derive(BTNode)]` 生成）。
pub trait FromPortValues: NodeManifest + Sized {
    fn from_port_values(ports: &[PortValueDef]) -> Result<Self, Error>;
}

/// 取某端口的原始值。
pub fn port_value<'a>(ports: &'a [PortValueDef], name: &str) -> Option<&'a str> {
    ports
        .iter()
        .find(|value| value.port == name)
        .map(|value| value.value.as_str())
}

/// 校验原始端口列表：拒绝未知端口，并要求必填且无默认值的端口都已提供。
pub fn validate_ports(manifest: NodeManifestInfo, ports: &[PortValueDef]) -> Result<(), Error> {
    for provided in ports {
        if manifest.port(&provided.port).is_none() {
            return Err(PortError::UnknownPort {
                port: provided.port.clone(),
            }
            .into());
        }
    }
    for declared in manifest.ports {
        let provided = ports.iter().any(|p| p.port == declared.name);
        if declared.required && declared.default_value.is_none() && !provided {
            return Err(PortError::MissingRequired {
                port: declared.name.to_string(),
            }
            .into());
        }
    }
    Ok(())
}

/// 解析端口值指针：`{name}` → `name`，`=` / `{=}` → 端口自身名称；字面量返回 `None`。
pub fn resolve_port_pointer<'a>(raw: &'a str, port_name: &'a str) -> Option<&'a str> {
    let trimmed = raw.trim();
    if trimmed == "=" || trimmed == "{=}" {
        return Some(port_name);
    }
    if trimmed.len() >= 3 && trimmed.starts_with('{') && trimmed.ends_with('}') {
        return Some(&trimmed[1..trimmed.len() - 1]);
    }
    None
}

/// 使用 manifest 端口元数据中的转换器解析字面量，并 downcast 到 `T`。
pub fn parse_port_literal<T: Clone + Send + Sync + 'static>(
    port: &PortManifest,
    raw: &str,
) -> Result<T, Error> {
    let parse = port.parse.ok_or_else(|| {
        Error::from(PortError::NoTextConverter {
            port: port.name.to_string(),
            type_name: port.type_name(),
        })
    })?;
    let value = parse(raw).map_err(|message| {
        Error::from(PortError::ParseFailed {
            port: port.name.to_string(),
            message,
        })
    })?;
    value.downcast::<T>().map(|boxed| *boxed).map_err(|_| {
        Error::from(PortError::TypeMismatch {
            port: port.name.to_string(),
            expected: port.type_name(),
        })
    })
}

/// 读取必填端口字面量。
pub fn required_port_value<T: Clone + Send + Sync + 'static>(
    manifest: NodeManifestInfo,
    ports: &[PortValueDef],
    name: &str,
) -> Result<T, Error> {
    let port = manifest.port(name).ok_or_else(|| {
        Error::from(PortError::UnknownPort {
            port: name.to_string(),
        })
    })?;
    let raw = port_value(ports, name).ok_or_else(|| {
        Error::from(PortError::MissingRequired {
            port: name.to_string(),
        })
    })?;
    parse_port_literal::<T>(port, raw)
}

/// 读取可选端口字面量；未提供时返回 `None`。
pub fn optional_port_value<T: Clone + Send + Sync + 'static>(
    manifest: NodeManifestInfo,
    ports: &[PortValueDef],
    name: &str,
) -> Result<Option<T>, Error> {
    let port = manifest.port(name).ok_or_else(|| {
        Error::from(PortError::UnknownPort {
            port: name.to_string(),
        })
    })?;
    match port_value(ports, name) {
        Some(raw) => parse_port_literal::<T>(port, raw).map(Some),
        None => Ok(None),
    }
}

/// 按宏生成代码相同的规则配置输入端口：
/// `{key}` / `=` 重映射黑板指针（保留已有默认值）；字面量按 manifest 转换器解析并设为默认值。
pub fn configure_input<T>(
    input: &mut Input<T>,
    manifest: NodeManifestInfo,
    ports: &[PortValueDef],
    port_name: &str,
) -> Result<(), Error>
where
    T: PortValue + Clone + Send + Sync + 'static,
{
    let Some(raw) = port_value(ports, port_name) else {
        return Ok(());
    };
    let port = manifest.port(port_name).ok_or_else(|| {
        Error::from(PortError::UnknownPort {
            port: port_name.to_string(),
        })
    })?;
    if let Some(key_name) = resolve_port_pointer(raw, port_name) {
        if port.default_value.is_none() {
            input.clear_default();
        }
        input.set_key(Key::new(key_name.to_string()));
    } else {
        input.set_default(parse_port_literal::<T>(port, raw)?);
    }
    Ok(())
}
