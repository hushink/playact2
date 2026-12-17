//! playact2-script：脚本表达式引擎（解析/求值/黑板适配）与 `Script` / `ScriptCondition` 节点。
//!
//! 语法参考 BehaviorTree.CPP v4 脚本语言并做了类型安全化收敛：
//! - 字面量：整数（十进制/`0x` 十六进制）、浮点（含指数）、`true`/`false`（求值为 `1`/`0`）、单/双引号字符串（支持 `\\ \' \" \n \r \t \0`、`\xNN` 与 `\u{...}` 转义）；
//! - 语句以 `;` 分隔，最后一条语句的值作为结果；
//! - 赋值：`:=` 创建/更新变量，`=` 与 `+= -= *= /= %= &= |= ^=` 要求变量已存在；
//! - 运算：`+ - * / %`、位运算 `& | ^`（仅整数）、比较 `== != < <= > >=`、逻辑 `&& || !`、三元 `?:`、字符串拼接 `..`；
//! - 内置函数：`abs(x)`、`min(a,b)`、`max(a,b)`、`int(x)`、`double(x)`、`string(x)`；
//! - 注释：`//` 行注释与 `/* ... */` 块注释（未闭合块注释报解析错误）；
//! - 变量类型不可变（与黑板条目类型保持一致）；数值字符串在算术/比较中按数字解析；
//! - 安全限制：嵌套深度 128、运算符数 256。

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

/// 解析脚本（`Script::parse` 的便捷函数）。
pub fn parse_script(source: &str) -> Result<Script, ScriptError> {
    Script::parse(source)
}
