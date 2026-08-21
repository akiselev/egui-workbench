# Validation status for 0.3.0

## Executed validation (2026-08-21)

The workspace has now passed the CI build and test contract on both configured
toolchain lanes:

```text
Rust 1.95.0: cargo check --workspace --all-features  PASS
Rust 1.95.0: cargo test  --workspace --all-features  PASS (27 tests)
Rust 1.97.1: cargo check --workspace --all-features  PASS
Rust 1.97.1: cargo test  --workspace --all-features  PASS (27 tests)
```

The `empire-demo` native application was launched under Xvfb with software
rendering and `EGUI_INSPECTION=1`. `egui-mcp` 0.2.0 attached successfully,
queried the accessibility tree, resized and captured the rendered viewport, and
clicked the Refresh market button by accessibility locator. The UI status
changed from `Fresh: 4m` to `Fresh: 0m`.

The first build exposed and fixed compile errors in command cloning, navigation
equality, document URI formatting, facade exports, egui/egui_dock API use, and
Rust 2024 borrow handling. A generated `Cargo.lock` now pins the validated graph.

## Remaining release hygiene

The two non-CI release commands are not green yet:

- `cargo fmt --all -- --check` reports broad pre-existing formatting drift
  across the packaged source.
- `cargo clippy --workspace --all-targets --all-features -- -D warnings` stops
  in `egui-workbench-core` with 34 pedantic/documentation findings. These are
  lint-policy findings rather than compile or test failures.

The original packaging environment had no Rust toolchain, so its checks below
were static only. They are retained as provenance for the initial audit.

## Checks performed while packaging

- parsed every `Cargo.toml` with Python `tomllib`;
- verified workspace member paths and source files exist;
- comment/string-aware delimiter scan across Rust sources;
- searched for `TODO`, `FIXME`, `todo!`, `unimplemented!`, detached `thread::spawn`, stale 0.2 mutable render signatures, stale string framework command plumbing, and incomplete literal constructors for expanded structs;
- checked all `UiContext` construction sites after introducing read-only task/document views;
- checked contribution presets and all-feature wiring;
- audited managed-service dependency/start/rollback/stop paths;
- audited document save/conflict/recovery/close races;
- audited command/event budgets, task terminal states, task pruning, and shutdown progression;
- cross-checked touched eframe/egui/egui_dock API shapes against the exact dependency generation selected by the manifests;
- verified the final tar archive structure, gzip integrity, SHA-256, and absence of build/cache/VCS artifacts.

## Release-candidate gate

Run from the repository root:

```bash
cargo +1.95.0 fmt --all -- --check
cargo +1.95.0 check --workspace --all-features
cargo +1.95.0 test --workspace --all-features
cargo +stable check --workspace --all-features
cargo +stable test --workspace --all-features
cargo +stable clippy --workspace --all-targets --all-features -- -D warnings
```

The check, test, native launch, and MCP interaction portions have been executed.
Before treating 0.3 as a release candidate, reconcile the remaining rustfmt and
Clippy findings, then rerun:

```bash
cargo +stable run -p empire-demo
```

Exercise at minimum:

1. command palette/menu/toolbar/context-menu dispatch;
2. shortcut dispatch and execution inspection;
3. service/factory resolution and managed worker startup/shutdown;
4. background task progress/cancellation;
5. selection/inspector navigation;
6. native close with no dirty documents;
7. a document-enabled application with dirty Save/Discard/Cancel, save conflict, save-during-edit, and recovery paths;
8. headless harness command -> event -> effect and shutdown tests.

If rustfmt changes source, commit the formatted result before treating 0.3 as a release candidate.
