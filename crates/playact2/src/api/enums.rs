//! Enum constant table abstraction used by nodes such as `Switch`.

/// Read-only enum constant table mapping registered enum names to integer values.
pub trait EnumTable: Send + Sync {
    fn lookup(&self, name: &str) -> Option<i64>;
}
