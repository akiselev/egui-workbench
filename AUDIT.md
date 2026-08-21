# 0.3 architecture audit

This release follows a second architecture audit of the 0.2 shell. The principal finding was that 0.2 had repaired individual registries but still concentrated execution, documents, background work, and lifecycle inside the eframe host. The fixes below move those concerns behind one reusable semantic kernel.

| 0.2 limitation | 0.3 resolution |
|---|---|
| `RuntimeState<A>` was becoming the owner of every subsystem | Introduced UI-agnostic `RuntimeKernel<A>` and made eframe an adapter |
| Rendering could mutate `A` directly | Pane/sidebar/inspector/panel rendering now receives `&A`; UI queues commands/effects |
| `Action<T>` had no typed result/execution record | Added `Command<Args, Output>`, execution IDs, bounded execution history, success/failure events |
| No event architecture | Added queued typed `EventHub`/`EventRegistry` plus Tokio broadcast subscriptions |
| Service factories existed but services had no startup/readiness/shutdown model | Added managed service dependency validation, ordered startup, health state, rollback, reverse shutdown |
| One global service namespace | Added hierarchical application/workspace/window/document/custom scopes and root sealing |
| One native thread per task | Added Tokio-backed async/blocking/CPU execution, structured tracking/cancellation and supervised workers |
| Task panic/cancel paths could be hard to coordinate with shutdown | All task execution paths terminalize task metadata; root cancellation + `TaskTracker` govern shutdown |
| No first-class documents | Added providers/codecs, async lifecycle, revisions, conflicts, autosave, recovery and close protocol |
| `Pane::dirty` mixed editor presentation with document semantics | Dirty state derives from managed document revisions; pane may associate a `DocumentId` |
| Global application undo was not sufficient for editors | Added scoped `UndoManager`; `DocumentManager` additionally owns per-document codec snapshots |
| eframe storage was the only persistence story | Added UI-independent byte backends, versioned JSON store and ordered migrations |
| Native close had no async protocol | Added explicit shutdown phases and dirty-document Save/Discard/Cancel blocker |
| Menus/toolbars/context actions could diverge from command semantics | Added declarative command contributions with common enablement/source/execution path |
| Testing depended on GUI/runtime host | Added `workbench-testing` headless harness over the same kernel |
| Agent snapshot omitted key runtime semantics | Added event types, managed service state, documents, execution records and runtime phase |

## Failure-path audit

The implementation additionally handles several edge cases discovered while integrating the runtime:

- service dependency cycles and missing dependencies fail before managed hooks run;
- managed-service startup failure rolls back already-started services in reverse order;
- root service sealing happens after application runtime initialization, preserving native-resource setup;
- failed/conflicted Save All remains a shutdown blocker instead of silently closing;
- edits during an in-flight save remain dirty after that save completes;
- closing during a save waits for the save and closes only if its saved revision is still current;
- recovery snapshots retain the backing resource revision so post-crash external writes become conflicts;
- task panics become terminal failures rather than permanently running task records;
- finished task metadata is bounded by pruning during runtime ticks;
- command/event processing is budgeted to contain self-feeding semantic loops;
- integer/shortcut/layout/settings fixes from 0.2 remain retained.

## Deliberately deferred

These are not 0.3 correctness gaps; they are subsequent architecture layers:

- first-class multi-window contribution/runtime ownership;
- dynamic extension/plugin loading and contribution unloading;
- authenticated external JSON-RPC/MCP transport;
- platform abstraction for file dialogs/clipboard/keychain/etc.;
- collaborative/remote document providers;
- richer command permission/capability policy;
- deterministic virtual-time task executor for tests;
- localization/resource bundles.

See `VALIDATION.md` for what was and was not executable in the packaging environment.
