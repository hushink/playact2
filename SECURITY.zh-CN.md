# 安全策略

[English](SECURITY.md) | 简体中文

## 报告漏洞

请不要在公开 issue 中披露安全漏洞。请通过 GitHub 的私下漏洞报告渠道提交：

- <https://github.com/hushink/playact2/security/advisories/new>

请尽量包含：受影响的 crate 与版本、复现步骤或 PoC、影响评估，以及可选的修复建议。
维护者会在收到报告后确认并协调披露时间。

## 支持范围

项目当前处于 `0.x` 开发阶段；安全修复仅保证应用到默认分支 `main` 上的最新代码与后续发布版本。

## 安全模型要点

- 核心库不进行网络 I/O；监控服务器非 loopback 地址强制静态 token 或自定义鉴权，支持 TLS/mTLS 与 Origin 校验。
- XML/配置/脚本加载器对输入大小、嵌套深度、token/节点数量等设置上限；`<include>` 限制在基准目录内。
- 日志与回放文件读取有大小上限，原子写入避免截断损坏。
- 依赖许可证、漏洞公告与来源由 `cargo-deny` 与 `cargo-about` 在 CI 中检查。
