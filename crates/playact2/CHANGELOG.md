# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.0.13](https://github.com/hushink/playact2/compare/playact2-v0.0.12...playact2-v0.0.13) - 2026-12-27

### Other

- polish root and crate READMEs for crates.io

## [0.0.12](https://github.com/hushink/playact2/compare/playact2-v0.0.11...playact2-v0.0.12) - 2026-12-26

### Added

- complete code-level APIs for built-in nodes

### Other

- Merge pull request #30 from hushink/feat/builtin-code-api
- document lifecycle hooks and NodeKind selection

## [0.0.10](https://github.com/hushink/playact2/compare/playact2-v0.0.9...playact2-v0.0.10) - 2026-12-25

### Added

- *(monitor)* add models, port recording, XML providers and debugging
- add resolved port values, monitor subscriptions and custom auth
- add tree metadata observer hook and runtime xml crate

## [0.0.9](https://github.com/hushink/playact2/compare/playact2-v0.0.8...playact2-v0.0.9) - 2026-12-24

### Added

- add multi-tree monitor, tokio bridge, generic LoopNode and builder export metadata

### Other

- Merge branch 'docs/builtin-node-reference' into feat/capability-hardening
- add built-in node reference

## [0.0.8](https://github.com/hushink/playact2/compare/playact2-v0.0.7...playact2-v0.0.8) - 2026-12-20

### Other

- add tokio decision/execution safety example and guide

## [0.0.7](https://github.com/hushink/playact2/compare/playact2-v0.0.6...playact2-v0.0.7) - 2026-12-20

### Added

- [**breaking**] update PLAYACT XML format, observer showcase, and examples

## [0.0.6](https://github.com/hushink/playact2/compare/playact2-v0.0.5...playact2-v0.0.6) - 2026-12-19

### Added

- [**breaking**] unify blackboard writes behind BlackboardMut event guard

### Other

- document unified blackboard events and observer crates

## [0.0.5](https://github.com/hushink/playact2/compare/playact2-v0.0.4...playact2-v0.0.5) - 2026-12-19

### Added

- add Tree::broadcast_tree_snapshot for observers

### Other

- Merge branch 'feat/broadcast-tree-snapshot' into feat/visualizer-observers
- correct Skipped status contract comments

## [0.0.4](https://github.com/hushink/playact2/compare/playact2-v0.0.3...playact2-v0.0.4) - 2026-12-18

### Added

- align remaining upstream v4.11.2 parity gaps

### Other

- add pure-Rust nested subtree example

## [0.0.3](https://github.com/hushink/playact2/compare/playact2-v0.0.2...playact2-v0.0.3) - 2026-12-18

### Added

- align upstream v4.11.2 capabilities and add Rust ergonomic APIs

## [0.0.2](https://github.com/hushink/playact2/compare/playact2-v0.0.1...playact2-v0.0.2) - 2026-12-18

### Fixed

- *(builtin)* tick Finally cleanup even after a delayed halt wake-up
- *(builtin)* align nodes library behavior with BehaviorTree.CPP 4.11

## [0.0.1](https://github.com/hushink/playact2/releases/tag/playact2-v0.0.1) - 2026-12-18

### Added

- *(audit)* align audit observability and logging with BT.CPP v4
- *(tree)* add interruptible sleep and wake-up signal
- *(tree)* add apply_visitor and blackboard backup/restore helpers
- *(factory)* add port-aware simple node registration with SimplePorts
- *(xml)* add multi-tree document loading and core TreeDocument
- *(builtin)* add headless ManualSelector and pointer ports for Loop/Finally
- *(builtin)* support blackboard pointer ports for scalar builtin parameters
- *(builtin)* implement AsyncSequence and AsyncFallback yield semantics
- *(factory)* add instantiate_tree_with builder customization
- *(core)* convert blackboard and port errors into NodeError
- *(factory)* add closure-based simple node registration
- *(builtin)* register upstream SequenceStar alias for SequenceWithMemory
- *(factory)* add sorted registry introspection methods
- *(runtime)* remove runtime guards and hooks by handle
- *(runtime)* support removing runtime observers by handle
- *(runtime)* add runtime observer attachment via Tree::add_observer
- *(blackboard)* add sorted keys accessor
- *(runtime)* expose current tick sequence on Tree and NodeContext
- *(factory)* add unregister for nodes and tree definitions
- *(runtime)* expose Tree::halt_node for selective subtree halt
- *(builtin)* register AsyncSequence and AsyncFallback aliases
- *(blackboard)* add clear and Tree::clear_blackboard with Removed events
- *(core)* add deterministic ManualExecutor for async tests
- *(xml)* preserve TreeNodesModel MetadataFields
- *(blackboard)* add typed subscribe_key helper
- *(core)* add deterministic ManualClock for testing
- *(script)* add JSON TestNode and node type substitution rules
- *(runtime)* apply SubTree model defaults and strict port checks
- *(runtime)* add opt-in SubTreeRef port remapping
- *(blackboard)* add per-entry change subscriptions
- *(xml)* generate and load TreeNodesModel from factory manifests
- *(runtime)* emit observer events for Tree blackboard mutations
- *(xml)* parse and serialize TreeNodesModel metadata
- *(runtime)* support runtime guard and hook injection on Tree
- resolve SubTreeRef at runtime via registered tree definitions
- expose AsyncNodeAdapter wrapper for AsyncActionNode
- add script pre/post conditions with pluggable compiler and opt-in XML
- *(builtin)* add generic queue nodes and named registration
- *(builtin)* add LoopInt, LoopBool, LoopDouble, LoopString
- *(builtin)* add Finally control node
- *(builtin)* add blackboard action nodes and entry sequence tracking
- *(builtin)* add ParallelAll, Switch2-6, and SequenceWithMemory
- *(builtin)* add Timeout, Delay, RunOnce, KeepRunningUntilFailure, TryCatch
- implement playact2 behavior tree engine

### Fixed

- *(wakeup)* wait until full timeout elapsed
- harden audit findings across runtime, loaders, monitor/logger, CI and docs
- resolve security, logic, and precondition/postcondition alignment findings

### Other

- translate code comments to English and make documentation bilingual (English primary)
- *(license)* add compliance policy, per-crate artifacts, and CI
- refresh READMEs, add crate READMEs and LICENSE
- add decision-execution separation with async long-running tasks
- *(examples)* add upstream cross-validation, node usage examples and bilingual README
- add usage guide and runnable examples
