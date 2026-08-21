# Changelog

## 0.3.0

- Added UI-agnostic `workbench-runtime` and `RuntimeKernel<A>`.
- Added typed `Command<Args, Output>` with `Action<T>` compatibility alias, execution IDs, result/error records, and success/failure events.
- Added queued typed `EventHub` plus background broadcast subscriptions.
- Added hierarchical/sealable service scopes and managed-service dependency/start/health/stop lifecycle.
- Replaced one-thread-per-task execution with structured Tokio async/blocking/CPU tasks, hierarchical cancellation, task handles, panic terminalization, and supervised workers.
- Added first-class `DocumentManager`: providers/codecs, async open/save/reload, revision dirty tracking, optimistic save conflicts, conflict resolution, autosave, recovery, last-view close coordination, and per-document history.
- Added scoped `UndoManager` domains.
- Added UI-independent persistence backend, versioned envelopes, and ordered migrations.
- Added explicit coordinated shutdown state machine.
- Made application rendering immutable against `A`; UI queues commands/effects instead of mutating semantic state directly.
- Added read-only `TaskView` and `DocumentView` to `UiContext`.
- Added declarative menu, toolbar, and context-menu command surfaces.
- Added `workbench-testing` headless semantic harness.
- Expanded agent snapshots with runtime phase, documents, events, command executions, services, and managed lifecycle state.
- Migrated Empire demo to command/event/managed-worker dogfood.
- Retained 0.2 compatibility aliases where they do not violate the new runtime invariants.

## 0.2.0

- Wired service instances/factories into the workbench runtime and application contexts.
- Added scoped settings persistence, navigation focus fixes, task terminal states, notification expiration/actions, keyed pane startup rules, runtime sanitization, and agent inspection improvements.
