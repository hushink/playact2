# Security Policy

English | [简体中文](SECURITY.zh-CN.md)

## Reporting a vulnerability

Please do not disclose security vulnerabilities in public issues. Report them privately via
GitHub Security Advisories at <https://github.com/hushink/playact2/security/advisories/new>.
Include the affected crate/version, reproduction steps or a PoC, impact, and any suggested fix.
Maintainers will acknowledge the report and coordinate disclosure timing.

## Supported versions

The project is in `0.x` development; security fixes are provided for the latest `main`
branch and subsequent releases.

## Security model notes

- The core library performs no network I/O; the monitor server requires a static token or
  custom authenticator on non-loopback addresses and supports TLS/mTLS and Origin checks.
- XML/config/script loaders bound input size, nesting depth, and token/node counts; `<include>`
  is confined to the configured base directory.
- Log and replay file reads are size-bounded and writes are atomic to avoid truncation.
- Dependency licenses, advisories, and sources are checked in CI with `cargo-deny` and `cargo-about`.
