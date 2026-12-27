# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.0.13](https://github.com/hushink/playact2/compare/playact2-xml-v0.0.12...playact2-xml-v0.0.13) - 2026-12-27

### Other

- polish root and crate READMEs for crates.io

## [0.0.9](https://github.com/hushink/playact2/compare/playact2-xml-v0.0.8...playact2-xml-v0.0.9) - 2026-12-24

### Added

- add multi-tree monitor, tokio bridge, generic LoopNode and builder export metadata

## [0.0.7](https://github.com/hushink/playact2/compare/playact2-xml-v0.0.6...playact2-xml-v0.0.7) - 2026-12-20

### Added

- [**breaking**] update PLAYACT XML format, observer showcase, and examples

## [0.0.4](https://github.com/hushink/playact2/compare/playact2-xml-v0.0.3...playact2-xml-v0.0.4) - 2026-12-18

### Added

- align remaining upstream v4.11.2 parity gaps

### Other

- add pure-Rust nested subtree example

## [0.0.3](https://github.com/hushink/playact2/compare/playact2-xml-v0.0.2...playact2-xml-v0.0.3) - 2026-12-18

### Added

- align upstream v4.11.2 capabilities and add Rust ergonomic APIs

## [0.0.2](https://github.com/hushink/playact2/compare/playact2-xml-v0.0.1...playact2-xml-v0.0.2) - 2026-12-18

### Other

- *(script)* migrate playact2-script to Rhai engine

## [0.0.1](https://github.com/hushink/playact2/releases/tag/playact2-xml-v0.0.1) - 2026-12-18

### Added

- *(xml)* support default namespace emission in XmlWriter
- *(xml)* add multi-tree document loading and core TreeDocument
- *(xml)* add pluggable XmlValidator for root and included documents
- *(xml)* add XmlLoader::load_models_file
- *(xml)* add pluggable IncludeResolver for include directives
- *(xml)* preserve TreeNodesModel MetadataFields
- *(xml)* accept upstream metadata attributes on trees and nodes
- *(xml)* add opt-in strict SubTree model port validation
- *(xml)* generate and load TreeNodesModel from factory manifests
- *(xml)* apply SubTree model default port remappings
- *(xml)* parse and serialize TreeNodesModel metadata
- *(script)* add ScriptFactoryExt for shared enums and bundled registration
- add script pre/post conditions with pluggable compiler and opt-in XML
- implement playact2 behavior tree engine

### Fixed

- harden audit findings across runtime, loaders, monitor/logger, CI and docs
- resolve security, logic, and precondition/postcondition alignment findings

### Other

- translate code comments to English and make documentation bilingual (English primary)
- *(license)* add compliance policy, per-crate artifacts, and CI
- refresh READMEs, add crate READMEs and LICENSE
- *(examples)* add upstream cross-validation, node usage examples and bilingual README
- add usage guide and runnable examples
- *(xml)* cover namespace documents and document support
