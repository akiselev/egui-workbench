# Headless testing

`egui-workbench-testing` exists so semantic behavior is testable without a native window.

## Harness builder

`HarnessBuilder<A>` can register:

- typed commands and outputs;
- typed application event handlers;
- direct/lazy/managed services;
- document resource providers and codecs;
- settings.

`build(app)` constructs the same `RuntimeKernel<A>` used by the eframe adapter, with a no-op repaint signal.

## Harness operations

`HeadlessHarness` can:

- `invoke` typed commands or `dispatch` erased invocations;
- `publish` events;
- `tick` or `run_until_idle`;
- inspect command execution records;
- drain workbench effects;
- wait for async semantic predicates/execution completion with a bounded timeout;
- inspect/mutate the application when a test explicitly needs direct setup/assertion;
- request and resolve shutdown.

Prefer assertions on semantic state and execution/event/document snapshots over widget coordinates.

## Recommended layers

1. Core/runtime unit tests for registries and invariants.
2. Headless application tests for command -> event -> document/service state transitions.
3. eframe/egui rendered tests for visual wiring and accessibility/inspection semantics.
4. Manual dogfood for platform integration and OS close/repaint behavior.

Agents should use the same hierarchy: prove semantics headlessly before interacting with the GUI.
