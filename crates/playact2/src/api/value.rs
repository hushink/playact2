//! 只读类型擦除值视图。

use std::any::{Any, TypeId};
use std::fmt;
use std::sync::Arc;

/// 类型擦除的不可变值视图（黑板块/观察者事件共用）。
#[derive(Clone)]
pub struct ValueView {
    value: Arc<dyn Any + Send + Sync>,
    type_id: TypeId,
    type_name: &'static str,
}

impl ValueView {
    /// 包装一个任意值。
    pub fn new<T: Send + Sync + 'static>(value: T) -> Self {
        Self {
            value: Arc::new(value),
            type_id: TypeId::of::<T>(),
            type_name: std::any::type_name::<T>(),
        }
    }

    /// 以原类型读取，类型不匹配返回 `None`。
    pub fn downcast_ref<T: 'static>(&self) -> Option<&T> {
        self.value.downcast_ref::<T>()
    }

    /// 是否持有类型 `T`。
    pub fn is<T: 'static>(&self) -> bool {
        self.type_id == TypeId::of::<T>()
    }

    /// 两个视图是否持有完全相同的 Rust 类型（按 `TypeId` 判断）。
    pub fn is_same_type(&self, other: &Self) -> bool {
        self.type_id == other.type_id
    }

    /// 值的具体 Rust 类型名。
    pub fn type_name(&self) -> &'static str {
        self.type_name
    }
}

impl fmt::Debug for ValueView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("ValueView").field(&self.type_name).finish()
    }
}
