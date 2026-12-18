//! playact2: a type-safe Rust behavior tree engine library with an abstraction-first interface.
//!
//! Public abstraction contracts live in [`api`]; the concrete runtime lives in [`Tree`] / [`TreeBuilder`].

extern crate self as playact2;

pub mod api;
pub mod builtin;
mod runtime;

pub use api::*;
pub use builtin::*;
pub use playact2_macros::BTNode;
pub use runtime::{NodeBuilder, Tree, TreeBuilder, action_fn, condition_fn, decorator_fn, node};
