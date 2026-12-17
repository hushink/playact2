//! 自定义黑板值的 JSONL 日志编码扩展点。

use std::marker::PhantomData;

use playact2::ValueView;
use serde::Serialize;

/// 将黑板值编码为日志中的 JSON 表示；不识别该类型时返回 `None`。
pub trait LogValueCodec: Send + Sync {
    fn encode(&self, view: &ValueView) -> Option<serde_json::Value>;
}

/// 基于 serde JSON 的通用 [`LogValueCodec`]。
pub struct JsonLogValueCodec<T>(PhantomData<T>);

impl<T> JsonLogValueCodec<T> {
    pub fn new() -> Self {
        Self(PhantomData)
    }
}

impl<T> Default for JsonLogValueCodec<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> LogValueCodec for JsonLogValueCodec<T>
where
    T: Send + Sync + 'static + Serialize,
{
    fn encode(&self, view: &ValueView) -> Option<serde_json::Value> {
        let value = view.downcast_ref::<T>()?;
        serde_json::to_value(value).ok()
    }
}
