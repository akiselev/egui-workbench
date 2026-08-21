# Architecture

## Runtime boundary

0.3 separates the application shell from semantic execution.

```text
Application<A>
    |
WorkbenchBuilder
    +-- contribution registries
    +-- service/document/runtime config
    |
    v
workbench-eframe ------------------------------+
    | shell / dock / overlays / persistence    |
    | render immutable domain state            |
    | queue commands + WorkbenchEffect         |
    v                                           |
RuntimeKernel<A> <------------------------------+
    +-- CommandRegistry / execution log
    +-- EventHub / EventRegistry
    +-- ServiceRegistry / ManagedServiceHost
    +-- TaskRuntime / TaskManager
    +-- DocumentManager
    +-- UndoManager
    +-- settings / selection / contexts
    +-- notifications / diagnostics / output
    +-- shutdown state machine
```

`workbench-runtime` has no egui or eframe dependency. `workbench-testing` therefore drives exactly the same semantic kernel as a native application.

## Frame lifecycle

The eframe adapter uses two phases.

### `App::logic`

1. intercept native close requests and ask the kernel to shut down;
2. apply shell effects/navigation already queued by UI;
3. tick commands and events;
4. refresh framework context keys;
5. call `Application::logic` with mutable semantic services/stores;
6. tick again to consume work produced by application logic;
7. advance shutdown;
8. request final native close only after the kernel reaches `Closing`.

### `App::ui`

1. apply active theme;
2. inspect key input and enqueue shortcut commands;
3. render the shell from immutable application state;
4. enqueue commands/effects produced by interaction;
5. render shutdown blockers.

Application `Pane`, `Sidebar`, `Inspector`, and `BottomPanel` implementations receive `&A`. `UiContext` exposes read-only task/document views and command/effect queues; it does not expose mutable document/task/event APIs.

## Commands

`Command<Args, Output>` is a typed zero-sized semantic token. Registration stores:

- stable command ID;
- title/category/description/icon;
- enablement and visibility context expressions;
- argument/output Rust type names for inspection;
- erased JSON boundary handler.

Invocation creates a `CommandExecutionId`. The kernel retains a bounded execution history with output/error and emits `CommandSucceeded` or `CommandFailed` events.

`Action<T>` is a compatibility alias for `Command<T, ()>`.

## Events

`EventHub::publish` does not synchronously invoke application callbacks. Events enter a FIFO queue; `RuntimeKernel::tick` drains a bounded number into typed `EventRegistry` handlers. A second Tokio broadcast path supports background subscribers.

This prevents arbitrary event re-entrancy while preserving typed cross-service observation.

## Services

`ServiceRegistry` is hierarchical and type-indexed. Resolution checks a child scope before walking to its parent. Available scopes are application, workspace, window, document, and custom.

Application-scope registration occurs during configuration/bootstrap and `Application::initialize_runtime`. Managed service startup follows declared dependency order. The application scope is sealed only after successful managed startup.

Lazy factories are memoized. Factory construction is serialized with a re-entrant lock, so recursive dependency resolution is legal while cycles are detected explicitly and cross-thread mutual initialization cannot deadlock.

## Managed lifecycle

A managed service progresses through:

```text
Registered -> Starting -> Ready -> Stopping -> Stopped
                    \-> Failed
```

Dependencies are validated before startup. Startup is topological; rollback and normal shutdown stop successfully started services in reverse order. Health hooks are reflected in service snapshots.

0.3 treats registered managed services as startup-managed; `eager()` remains an explicit readability marker.

## Structured execution

`TaskRuntime` owns a Tokio multithread runtime, `TaskTracker`, root cancellation token, child scope tokens, task-specific child tokens, CPU semaphore, repaint signal, and semantic `TaskManager`.

Task execution is categorized as async, blocking, CPU, or worker. Panic paths are captured and reported. A structured shutdown cancels the root token, closes the tracker, and waits up to the configured timeout.

Workers are finite task records around a supervised retry loop, not detached threads.

## Documents

Document state is runtime-owned, not pane-owned. Each record has identity, optional URI, kind, revision, saved revision, state, autosave configuration, and resource revision. Dirty state is derived as `revision != saved_revision`.

Providers map URI schemes to resource snapshots. Codecs map resource bytes to typed in-memory models. This keeps `file://`, `memory://`, and future remote resources independent of domain formats.

Save compares the provider revision observed by the document against the current provider revision. Conflicts require an explicit resolution. Recovery snapshots retain the resource revision so restoring an unsaved edit cannot silently overwrite a later external change.

Per-document undo stores codec snapshots around edits and restores only that document.

## Undo domains

`UndoManager<A>` routes application-level undo to application/workspace/document/custom scopes. `DocumentManager` additionally owns typed-document serialized history, because those models are erased behind runtime codecs rather than stored in `A`.

## Persistence

Shell persistence remains bridged through eframe. Runtime/application persistence can use the independent bytes-oriented `PersistenceBackend` and schema-aware `VersionedStore`. Migrations are ordered one-schema-at-a-time transformations.

## Shutdown

Shutdown is coordinated by the kernel. A dirty-document blocker prevents service/task teardown until the application chooses Save All, Discard All, or Cancel. Save All is asynchronous; the blocker is recomputed from live document state each tick. Managed services stop before structured tasks so service hooks may still coordinate their owned work.

## Agent model

The agent surface consumes semantics already registered by the framework: commands/executions, panes, services, tasks, documents, events, selection, context keys, and runtime phase. Coordinate automation is a fallback rather than the primary protocol.
