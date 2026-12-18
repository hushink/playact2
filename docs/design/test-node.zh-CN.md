# TestNode（可配置测试/模拟动作节点）

[English](test-node.md) | 简体中文

`playact2-script::TestNode` 对应上游 `TestNode`：一个可通过配置决定返回状态、执行完成脚本并可选异步延迟的 Action 节点，
适合在测试或原型中用 `<TestNode/>` / `TestNode::new(..)` 模拟节点行为。依赖脚本引擎，因此位于可选 crate `playact2-script`。

## 配置：`TestNodeConfig`

| 字段 | 默认值 | 说明 |
|---|---|---|
| `return_status: Status` | `Success` | 未设置 `return_status_script` 时的完成状态 |
| `return_status_script: Option<String>` | `None` | 完成时求值脚本决定状态（优先于 `return_status`） |
| `success_script: Option<String>` | `None` | 完成状态为 `Success` 时执行 |
| `failure_script: Option<String>` | `None` | 完成状态为 `Failure` 时执行 |
| `post_script: Option<String>` | `None` | 任意完成状态后执行（在 success/failure 脚本之后） |
| `async_delay_msec: u64` | `0` | 大于 0 时异步等待毫秒数（使用注入的 `Clock`） |

链式构建器：`TestNodeConfig::new(status)`、`with_return_status_script`、`with_success_script`、
`with_failure_script`、`with_post_script`、`with_async_delay_msec`；空字符串脚本视为未设置。

## 节点行为

- `TestNode::new(config) -> Result<Self, ScriptError>` 在构造期编译所有脚本（语法错误立即返回）。
- `.with_enums(Arc<ScriptEnums>)` 绑定节点自身枚举表。
- 异步延迟（`async_delay_msec > 0`）：
  - 首次 tick 记录当前 `ctx.clock().now()` 并返回 `Running`（不创建后台线程）；
  - 后续 tick 若经过时间不足延迟返回 `Running`；
  - 达到/超过延迟后清除等待状态并进入完成流程（执行脚本并返回状态）；
  - `halt` 清除等待状态；下次 tick 重新开始计时；
  - 完成后再次 tick 是一次新激活，重新开始等待与执行脚本。
- 完成流程：
  1. 若设置 `return_status_script`，在其求值环境中追加状态别名并求值；否则使用 `return_status`；
  2. 状态为 `Success` 时执行 `success_script`；为 `Failure` 时执行 `failure_script`（`Skipped`/`Running` 均不执行）；
  3. 若设置 `post_script`，在完成脚本之后执行；
  4. 返回最终状态。
- 脚本求值错误返回 `NodeError`（`script error: ...`）；返回状态非法时返回明确错误信息。

## `return_status_script` 的取值规则

求值环境 = 节点自身枚举表 + 状态别名（别名覆盖同名自定义枚举）：
`IDLE=0`、`RUNNING=1`、`SUCCESS=2`、`FAILURE=3`、`SKIPPED=4`（与上游 `NodeStatus` 数值一致）。

- `Int(n)`：`1` → `Running`，`2` → `Success`，`3` → `Failure`，`4` → `Skipped`；`0` 或其他值报
  `TestNode return_status_script resolved to invalid status (integer value: n)`。
- `String(s)`：仅接受 `"RUNNING"` / `"SUCCESS"` / `"FAILURE"` / `"SKIPPED"`（`"IDLE"` 等非法值报错）。
- `Double`：报 `TestNode return_status_script must evaluate to a NodeStatus-compatible value`。

完成脚本（`success_script` / `failure_script` / `post_script`）**只使用节点自身枚举表**，不包含状态别名
（与上游一致：避免黑板上名为 `SUCCESS` 等的变量被状态别名遮蔽；脚本中引用未定义的状态名会报未知变量。）

## 注册与 XML

`TestNode` 实现 `NodeManifest`（名称 `TestNode`、Action、无端口）、`Default`（默认返回 `Success`）与 `FromPortValues`：

```rust
use playact2::Factory;
use playact2_script::{TestNode, TestNodeConfig};

let mut factory = Factory::new();
factory.register_ports::<TestNode>()?;   // <TestNode/> 使用默认 Success

// 需要自定义行为时可用 register_builder 注册捕获配置的构建函数：
let config = TestNodeConfig::new(playact2::Status::Failure)
    .with_post_script("count += 1");
factory.register_ports_builder(TestNode::MANIFEST, move |_| {
    Ok(Box::new(TestNode::new(config.clone()).unwrap()))
})?;
```

## JSON 替换规则（`TestNodeConfigs` + `SubstitutionRules`）

`ScriptFactoryExt::load_test_node_substitutions(json)` 解析 BT.CPP 兼容 JSON，并在 `Factory` 上注册节点替换规则；
`load_test_node_substitutions_with_enums(json, enums)` 额外让替换生成的 `TestNode` 共享给定 `ScriptEnums`。

```json
{
  "TestNodeConfigs": {
    "SuccessMock": {
      "return_status": "SUCCESS",
      "post_script": "let observed = 42",
      "async_delay": 5
    },
    "ConditionalMock": {
      "return_status_script": "if mock_should_fail != 0 { FAILURE } else { SUCCESS }",
      "failure_script": "let branch = \"failure\""
    }
  },
  "SubstitutionRules": {
    "mock_ok": "SuccessMock",
    "mock_script": "ConditionalMock",
    "action_to_replace": "AlwaysSuccess"
  }
}
```

- `TestNodeConfigs` 可省略/为空；每个配置必须提供 `return_status`（`SUCCESS`/`FAILURE`/`RUNNING`/`SKIPPED`）
  或非空 `return_status_script`；`async_delay` 必须是非负整数且不超过 `u32::MAX`；脚本在加载时校验语法。
- `SubstitutionRules` 必填，键为 filter，值为目标名：目标在当前 `TestNodeConfigs` 中时替换为对应配置的 `TestNode`，
  否则视为已注册节点类型名（替换时按目标 manifest 过滤原端口，未注册目标在实例化时报错）。
- filter 匹配节点实例名、注册名（ID）或带 `*`/`?` 通配符的完整路径（按规则添加顺序取第一条）。
- 替换节点须与原节点同 `NodeKind`，或为 `Action`/`Condition` 叶节点（此时不构建原节点子节点）；
  `SubTreeRef` 仅支持替换为 `Action`/`Condition`（`TestNode` 可替换子树包装节点，跳过子树展开）；不兼容类型在实例化时报错。
- 所有注册与替换规则由核心 `Factory::add_node_substitution` / `add_node_type_substitution` /
  `clear_node_substitutions` 提供；脚本 crate 只是 JSON 规则的前端。

## 与上游差异

- 上游 `TestNodeConfig` 支持任意 C++ `complete_func` 闭包与后台 `TimerQueue`；本实现以脚本 + 注入 `Clock`
  的同步延迟代替（确定性测试友好，无后台线程/唤醒信号），闭包可读性由脚本或自定义节点替代。
- 替换规则通过核心 `Factory` 规则实现并可在脚本 crate 加载 BT.CPP JSON；上游 `complete_func` 与额外 `other_attributes` 不移植。
- 上游 `TestNode` 为内部测试节点，不默认注册；本实现同样不加入 `register_builtins`，需要时显式 `register_ports::<TestNode>()`。

## 测试

`crates/playact2-script/tests/test_node.rs`（5 个）：manifest/注册/默认状态、成功/失败/后置脚本条件执行、
`return_status_script` 枚举/状态名/数值/别名覆盖与完成脚本枚举隔离、脚本解析与非法返回状态错误、
基于 `Clock` 的异步延迟多次激活与 `halt` 重置。
`crates/playact2-script/tests/test_node_substitution.rs`（4 个）：JSON 配置替换（返回状态、完成脚本、条件脚本、
异步延迟、字符串节点类型替换）、无 `TestNodeConfigs` 的字符串规则、非法 JSON/配置/延迟/脚本/深层嵌套校验、
共享枚举与 `SubTreeRef` 替换、黑板同名状态键读取。
`crates/playact2/tests/node_substitution.rs`（4 个）：核心替换规则按实例名/注册名/通配路径匹配、节点类型替换端口过滤与目标缺失、
不兼容类型拒绝、`SubTreeRef` 替换与清除规则恢复。
