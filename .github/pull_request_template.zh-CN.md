[English](pull_request_template.md) | 简体中文

## 摘要

<!-- 说明改了什么、为什么，以及有意不包含的范围。 -->

## 关联 Issue

Closes #

<!-- 无对应 issue 时说明原因；仅关联但不关闭 issue 时使用 Refs #123。 -->

## 影响范围

<!-- 勾选受影响的 crate；若改变了 workspace 内部依赖、feature 或公共契约，请说明下游影响。 -->

- [ ] `playact2`（核心 API / 运行时 / 内置节点）
- [ ] `playact2-macros`
- [ ] `playact2-xml`
- [ ] `playact2-config`
- [ ] `playact2-script`
- [ ] `playact2-monitor`
- [ ] `playact2-logger`
- [ ] 文档 / 示例 / CI

## 变更类型

<!--
提交信息请遵循 Conventional Commits（如 feat(xml): ...、fix(runtime): ...）。
release-plz 会根据提交类型与 scope 生成版本和 CHANGELOG，无需手动修改版本号或 CHANGELOG.md。
-->

- [ ] 缺陷修复（fix）
- [ ] 新功能或节点支持（feat）
- [ ] 文档（docs）
- [ ] 重构或维护（refactor / chore / ci）
- [ ] 破坏性变更

## 公开 API 与 SemVer 影响

<!-- 涉及公开 API 或破坏性变更时填写；纯内部改动可删除本段。 -->

- 变更的公开 API：
- SemVer 影响：<!-- patch / minor / major / 无公开 API 变更 -->
- 破坏性变更与迁移方式：<!-- 0.x 下的行为不兼容也请明确说明 -->

## 验证

<!-- 写出可复现的命令或手动场景，不要只写“测试通过”。 -->

```bash
cargo test --workspace --all-features
```

- 示例或手动场景：<!-- 如改动示例，列出 cargo run 命令及观察到的结果 -->

<!-- CI 已覆盖：License compliance 工作流会检查依赖许可证/来源策略，以及 LICENSE/NOTICE 是否与 Cargo.lock 一致，无需在此重复勾选。 -->

## 检查清单

- [ ] 已添加或更新测试覆盖本次行为变更。
- [ ] 已更新相关的 rustdoc、crate README、`docs/` 或示例。
- [ ] 已确认提交内容、日志与测试数据不包含密钥、令牌或个人信息。
