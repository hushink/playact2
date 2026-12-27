# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.0.13](https://github.com/hushink/playact2/compare/playact2-config-v0.0.12...playact2-config-v0.0.13) - 2026-12-27

### Other

- polish root and crate READMEs for crates.io

## [0.0.11](https://github.com/hushink/playact2/compare/playact2-config-v0.0.10...playact2-config-v0.0.11) - 2026-12-25

### Added

- add testkit, metrics, config schema and watch crates

## [0.0.6](https://github.com/hushink/playact2/compare/playact2-config-v0.0.5...playact2-config-v0.0.6) - 2026-12-19

### Added

- [**breaking**] unify blackboard writes behind BlackboardMut event guard

### Other

- document unified blackboard events and observer crates

## [0.0.4](https://github.com/hushink/playact2/compare/playact2-config-v0.0.3...playact2-config-v0.0.4) - 2026-12-18

### Added

- align remaining upstream v4.11.2 parity gaps

## [0.0.3](https://github.com/hushink/playact2/compare/playact2-config-v0.0.2...playact2-config-v0.0.3) - 2026-12-18

### Added

- align upstream v4.11.2 capabilities and add Rust ergonomic APIs

## [0.0.1](https://github.com/hushink/playact2/releases/tag/playact2-config-v0.0.1) - 2026-12-18

### Added

- *(xml)* add multi-tree document loading and core TreeDocument
- *(config)* add pluggable ConfigValidator for config loaders
- *(config)* carry TreeNodesModel metadata fields
- *(config)* serialize and load TreeNodesModel metadata
- *(config)* support multi-tree documents with subtrees
- *(config)* add JSON, YAML, TOML, and RON tree loaders and writers

### Fixed

- harden audit findings across runtime, loaders, monitor/logger, CI and docs
- resolve security, logic, and precondition/postcondition alignment findings

### Other

- translate code comments to English and make documentation bilingual (English primary)
- *(license)* add compliance policy, per-crate artifacts, and CI
- refresh READMEs, add crate READMEs and LICENSE
- add usage guide and runnable examples
