//! 黑板键：类型化 key（运行时名称 + 编译期类型）。

use std::borrow::Cow;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;

/// 黑板键：运行时名称 + 编译期类型 `T`。
///
/// 同名但不同类型的 `Key` 是不同类型，传给黑板/端口时由编译器拒绝：
///
/// ```compile_fail
/// use playact2::{Blackboard, Key};
///
/// let bb = Blackboard::new();
/// let _: Result<Option<f64>, _> = bb.get(&Key::<u32>::new("count"));
/// ```
pub struct Key<T: 'static> {
    name: Cow<'static, str>,
    _marker: PhantomData<fn() -> T>,
}

impl<T: 'static> Key<T> {
    /// 以名称创建 key（接受 `&'static str` 或 `String` 等）。
    pub fn new(name: impl Into<Cow<'static, str>>) -> Self {
        Self {
            name: name.into(),
            _marker: PhantomData,
        }
    }

    /// 运行时名称。
    pub fn name(&self) -> &str {
        &self.name
    }
}

impl<T: 'static> Clone for Key<T> {
    fn clone(&self) -> Self {
        Self {
            name: self.name.clone(),
            _marker: PhantomData,
        }
    }
}

impl<T: 'static> PartialEq for Key<T> {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
    }
}

impl<T: 'static> Eq for Key<T> {}

impl<T: 'static> Hash for Key<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.name.hash(state);
    }
}

impl<T: 'static> fmt::Debug for Key<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Key")
            .field("name", &self.name)
            .field("type", &std::any::type_name::<T>())
            .finish()
    }
}
