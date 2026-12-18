# 安全策略 / Security Policy

## 报告漏洞 / Reporting a vulnerability

请不要在公开 issue 中披露安全漏洞。请通过 GitHub 的私下漏洞报告渠道提交：

- <https://github.com/hushink/playact2/security/advisories/new>

请尽量包含：受影响的 crate 与版本、复现步骤或 PoC、影响评估，以及可选的修复建议。
维护者会在收到报告后确认并协调披露时间。

Please do not disclose security vulnerabilities in public issues. Report them privately via
GitHub Security Advisories at <https://github.com/hushink/playact2/security/advisories/new>.
Include the affected crate/version, reproduction steps or a PoC, impact, and any suggested fix.

## 支持范围 / Supported versions

项目当前处于 `0.x` 开发阶段；安全修复仅保证应用到默认分支 `main` 上的最新代码与后续发布版本。

The project is in `0.x` development; security fixes are provided for the latest `main`
branch and subsequent releases.

## 安全模型要点 / Security model notes

- 核心库不进行网络 I/O；监控服务器非 loopback 地址强制 token，支持 TLS/mTLS 与 Origin 校验。
- XML/配置/脚本加载器对输入大小、嵌套深度、token/节点数量等设置上限；`<include>` 限制在基准目录内。
- 日志与回放文件读取有大小上限，原子写入避免截断损坏。
- 依赖许可证、漏洞公告与来源由 `cargo-deny` 与 `cargo-about` 在 CI 中检查。

- The core library performs no network I/O; the monitor server requires a token on
  non-loopback addresses and supports TLS/mTLS and Origin checks.
- XML/config/script loaders bound input size, nesting depth, and token/node counts; `<include>`
  is confined to the configured base directory.
- Log and replay file reads are size-bounded and writes are atomic to avoid truncation.
- Dependency licenses, advisories, and sources are checked in CI with `cargo-deny` and `cargo-about`.
