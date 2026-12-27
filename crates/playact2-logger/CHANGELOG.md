# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.0.13](https://github.com/hushink/playact2/compare/playact2-logger-v0.0.12...playact2-logger-v0.0.13) - 2026-12-27

### Other

- polish root and crate READMEs for crates.io

## [0.0.7](https://github.com/hushink/playact2/compare/playact2-logger-v0.0.6...playact2-logger-v0.0.7) - 2026-12-20

### Added

- [**breaking**] update PLAYACT XML format, observer showcase, and examples

## [0.0.4](https://github.com/hushink/playact2/compare/playact2-logger-v0.0.3...playact2-logger-v0.0.4) - 2026-12-18

### Added

- align remaining upstream v4.11.2 parity gaps

## [0.0.1](https://github.com/hushink/playact2/releases/tag/playact2-logger-v0.0.1) - 2026-12-18

### Added

- *(audit)* align audit observability and logging with BT.CPP v4
- *(logger)* add cross-process lock file for file-backed loggers
- *(logger)* track current status, last result and transition count in statistics
- *(logger)* support multiple rotating backups
- *(logger)* add size-based single-backup log rotation
- *(logger)* add JsonlLogger::append_file
- *(logger)* add LogValueCodec for custom blackboard values
- *(logger)* add JSONL log reader and offline replay reconstruction
- implement playact2 behavior tree engine

### Fixed

- harden audit findings across runtime, loaders, monitor/logger, CI and docs
- *(license)* normalize generated NOTICE line endings on Windows
- resolve security, logic, and precondition/postcondition alignment findings

### Other

- translate code comments to English and make documentation bilingual (English primary)
- *(license)* add compliance policy, per-crate artifacts, and CI
- refresh READMEs, add crate READMEs and LICENSE
- add usage guide and runnable examples
