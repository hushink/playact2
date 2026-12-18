//! 强类型端口：`Input<T>` / `Output<T>` / `InOut<T>`，以及端口文本转换能力 `PortValue`。

use std::fmt;

use crate::api::error::{Error, PortError};
use crate::api::key::Key;
use crate::api::node::NodeContext;
use crate::api::observer::{BlackboardChange, ObserverEvent};
use crate::api::value::ValueView;

/// 端口方向。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PortDirection {
    Input,
    Output,
    InOut,
}

impl fmt::Display for PortDirection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            PortDirection::Input => "input",
            PortDirection::Output => "output",
            PortDirection::InOut => "inout",
        })
    }
}

/// 端口类型的文本转换能力（供外部格式加载器使用）。
pub trait PortValue: Sized + Send + Sync + 'static {
    /// 从文本解析。
    fn from_port_str(text: &str) -> Result<Self, String>;

    /// 转为文本。
    fn to_port_str(&self) -> Result<String, String>;
}

impl PortValue for String {
    fn from_port_str(text: &str) -> Result<Self, String> {
        Ok(text.to_string())
    }

    fn to_port_str(&self) -> Result<String, String> {
        Ok(self.clone())
    }
}

impl PortValue for bool {
    /// 与上游 `convertFromString<bool>` 一致：接受 `0/1`、`true/TRUE/True`、`false/FALSE/False`。
    fn from_port_str(text: &str) -> Result<Self, String> {
        match text {
            "1" | "true" | "TRUE" | "True" => Ok(true),
            "0" | "false" | "FALSE" | "False" => Ok(false),
            other => Err(format!("cannot parse '{other}' as bool")),
        }
    }

    fn to_port_str(&self) -> Result<String, String> {
        Ok(if *self { "true" } else { "false" }.to_string())
    }
}

macro_rules! impl_port_value_via_parse {
    ($($ty:ty),* $(,)?) => {
        $(
            impl PortValue for $ty {
                fn from_port_str(text: &str) -> Result<Self, String> {
                    text.parse::<$ty>().map_err(|err| err.to_string())
                }

                fn to_port_str(&self) -> Result<String, String> {
                    Ok(self.to_string())
                }
            }
        )*
    };
}

impl_port_value_via_parse!(
    i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, u128, usize, f32, f64
);

/// 强类型输入端口。
///
/// `get()` 的返回类型由 `T` 唯一确定，写错类型会编译失败：
///
/// ```compile_fail
/// use playact2::{Input, Key, NodeContext};
///
/// fn use_it(ctx: &dyn NodeContext, input: Input<u32>) {
///     let _: String = input.get(ctx).unwrap();
/// }
/// ```
///
/// 绑定黑板的 key 必须是同类型 `Key<T>`，否则编译失败：
///
/// ```compile_fail
/// use playact2::{Input, Key};
///
/// let _ = Input::<u32>::new(Key::<f64>::new("x"));
/// ```
///
/// `#[derive(BTNode)]` 的内置类型默认值字面量在编译期校验，非法默认值无法编译：
///
/// ```compile_fail
/// use playact2::*;
///
/// #[derive(BTNode)]
/// struct InvalidDefault {
///     #[port(input, default = "abc")]
///     count: Input<u32>,
/// }
/// ```
pub struct Input<T: Clone + Send + Sync + 'static> {
    key: Key<T>,
    required: bool,
    default: Option<T>,
    default_error: Option<String>,
}

impl<T: Clone + Send + Sync + 'static> Input<T> {
    /// 创建必填输入端口（无默认值）。
    pub fn new(key: Key<T>) -> Self {
        Self {
            key,
            required: true,
            default: None,
            default_error: None,
        }
    }

    /// 设为可选端口。
    pub fn optional(mut self) -> Self {
        self.required = false;
        self
    }

    /// 设置默认值（黑板无值时使用）。
    pub fn with_default(mut self, value: T) -> Self {
        self.default = Some(value);
        self.default_error = None;
        self
    }

    /// 用解析结果设置默认值；解析失败时保留错误并在读取时报告，而不是 panic。
    pub fn with_default_result(mut self, result: Result<T, String>) -> Self {
        match result {
            Ok(value) => {
                self.default = Some(value);
                self.default_error = None;
            }
            Err(message) => {
                self.default = None;
                self.default_error = Some(message);
            }
        }
        self
    }

    pub fn key(&self) -> &Key<T> {
        &self.key
    }

    pub fn is_required(&self) -> bool {
        self.required
    }

    pub fn default_value(&self) -> Option<&T> {
        self.default.as_ref()
    }

    fn default_error(&self) -> Option<Error> {
        self.default_error.as_ref().map(|message| {
            PortError::ParseFailed {
                port: self.key.name().to_string(),
                message: message.clone(),
            }
            .into()
        })
    }

    /// 重新绑定黑板 key（保留 required/default 配置）。
    pub fn set_key(&mut self, key: Key<T>) {
        self.key = key;
    }

    /// 设置默认值。
    pub fn set_default(&mut self, value: T) {
        self.default = Some(value);
        self.default_error = None;
    }

    /// 清除默认值（用于必填端口重映射到黑板指针时避免静默回退）。
    pub(crate) fn clear_default(&mut self) {
        self.default = None;
        self.default_error = None;
    }

    /// 读取值：黑板有值→值；否则默认值；否则 `PortError::MissingValue`。
    pub fn get(&self, ctx: &dyn NodeContext) -> Result<T, Error> {
        if let Some(value) = ctx.blackboard().get(&self.key)? {
            return Ok(value);
        }
        if let Some(default) = &self.default {
            return Ok(default.clone());
        }
        if let Some(err) = self.default_error() {
            return Err(err);
        }
        Err(PortError::MissingValue {
            port: self.key.name().to_string(),
        }
        .into())
    }

    /// 读取可选值：有值/默认值→`Some`；无值且可选→`None`；无值且必填→`MissingRequired`。
    pub fn get_optional(&self, ctx: &dyn NodeContext) -> Result<Option<T>, Error> {
        if let Some(value) = ctx.blackboard().get(&self.key)? {
            return Ok(Some(value));
        }
        if let Some(default) = &self.default {
            return Ok(Some(default.clone()));
        }
        if let Some(err) = self.default_error() {
            return Err(err);
        }
        if self.required {
            return Err(PortError::MissingRequired {
                port: self.key.name().to_string(),
            }
            .into());
        }
        Ok(None)
    }
}

impl<T: Clone + Send + Sync + 'static> fmt::Debug for Input<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Input")
            .field("key", &self.key)
            .field("required", &self.required)
            .field("has_default", &self.default.is_some())
            .field("has_default_error", &self.default_error.is_some())
            .finish()
    }
}

/// 强类型输出端口。
pub struct Output<T: Clone + Send + Sync + 'static> {
    key: Key<T>,
    required: bool,
}

impl<T: Clone + Send + Sync + 'static> Output<T> {
    /// 创建必填输出端口。
    pub fn new(key: Key<T>) -> Self {
        Self {
            key,
            required: true,
        }
    }

    /// 设为可选端口。
    pub fn optional(mut self) -> Self {
        self.required = false;
        self
    }

    pub fn key(&self) -> &Key<T> {
        &self.key
    }

    pub fn is_required(&self) -> bool {
        self.required
    }

    /// 重新绑定黑板 key。
    pub fn set_key(&mut self, key: Key<T>) {
        self.key = key;
    }

    /// 写入黑板并发出 `BlackboardChanged(Written)` 观察者事件。
    pub fn set(&self, ctx: &mut dyn NodeContext, value: T) -> Result<(), Error> {
        ctx.blackboard_mut().set(&self.key, value.clone())?;
        ctx.notify(ObserverEvent::BlackboardChanged(BlackboardChange::written(
            self.key.name(),
            ValueView::new(value),
        )));
        Ok(())
    }
}

impl<T: Clone + Send + Sync + 'static> fmt::Debug for Output<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Output")
            .field("key", &self.key)
            .field("required", &self.required)
            .finish()
    }
}

/// 强类型双向端口（可读可写）。
pub struct InOut<T: Clone + Send + Sync + 'static> {
    input: Input<T>,
    output: Output<T>,
}

impl<T: Clone + Send + Sync + 'static> InOut<T> {
    /// 创建必填双向端口。
    pub fn new(key: Key<T>) -> Self {
        let output_key = key.clone();
        Self {
            input: Input::new(key),
            output: Output::new(output_key),
        }
    }

    /// 设为可选端口。
    pub fn optional(mut self) -> Self {
        self.input = self.input.optional();
        self.output = self.output.optional();
        self
    }

    /// 设置默认值（黑板无值时读取使用）。
    pub fn with_default(mut self, value: T) -> Self {
        self.input = self.input.with_default(value);
        self
    }

    /// 用解析结果设置默认值；解析失败时在读取时报告错误。
    pub fn with_default_result(mut self, result: Result<T, String>) -> Self {
        self.input = self.input.with_default_result(result);
        self
    }

    pub fn key(&self) -> &Key<T> {
        self.input.key()
    }

    pub fn is_required(&self) -> bool {
        self.input.is_required()
    }

    pub fn default_value(&self) -> Option<&T> {
        self.input.default_value()
    }

    /// 重新绑定黑板 key。
    pub fn set_key(&mut self, key: Key<T>) {
        self.input.set_key(key.clone());
        self.output.set_key(key);
    }

    /// 设置默认值。
    pub fn set_default(&mut self, value: T) {
        self.input.set_default(value);
    }

    pub fn get(&self, ctx: &dyn NodeContext) -> Result<T, Error> {
        self.input.get(ctx)
    }

    pub fn get_optional(&self, ctx: &dyn NodeContext) -> Result<Option<T>, Error> {
        self.input.get_optional(ctx)
    }

    /// 写入黑板并发出观察者事件。
    pub fn set(&self, ctx: &mut dyn NodeContext, value: T) -> Result<(), Error> {
        self.output.set(ctx, value)
    }
}

impl<T: Clone + Send + Sync + 'static> fmt::Debug for InOut<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("InOut")
            .field("key", &self.key())
            .field("required", &self.is_required())
            .field("has_default", &self.default_value().is_some())
            .finish()
    }
}
