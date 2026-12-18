//! Blackboard key: a typed key (runtime name + compile-time type).

use std::borrow::Cow;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;

/// Blackboard key: runtime name + compile-time type `T`.
///
/// `Key` values with the same name but different types are distinct types, so the compiler rejects
/// passing them to a blackboard/port:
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
    /// Creates a key from a name (accepts `&'static str`, `String`, etc.).
    pub fn new(name: impl Into<Cow<'static, str>>) -> Self {
        Self {
            name: name.into(),
            _marker: PhantomData,
        }
    }

    /// Runtime name.
    pub fn name(&self) -> &str {
        &self.name
    }
}

/// Resolves upstream's root/global blackboard prefix `@`: playact2 has a single shared blackboard,
/// which is the root, so `@key` and `key` name the same entry.
pub(crate) fn canonical_key(key: &str) -> &str {
    match key.strip_prefix('@') {
        Some(rest) if !rest.is_empty() => rest,
        _ => key,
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
