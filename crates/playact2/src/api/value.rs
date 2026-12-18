//! Read-only type-erased value view.

use std::any::{Any, TypeId};
use std::fmt;
use std::sync::Arc;

/// Type-erased immutable value view (shared by blackboard entries and observer events).
#[derive(Clone)]
pub struct ValueView {
    value: Arc<dyn Any + Send + Sync>,
    type_id: TypeId,
    type_name: &'static str,
}

impl ValueView {
    /// Wraps an arbitrary value.
    pub fn new<T: Send + Sync + 'static>(value: T) -> Self {
        Self {
            value: Arc::new(value),
            type_id: TypeId::of::<T>(),
            type_name: std::any::type_name::<T>(),
        }
    }

    /// Reads as the original type; returns `None` on type mismatch.
    pub fn downcast_ref<T: 'static>(&self) -> Option<&T> {
        self.value.downcast_ref::<T>()
    }

    /// Whether it holds type `T`.
    pub fn is<T: 'static>(&self) -> bool {
        self.type_id == TypeId::of::<T>()
    }

    /// Whether the two views hold exactly the same Rust type (determined by `TypeId`).
    pub fn is_same_type(&self, other: &Self) -> bool {
        self.type_id == other.type_id
    }

    /// Concrete Rust type name of the value.
    pub fn type_name(&self) -> &'static str {
        self.type_name
    }
}

impl fmt::Debug for ValueView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("ValueView").field(&self.type_name).finish()
    }
}
