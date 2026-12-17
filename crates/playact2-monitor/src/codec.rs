//! 自定义黑板值的监控 JSON 编解码扩展点。

use std::marker::PhantomData;

use playact2::{Blackboard, BlackboardChange, Key, ObserverEvent, Tree, ValueView};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

/// 自定义类型在监控协议中的 JSON 编解码扩展点。
pub trait MonitorValueCodec: Send + Sync {
    /// 线上 `value_type` 标识（在线 `set_blackboard` 的 `value_type` 与此匹配）。
    fn type_name(&self) -> &str;
    /// 将 `view` 编码为 JSON；不识别该类型时返回 `None`。
    fn encode(&self, view: &ValueView) -> Option<Value>;
    /// 通过 `Tree::set_blackboard` 写入（通知树上观察者）。
    fn set_blackboard(&self, tree: &mut Tree, key: &str, value: &Value) -> Result<(), String>;
    /// 通过 `Blackboard::set` 写入并返回应广播的观察者事件（hook/无观察者回退路径）。
    fn set_in_blackboard(
        &self,
        blackboard: &mut Blackboard,
        key: &str,
        value: &Value,
    ) -> Result<ObserverEvent, String>;
}

/// 基于 serde JSON 的通用 [`MonitorValueCodec`]；类型名为 `std::any::type_name::<T>()`。
pub struct JsonValueCodec<T>(PhantomData<T>);

impl<T> JsonValueCodec<T> {
    pub fn new() -> Self {
        Self(PhantomData)
    }
}

impl<T> Default for JsonValueCodec<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> MonitorValueCodec for JsonValueCodec<T>
where
    T: Clone + Send + Sync + 'static + Serialize + DeserializeOwned,
{
    fn type_name(&self) -> &str {
        std::any::type_name::<T>()
    }

    fn encode(&self, view: &ValueView) -> Option<Value> {
        let value = view.downcast_ref::<T>()?;
        serde_json::to_value(value).ok()
    }

    fn set_blackboard(&self, tree: &mut Tree, key: &str, value: &Value) -> Result<(), String> {
        let parsed: T = decode(value, self.type_name())?;
        tree.set_blackboard(&Key::<T>::new(key.to_string()), parsed)
            .map_err(|err| err.to_string())
    }

    fn set_in_blackboard(
        &self,
        blackboard: &mut Blackboard,
        key: &str,
        value: &Value,
    ) -> Result<ObserverEvent, String> {
        let parsed: T = decode(value, self.type_name())?;
        blackboard
            .set(&Key::<T>::new(key.to_string()), parsed.clone())
            .map_err(|err| err.to_string())?;
        Ok(ObserverEvent::BlackboardChanged(BlackboardChange::written(
            key,
            ValueView::new(parsed),
        )))
    }
}

fn decode<T: DeserializeOwned>(value: &Value, type_name: &str) -> Result<T, String> {
    serde_json::from_value(value.clone())
        .map_err(|err| format!("invalid value for {type_name}: {err}"))
}
