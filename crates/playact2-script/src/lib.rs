//! playact2-script: script expression engine (parsing/evaluation/blackboard adapter) and `Script` / `ScriptCondition` nodes.
//!
//! Syntax follows the BehaviorTree.CPP v4 script language with type-safety tightening:
//! - Literals: integers (decimal/`0x` hex), floats (including exponents), `true`/`false` (evaluate to `1`/`0`), single/double-quoted strings (supporting `\\ \' \" \n \r \t \0`, `\xNN`, and `\u{...}` escapes);
//! - Statements are separated by `;`; the last statement's value is the result;
//! - Assignment: `:=` creates/updates a variable, while `=` and `+= -= *= /= %= &= |= ^=` require the variable to already exist;
//! - Operators: `+ - * / %`, bitwise `& | ^` (integers only), comparisons `== != < <= > >=`, logical `&& || !`, ternary `?:`, string concatenation `..`;
//! - Built-in functions: `abs(x)`, `min(a,b)`, `max(a,b)`, `int(x)`, `double(x)`, `string(x)`;
//! - Comments: `//` line comments and `/* ... */` block comments (unclosed block comments produce a parse error);
//! - Variable types are immutable (consistent with blackboard entry types); numeric strings are parsed as numbers in arithmetic/comparisons;
//! - Safety limits: nesting depth 128, operator count 256.

mod conditions;
mod enums;
mod env;
mod error;
mod eval;
mod factory_ext;
mod functions;
mod nodes;
mod parser;
mod substitution;
mod test_node;
mod value;

pub use conditions::{ScriptConditionCompiler, ScriptConditionCompilerWithEnums};
pub use enums::ScriptEnums;
pub use env::{BlackboardEnv, ScriptEnv};
pub use error::ScriptError;
pub use eval::eval_script;
pub use factory_ext::ScriptFactoryExt;
pub use functions::ScriptFunctions;
pub use nodes::{PreconditionNode, ScriptConditionNode, ScriptNode};
pub use parser::{Script, validate_script};
pub use test_node::{TestNode, TestNodeConfig};
pub use value::ScriptValue;

/// Parses a script (convenience function for `Script::parse`).
pub fn parse_script(source: &str) -> Result<Script, ScriptError> {
    Script::parse(source)
}
