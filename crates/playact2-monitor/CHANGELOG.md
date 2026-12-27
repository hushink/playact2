# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.0.13](https://github.com/hushink/playact2/compare/playact2-monitor-v0.0.12...playact2-monitor-v0.0.13) - 2026-12-27

### Other

- polish root and crate READMEs for crates.io

## [0.0.10](https://github.com/hushink/playact2/compare/playact2-monitor-v0.0.9...playact2-monitor-v0.0.10) - 2026-12-25

### Added

- *(monitor)* add models, port recording, XML providers and debugging
- add resolved port values, monitor subscriptions and custom auth

## [0.0.9](https://github.com/hushink/playact2/compare/playact2-monitor-v0.0.8...playact2-monitor-v0.0.9) - 2026-12-24

### Added

- add multi-tree monitor, tokio bridge, generic LoopNode and builder export metadata

## [0.0.6](https://github.com/hushink/playact2/compare/playact2-monitor-v0.0.5...playact2-monitor-v0.0.6) - 2026-12-19

### Added

- [**breaking**] unify blackboard writes behind BlackboardMut event guard

### Other

- document unified blackboard events and observer crates

## [0.0.1](https://github.com/hushink/playact2/releases/tag/playact2-monitor-v0.0.1) - 2026-12-18

### Added

- *(audit)* align audit observability and logging with BT.CPP v4
- *(monitor)* add optional TLS (wss) support to monitor server
- *(monitor)* abort active connections on server shutdown
- *(monitor)* allow configuring broadcast buffer capacities
- *(monitor)* add optional recording event limit
- *(monitor)* add MonitorServer::run_with_shutdown
- *(monitor)* add blackboard changed breakpoint condition
- *(monitor)* add interactive halt command
- *(monitor)* add MonitorValueCodec for custom blackboard types
- *(monitor)* persist replay recordings as JSON
- *(monitor)* add clear_blackboard interactive command
- *(monitor)* add unset_blackboard interactive command
- *(monitor)* add node_after_tick breakpoints via runtime hooks
- *(runtime)* emit observer events for Tree blackboard mutations
- *(monitor)* wire node_before_tick breakpoints to runtime pause hooks
- *(monitor)* add offline replay and state reconstruction
- implement playact2 behavior tree engine

### Fixed

- harden audit findings across runtime, loaders, monitor/logger, CI and docs
- resolve security, logic, and precondition/postcondition alignment findings
- *(monitor)* mirror and broadcast hook edits without attached observer
- *(monitor)* apply edits behind pending halt and emit unattached halt events
- *(monitor)* restore protocol_version field unified at protocol version 1
- *(monitor)* propagate online edits even when observer is unattached
- *(monitor)* notify tree observers on online blackboard edits
- *(monitor)* apply blackboard edits while paused at node hooks

### Other

- translate code comments to English and make documentation bilingual (English primary)
- *(license)* add compliance policy, per-crate artifacts, and CI
- refresh READMEs, add crate READMEs and LICENSE
- add usage guide and runnable examples
- *(monitor)* drop residual v2 naming from tests and docs
- *(monitor)* merge v1 and v2 into a single versionless protocol
- *(monitor)* add server e2e coverage for halt and blackboard breakpoints
