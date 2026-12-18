//! Extension point for JSONL log encoding of custom blackboard values.

use std::marker::PhantomData;

use playact2::ValueView;
use serde::Serialize;

/// Encodes a blackboard value into its JSON representation in the log; returns `None` if the type is not recognized.
pub trait LogValueCodec: Send + Sync {
    fn encode(&self, view: &ValueView) -> Option<serde_json::Value>;
}

/// Generic serde JSON-based [`LogValueCodec`].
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
