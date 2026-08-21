# Contributing

## Toolchain

The workspace MSRV is Rust 1.95.0 and is pinned in `rust-toolchain.toml`.

## Checks

```bash
cargo fmt --all -- --check
cargo check --workspace --all-features
cargo test --workspace --all-features
cargo clippy --workspace --all-targets --all-features -- -D warnings
```

## Architectural expectations

- Keep `egui-workbench-core` free of egui and executor dependencies.
- Keep `egui-workbench-runtime` free of egui/eframe dependencies.
- Treat UI rendering as read-oriented; semantic mutation belongs in commands/logic/documents.
- Commands request changes; events announce facts and must not synchronously re-enter application handlers.
- Use structured `TaskRuntime` work instead of detached threads.
- Use managed service lifecycle for long-lived capabilities and workers.
- Put document identity/dirty/save/conflict/recovery semantics in `DocumentManager`, not editor widgets.
- Prefer stable semantic IDs/typed handles to callback plumbing.
- Do not expose `egui_dock::DockState` as the normal application architecture.
- Add headless semantic tests for new runtime behavior before relying on rendered tests.
- Preserve agent-visible command/service/document/context semantics.
