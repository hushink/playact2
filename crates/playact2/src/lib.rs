//! playact2：类型安全、接口抽象先行的 Rust 行为树引擎库。
//!
//! 公共抽象契约位于 [`api`]；真实运行时位于 [`Tree`] / [`TreeBuilder`]。

extern crate self as playact2;

pub mod api;
pub mod builtin;
mod runtime;

pub use api::*;
pub use builtin::*;
pub use playact2_macros::BTNode;
pub use runtime::{NodeBuilder, Tree, TreeBuilder, node};
