//! playact2-script: Rhai-backed scripting engine, blackboard adapter, and `Script` / `ScriptCondition` nodes.
//!
//! Scripts use native Rhai syntax; `let`/`const` declare variables, assignments (`=`, `+=`, ...) update them,
//! strings use double quotes, booleans map to `Int(0/1)` at the `ScriptValue` boundary, and comments use
//! `//` / `/* ... */`. Playact2 bindings:
//! - Variables referenced by the script are preloaded from `ScriptEnv` (including blackboard entries) and enum
//!   constants (`ScriptEnv::get_enum`), then changed/new variables are written back through `ScriptEnv::set`;
//! - Unknown functions fall back to `ScriptEnv::call_function` (or the bound `ScriptFunctions` table);
//! - Built-in helpers: `abs(x)`, `min(a,b)`, `max(a,b)`, `int(x)`, `double(x)`, `string(x)`;
//! - Runaway scripts are bounded by Rhai limits (64/32 expression depth, 32 call levels, 10,000 operations,
//!   64 KiB string size, 4,096 array/map entries, 256 variables, 64 functions, and a 256 KiB source cap).

mod conditions;
mod enums;
mod env;
mod error;
mod factory_ext;
mod functions;
mod nodes;
mod script;
mod substitution;
mod test_node;
mod value;

pub use conditions::{ScriptConditionCompiler, ScriptConditionCompilerWithEnums};
pub use enums::ScriptEnums;
pub use env::{BlackboardEnv, ScriptEnv};
pub use error::ScriptError;
pub use factory_ext::ScriptFactoryExt;
pub use functions::ScriptFunctions;
pub use nodes::{PreconditionNode, ScriptConditionNode, ScriptNode};
pub use script::{Script, eval_script, validate_script};
pub use test_node::{TestNode, TestNodeConfig};
pub use value::ScriptValue;

/// Parses a script (convenience function for `Script::parse`).
pub fn parse_script(source: &str) -> Result<Script, ScriptError> {
    Script::parse(source)
}
