# playact2-lint

`playact2` 行为树 XML 的 lint 工具。`playact2-xml` 负责硬性加载与 `verify_xml` 校验；`playact2-lint` 提供带规则 ID、严重级别、源码位置与修复提示的语义/结构/风格诊断，并附带可选 CLI。

[![CI](https://github.com/hushink/playact2/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/hushink/playact2/actions/workflows/ci.yml)
[![crates.io 版本](https://img.shields.io/crates/v/playact2-lint.svg)](https://crates.io/crates/playact2-lint)
[![docs.rs](https://docs.rs/playact2-lint/badge.svg)](https://docs.rs/playact2-lint)
[![许可证：Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](https://github.com/hushink/playact2/blob/main/LICENSE)

[English](https://github.com/hushink/playact2/blob/main/crates/playact2-lint/README.md) | 简体中文

[仓库总览](https://github.com/hushink/playact2/blob/main/README.zh-CN.md) · [核心 crate](https://github.com/hushink/playact2/blob/main/crates/playact2/README.zh-CN.md) · [XML crate](https://github.com/hushink/playact2/blob/main/crates/playact2-xml/README.zh-CN.md)

## 安装

前置条件：Rust 1.95 或更新版本（edition 2024）。

安装 CLI：

```bash
cargo install playact2-lint
```

或作为库引入：

```bash
cargo add playact2-lint
```

## CLI

```bash
playact2-lint tree.xml
playact2-lint --deny-warnings --disable unnamed-composite tree.xml
playact2-lint --format json tree.xml
playact2-lint --list-rules
```

选项：

- `--format <text|json>`：输出格式（默认 `text`）；JSON 结构：`{"files":[{"path":"...","diagnostics":[...]}]}`
- `--disable <RULE>[,<RULE>...]`：禁用规则（可重复）
- `--deny-warnings`：存在 warning 时退出码为 1
- `--list-rules`：打印规则列表
- `-h`、`--help`：打印用法

退出码：`0` 干净（无 error；未启用 `--deny-warnings` 时允许 warning），`1` 存在 lint error（或启用 `--deny-warnings` 时存在 warning），`2` 用法或 I/O 错误。

## 库 API

```rust
use playact2_lint::{lint_xml, Linter};

let report = lint_xml(r#"<root PLAYACT_format="1" main_tree_to_execute="Main">
  <BehaviorTree ID="Main">
    <Sequence name="root">
      <AlwaysFailure name="stop"/>
      <AlwaysSuccess name="unreachable"/>
    </Sequence>
  </BehaviorTree>
</root>"#);
assert!(report.warnings().any(|d| d.rule == "unreachable-sibling"));
println!("{}", report.render(Some("tree.xml")));

let linter = Linter::new().with_disabled_rule("unnamed-composite");
let report = linter.lint_xml("<root PLAYACT_format=\"1\"/>");
```

`Linter::new()` 注册内置节点；可用 `Linter::with_factory(factory)` 解析自定义节点 kind，用 `Linter::with_config(LintConfig::new().disable(...))` 配置规则；`Linter::lint_file(path) -> io::Result<LintReport>` 读取文件。

## 规则

| 规则 | 级别 | 含义 |
|---|---|---|
| `xml-parse-error` | Error | XML 非良构或超出解析限制 |
| `root-format` | Error | 根元素必须为 `<root PLAYACT_format="1">` |
| `invalid-node` | Error | 节点语法非法（显式节点标签缺少 ID / SubTree 缺少 ID） |
| `invalid-child-count` | Error | 子节点数量违反节点类别或内置规则（Sequence、Decorator、IfThenElse、SwitchN、TryCatch、Finally、自定义 model、BehaviorTree 根数量） |
| `duplicate-tree-id` | Error | `<BehaviorTree ID>` 重复 |
| `duplicate-model-id` | Error | `<TreeNodesModel>` 节点 ID 重复 |
| `impossible-threshold` | Error | `Parallel`/`ParallelAll` 阈值无法由子节点数量满足（负阈值按运行时相同规则解析） |
| `undefined-main-tree` | Error | `main_tree_to_execute` 指向不存在的树（文档含 `<include>` 时跳过） |
| `duplicate-sibling-name` | Warning | 兄弟节点实例名相同（或默认节点标签相同），导致完整路径歧义 |
| `unreachable-sibling` | Warning | 位于恒定失败子节点（`Sequence` 族）或恒定成功子节点（`Fallback` 族）之后的兄弟节点不可达；恒定节点包括 `AlwaysSuccess`/`AlwaysFailure`、`Inverter`、`ForceSuccess`、`ForceFailure` |
| `undefined-subtree` | Warning | `<SubTree ID>` 在当前文档中没有对应 `<BehaviorTree>`（文档含 `<include>` 时跳过） |
| `deprecated-node` | Warning | 使用已弃用节点（`ConsumeQueue`） |
| `duplicate-switch-case` | Warning | `SwitchN` 存在重复 case 值 |
| `unnamed-composite` | Info | 组合/装饰节点没有显式 `name` 属性 |
| `redundant-single-child-composite` | Info | 单子节点的 `Sequence`/`Fallback`/响应式/异步组合节点可直接替换为子节点 |
| `double-inverter` | Info | 嵌套 `Inverter` 相互抵消 |
| `unused-tree` | Info | `BehaviorTree` 既不是 `main_tree_to_execute` 也未被任何 `<SubTree>` 引用（需存在 `main_tree_to_execute`） |

说明：

- 节点类别来自内置 factory 与 `<TreeNodesModel>` 声明；未知自定义节点会被类别相关规则跳过，而不会报为未知节点。
- linter 不解析 `<include>` 文件；存在 `<include>` 时跳过跨文件树/子树检查。
- 不展开 `<SubTree>` 端口重映射，也不求值脚本/前后置条件属性；完整加载语义请使用 `playact2-xml` 的 loader 与 `verify_xml`。

## 相关文档与许可

参见[使用指南](https://github.com/hushink/playact2/blob/main/docs/usage.zh-CN.md)第 9 节与 [XML 设计文档](https://github.com/hushink/playact2/blob/main/docs/design/xml-loader.zh-CN.md)。

Apache-2.0 许可，详见 [LICENSE](https://github.com/hushink/playact2/blob/main/LICENSE) 与 [NOTICE](https://github.com/hushink/playact2/blob/main/NOTICE)。
