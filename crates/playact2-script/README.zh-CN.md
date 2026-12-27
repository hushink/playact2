# playact2-script

`playact2` 的脚本表达式引擎与节点 crate，提供基于 [Rhai](https://rhai.rs) 的脚本语言、黑板适配、脚本动作/条件节点、XML 前后置条件编译与可配置 `TestNode`。

[![CI](https://github.com/hushink/playact2/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/hushink/playact2/actions/workflows/ci.yml)
[![crates.io 版本](https://img.shields.io/crates/v/playact2-script.svg)](https://crates.io/crates/playact2-script)
[![docs.rs](https://docs.rs/playact2-script/badge.svg)](https://docs.rs/playact2-script)
[![许可证：Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](https://github.com/hushink/playact2/blob/main/LICENSE)

[English](https://github.com/hushink/playact2/blob/main/crates/playact2-script/README.md) | 简体中文

[仓库总览](https://github.com/hushink/playact2/blob/main/README.zh-CN.md) · [核心 crate](https://github.com/hushink/playact2/blob/main/crates/playact2/README.zh-CN.md) · [脚本设计文档](https://github.com/hushink/playact2/blob/main/docs/design/scripting.zh-CN.md) · [前后置条件](https://github.com/hushink/playact2/blob/main/docs/design/conditions.zh-CN.md) · [TestNode](https://github.com/hushink/playact2/blob/main/docs/design/test-node.zh-CN.md)

## 安装与快速开始

前置条件：Rust 1.95 或更新版本（edition 2024）。

从 crates.io 引入：

```bash
cargo add playact2 playact2-script
```

在 `seq()` 中使用 `ScriptNode` 写入黑板、用 `ScriptConditionNode` 读取枚举常量与黑板变量：

```rust
use std::sync::Arc;

use playact2::{Blackboard, Key, NodeState, TreeBuilder, node, seq};
use playact2_script::{ScriptConditionNode, ScriptEnums, ScriptNode};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let enums = Arc::new(
        ScriptEnums::new()
            .with_enum("BATT", 1)
            .with_enum("CONTROLLER", 2),
    );

    let mut bb = Blackboard::new();
    bb.set(&Key::<i64>::new("count"), 4)?;
    bb.set(&Key::<i64>::new("device"), 1)?;

    let script =
        ScriptNode::new("count += 1; let label = \"count=\" + count")?.with_enums(Arc::clone(&enums));
    let condition = ScriptConditionNode::new("device == BATT")?.with_enums(enums);

    let mut tree = TreeBuilder::new()
        .with_blackboard(bb)
        .build(seq().child(node(script)).child(node(condition)))?;
    assert_eq!(tree.tick_once()?, NodeState::Success);
    assert_eq!(tree.blackboard().get(&Key::<i64>::new("count"))?, Some(5));
    assert_eq!(
        tree.blackboard().get(&Key::<String>::new("label"))?,
        Some("count=5".to_string())
    );
    Ok(())
}
```

在仓库根目录运行示例：

```bash
cargo run -p playact2-script --example script_nodes
```

## 能力概览

- **表达式引擎**：原生 Rhai 语法（`let`/`const` 声明、`=` 与复合赋值、算术/位运算/比较/逻辑运算符、`if` 表达式、`while`/`for` 循环、函数、数组/映射、`//` 与 `/* ... */` 注释）。字符串使用双引号；Rhai 的 `true`/`false` 在 `ScriptValue` 边界映射为 `Int(1)`/`Int(0)`；上游 `@key` 根黑板前缀可接受，在共享黑板上解析为普通键 `key`。
- **playact2 绑定**：脚本中引用的变量会从 `ScriptEnv`（含强类型黑板条目）与枚举常量预加载；新增或修改的变量通过 `ScriptEnv::set` 写回。未知函数回退到 `ScriptEnv::call_function` / `ScriptFunctions`。
- **函数与枚举**：内置 `abs`、`min`、`max`、`int`、`double`、`string`；`ScriptFunctions` / `ScriptEnv::call_function` 支持共享自定义函数；`ScriptEnums` 提供枚举常量表。
- **节点与工厂集成**：`ScriptNode`、`ScriptConditionNode`、`PreconditionNode`、`TestNode`/`TestNodeConfig`；`ScriptFactoryExt` 便捷注册与 TestNode JSON 替换规则。脚本写入通过受控的 `BlackboardMut` 守卫进行，每次赋值立即发出黑板观察者事件（独立使用的 `BlackboardEnv::new(&mut Blackboard)` 仍为 `take_changes()` 记录变更）。
- **前后置条件**：`ScriptConditionCompiler` 将 XML 条件属性（`_failureIf`、`_successIf`、`_skipIf`、`_while`、`_onlyIf`、`_onStart`、`_onSuccess`、`_onFailure`、`_onHalted`、`_post`）编译为 Guard/Hook；在 `playact2-xml` 中通过 `XmlLoader::with_script_conditions()` 启用。
- **调试检查点 / 脚本断点**：脚本执行通过 `ScriptEnv::script_breakpoint` 上报逐行检查点（默认空实现）；`ScriptNode`/`ScriptConditionNode` 将其转发到 `NodeContext::script_breakpoint` → `Observer::on_script_breakpoint`，支持 Monitor 的 `script_line` 断点在脚本求值中按行暂停/恢复（Rhai debugger 行断点；返回错误会中止求值）。
- **边界**：已存在的黑板条目类型保持不变；Rhai 引擎限制为源码 256 KiB、字符串 64 KiB、表达式深度 64/32、调用层级 32、操作数 10,000、变量 256、函数 64、数组/映射条目 4,096。

## 相关文档与许可

完整语法与案例见[使用指南](https://github.com/hushink/playact2/blob/main/docs/usage.zh-CN.md)第 12 节；XML 集成见[XML 加载器文档](https://github.com/hushink/playact2/blob/main/docs/design/xml-loader.zh-CN.md)。

Apache-2.0 许可，详见 [LICENSE](https://github.com/hushink/playact2/blob/main/LICENSE) 与 [NOTICE](https://github.com/hushink/playact2/blob/main/NOTICE)。
