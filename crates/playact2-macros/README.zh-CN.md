# playact2-macros

`playact2` 的过程宏 crate，提供 `#[derive(BTNode)]`，根据结构体字段生成节点清单（`NodeManifest`）、`Default` 与 `FromPortValues` 实现。

[![CI](https://github.com/hushink/playact2/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/hushink/playact2/actions/workflows/ci.yml)
[![crates.io 版本](https://img.shields.io/crates/v/playact2-macros.svg)](https://crates.io/crates/playact2-macros)
[![docs.rs](https://docs.rs/playact2-macros/badge.svg)](https://docs.rs/playact2-macros)
[![许可证：Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](https://github.com/hushink/playact2/blob/main/LICENSE)

[English](https://github.com/hushink/playact2/blob/main/crates/playact2-macros/README.md) | 简体中文

[仓库总览](https://github.com/hushink/playact2/blob/main/README.zh-CN.md) · [核心 crate](https://github.com/hushink/playact2/blob/main/crates/playact2/README.zh-CN.md) · [使用指南](https://github.com/hushink/playact2/blob/main/docs/usage.zh-CN.md)

## 安装

前置条件：Rust 1.95 或更新版本（edition 2024）。

通常无需直接依赖本 crate：`playact2` 已重导出 `BTNode`，引入 `playact2` 后直接 `use playact2::BTNode;` 或 `use playact2::*;` 即可。只有单独使用过程宏 crate 时才需要直接引入：

```bash
cargo add playact2 playact2-macros
```

## 使用方式

```rust
use playact2::*;

#[derive(BTNode)]
#[node(name = "MoveTo", kind = "action", description = "Move to a target")]
struct MoveTo {
    #[port(input, required = true, description = "Target id")]
    target: Input<u32>,
    #[port(output)]
    done: Output<bool>,
}

impl Node for MoveTo {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let target = self.target.get(ctx)?;
        self.done.set(ctx, target > 0)?;
        Ok(Status::Success)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}
```

支持完整的可运行示例见 `playact2`：

```bash
cargo run -p playact2 --example quick_start
```

## 属性

容器属性 `#[node(...)]`：

| 选项 | 说明 |
|---|---|
| `name = "..."` | 在工厂、XML 与配置中注册的节点名 |
| `kind = "action\|condition\|control\|decorator"` | 写入清单的节点类别；必须与 `Node::kind()` 返回值一致（选择方式见使用指南 4.1 节） |
| `description = "..."` | 写入 `TreeNodesModel` 的描述 |

端口字段属性 `#[port(...)]`：

| 选项 | 说明 |
|---|---|
| `input` / `output` / `inout` | 端口方向（三选一，必填） |
| `required = true\|false` | 是否必填，默认 `true` |
| `default = "..."` | 默认值（仅用于 input/inout 端口；output 端口编译期拒绝） |
| `description = "..."` | 端口描述 |
| `convertible` | 允许字符串端口转换 |

> `#[derive(BTNode)]` 只生成清单中的 `kind`，不会实现 `Node`；手写 `impl Node::kind()` 必须返回对应的 `NodeKind`。`Action` / `Condition` / `Decorator` / `Control` 的选择指南见[使用指南 4.1 节](https://github.com/hushink/playact2/blob/main/docs/usage.zh-CN.md#41-自定义节点的-nodekind-选择)。

## 文档与许可

使用示例见[使用指南](https://github.com/hushink/playact2/blob/main/docs/usage.zh-CN.md)第 4 节；抽象契约见[核心抽象层文档](https://github.com/hushink/playact2/blob/main/docs/design/milestone-1-abstractions.zh-CN.md)。

Apache-2.0 许可，详见 [LICENSE](https://github.com/hushink/playact2/blob/main/LICENSE) 与 [NOTICE](https://github.com/hushink/playact2/blob/main/NOTICE)。
