# Validation status for 0.3.0

## Packaging-environment limitation

The environment used to create this archive does not provide `cargo`, `rustc`, `rustfmt`, or `rust-analyzer`, and no usable Rust toolchain was available locally. Therefore this archive does **not** claim a successful Rust compile, test, Clippy, or rustfmt run.

The repository CI is configured to run `cargo check --workspace --all-features` and `cargo test --workspace --all-features` against both Rust 1.95.0 and stable. The root toolchain file pins 1.95.0 and includes rustfmt/clippy.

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

## Required first-machine gate

Run from the repository root:

```bash
cargo +1.95.0 fmt --all -- --check
cargo +1.95.0 check --workspace --all-features
cargo +1.95.0 test --workspace --all-features
cargo +stable check --workspace --all-features
cargo +stable test --workspace --all-features
cargo +stable clippy --workspace --all-targets --all-features -- -D warnings
```

Then manually run:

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
