//! Extension point for monitor JSON encoding/decoding of custom blackboard values.

use std::marker::PhantomData;

use playact2::{BlackboardChange, BlackboardMut, Key, ObserverEvent, Tree, ValueView};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

/// Extension point for JSON encoding/decoding of custom types in the monitor protocol.
pub trait MonitorValueCodec: Send + Sync {
    /// Wire `value_type` identifier (matches the `value_type` of online `set_blackboard`).
    fn type_name(&self) -> &str;
    /// Encodes `view` as JSON; returns `None` if the type is not recognized.
    fn encode(&self, view: &ValueView) -> Option<Value>;
    /// Writes through `Tree::set_blackboard` (notifies observers on the tree).
    fn set_blackboard(&self, tree: &mut Tree, key: &str, value: &Value) -> Result<(), String>;
    /// Writes through the tracked blackboard guard (which emits the observer event) and returns the
    /// same event for local no-observer fallback handling.
    fn set_in_blackboard(
        &self,
        blackboard: &mut BlackboardMut<'_>,
        key: &str,
        value: &Value,
    ) -> Result<ObserverEvent, String>;
}

/// Generic serde JSON-based [`MonitorValueCodec`]; the type name is `std::any::type_name::<T>()`.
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
        blackboard: &mut BlackboardMut<'_>,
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
