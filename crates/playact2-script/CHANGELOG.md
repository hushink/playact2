# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.0.13](https://github.com/hushink/playact2/compare/playact2-script-v0.0.12...playact2-script-v0.0.13) - 2026-12-27

### Other

- polish root and crate READMEs for crates.io

## [0.0.10](https://github.com/hushink/playact2/compare/playact2-script-v0.0.9...playact2-script-v0.0.10) - 2026-12-25

### Added

- *(monitor)* add models, port recording, XML providers and debugging

## [0.0.6](https://github.com/hushink/playact2/compare/playact2-script-v0.0.5...playact2-script-v0.0.6) - 2026-12-19

### Added

- [**breaking**] unify blackboard writes behind BlackboardMut event guard

### Other

- document unified blackboard events and observer crates

## [0.0.4](https://github.com/hushink/playact2/compare/playact2-script-v0.0.3...playact2-script-v0.0.4) - 2026-12-18

### Added

- align remaining upstream v4.11.2 parity gaps

## [0.0.2](https://github.com/hushink/playact2/compare/playact2-script-v0.0.1...playact2-script-v0.0.2) - 2026-12-18

### Fixed

- *(builtin)* align nodes library behavior with BehaviorTree.CPP 4.11

### Other

- *(script)* migrate playact2-script to Rhai engine

## [0.0.1](https://github.com/hushink/playact2/releases/tag/playact2-script-v0.0.1) - 2026-12-18

### Added

- *(script)* support upstream @-prefixed identifiers
- *(script)* emit BlackboardChanged events for script writes
- *(script)* support hex and unicode string escapes
- *(script)* share ScriptFunctions in TestNode JSON substitutions
- *(script)* expose ScriptFunctions through ScriptFactoryExt
- *(script)* wire ScriptFunctions into TestNode and condition compiler
- *(script)* add shared ScriptFunctions registry for env and nodes
- *(script)* allow environment-provided custom functions
- *(script)* add builtin function calls
- *(script)* support string escape sequences
- *(script)* add bitwise compound assignments
- *(script)* support comments and %= compound assignment
- *(script)* add JSON TestNode and node type substitution rules
- *(script)* add bitwise complement and general-format double concat
- *(script)* add ScriptFactoryExt for shared enums and bundled registration
- *(script)* add configurable TestNode action
- *(script)* add enum table support for scripts, nodes, and condition compiler
- add script pre/post conditions with pluggable compiler and opt-in XML
- *(script)* add Precondition decorator node
- *(script)* add script expression engine and Script nodes

### Fixed

- *(script)* satisfy clippy while-let lint
- *(script)* bound parser stack usage with precedence climbing
- harden audit findings across runtime, loaders, monitor/logger, CI and docs
- resolve security, logic, and precondition/postcondition alignment findings
- *(script)* align bitwise and comparison precedence with upstream
- *(script)* align chained comparisons, float equality and numeric tokenizer with upstream

### Other

- translate code comments to English and make documentation bilingual (English primary)
- *(license)* add compliance policy, per-crate artifacts, and CI
- refresh READMEs, add crate READMEs and LICENSE
- add usage guide and runnable examples
