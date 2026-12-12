# Tear models for IrisCore

Model tests and property tests ([Tear](https://github.com/anomalyco/tear)) for the engine's
streaming and caching rules. `Sources/IrisCore` links to the real `Sources/IrisCore`, so the
code under test is the code that ships.

- **Properties** (`Tests/IrisTearProps`): `swift test` (100 cases each), or
  `PBT_PROFILE=nightly swift test` (1000). A failure prints a `PBT_REPLAY=` line to rerun it.
- **Models** (`Sources/IrisTearModels`): `swift build`, then
  `tear test --host .build/debug/iris-tear-host --test <id> --runs 2000`. The ids are
  `stream-restore`, `stream-delta`, `utf8-stream`, `snapshot-lru` and `fix-stream`.
  The `tear` CLI must come from the same Tear commit `Package.swift` pins, or replay tokens
  won't match.

The gpui app's own Tear properties live in `gpui/src/tear_props.rs` and run with `cargo test`.
