English | [简体中文](pull_request_template.zh-CN.md)

## Summary

<!-- Describe what changed, why, and any scope intentionally left out. -->

## Related issue

Closes #

<!-- Explain if there is no related issue; use Refs #123 when linking without closing. -->

## Affected area

<!-- Check affected crates; describe downstream impact if workspace dependencies, features, or public contracts changed. -->

- [ ] `playact2` (core API / runtime / built-in nodes)
- [ ] `playact2-macros`
- [ ] `playact2-xml`
- [ ] `playact2-config`
- [ ] `playact2-script`
- [ ] `playact2-monitor`
- [ ] `playact2-logger`
- [ ] Documentation / examples / CI

## Type of change

<!--
Use Conventional Commits (for example feat(xml): ..., fix(runtime): ...).
release-plz derives versions and CHANGELOG from commit types and scopes; do not edit version numbers or CHANGELOG.md manually.
-->

- [ ] Bug fix (fix)
- [ ] Feature or node support (feat)
- [ ] Documentation (docs)
- [ ] Refactor or maintenance (refactor / chore / ci)
- [ ] Breaking change

## Public API and SemVer impact

<!-- Complete when public APIs or breaking changes are involved; delete this section for purely internal changes. -->

- Changed public APIs:
- SemVer impact: <!-- patch / minor / major / no public API change -->
- Breaking changes and migration: <!-- Also describe behavior incompatibilities under 0.x -->

## Verification

<!-- Provide reproducible commands or manual scenarios; do not only write "tests pass". -->

```bash
cargo test --workspace --all-features
```

- Example or manual scenario: <!-- For example changes, list the cargo run command and observed result -->

<!-- Covered by CI: the License compliance workflow checks dependency licenses/sources and that LICENSE/NOTICE match Cargo.lock; no need to duplicate that checklist item here. -->

## Checklist

- [ ] Added or updated tests covering this behavior change.
- [ ] Updated related rustdoc, crate README, `docs/`, or examples.
- [ ] Confirmed commits, logs, and test data contain no secrets, tokens, or personal information.
