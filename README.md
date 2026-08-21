# egui-workbench

A batteries-included desktop application framework for Rust + egui/eframe.

`egui-workbench` owns the reusable application shell and runtime infrastructure that otherwise gets rebuilt in each desktop app: docking, commands, context keys, services, structured background work, events, documents, persistence, shutdown coordination, settings, notifications, diagnostics, agent-visible semantics, and headless semantic testing.

## 0.3 status

0.3 is a runtime architecture release. The eframe shell is now an adapter over a UI-agnostic `RuntimeKernel<A>` instead of the owner of an ever-growing mutable runtime struct.

The workspace has now been compiled and tested on its pinned Rust 1.95 toolchain
and on stable Rust. The native demo has also been exercised through egui's MCP
inspection protocol. See `VALIDATION.md` for the exact results and remaining
lint/formatting work.

## Design rules

1. **Render state; execute semantics in logic.** Pane/sidebar/inspector rendering receives `&A`, not `&mut A`. UI code queues commands and workbench effects.
2. **Commands request change; events report facts.** `Command<Args, Output>` is the semantic control plane. `EventHub` delivery is queued, so publication is never an application callback re-entry point.
3. **Runtime concerns are UI-agnostic.** Services, tasks, workers, documents, events, shutdown, persistence, and semantic testing live outside eframe.
4. **Structure background work.** Async, blocking, CPU-heavy, and supervised worker execution share scopes, cancellation, task metadata, and shutdown tracking.
5. **Documents own document semantics.** Identity, revision/dirty state, save conflicts, recovery, autosave, and document undo are not pane-local flags.
6. **Contribute; don't splice.** Applications register panes, commands, events, services, menus, toolbars, context menus, settings, themes, document codecs/providers, and status surfaces.
7. **One semantic path for humans and agents.** Buttons, menus, shortcuts, tests, and external control target stable command IDs and receive execution records.

## Workspace

- `egui-workbench-core` — IDs, commands, context keys, settings, service scopes, selection/navigation, task metadata, undo primitives, diagnostics/output, workbench effects.
- `egui-workbench-runtime` — `RuntimeKernel`, event delivery, Tokio-backed task/worker runtime, managed service lifecycle, documents, persistence backends/migrations, coordinated shutdown.
- `egui-workbench-ui` — reusable immediate-mode widgets and semantic themes.
- `egui-workbench-eframe` — eframe adapter, docking shell, command surfaces, persistence bridge, native close coordination, agent inspection.
- `egui-workbench-testing` — headless harness that drives the same runtime kernel without opening a window.
- `egui-workbench` — umbrella crate.
- `examples/empire-demo` — dogfood application for the 0.3 command/event/service/task/menu/runtime model.

## Minimal application

```rust
use egui_workbench::prelude::*;

struct MyApp;

impl Application for MyApp {
    fn new(_cc: &egui_workbench::eframe::CreationContext<'_>) -> Self { Self }

    fn configure(wb: &mut WorkbenchBuilder<Self>) {
        wb.activity::<ProjectSidebar>("project", "Project").default();
        wb.pane::<HomePane>("home", "Home").singleton().default_open();
    }
}

#[derive(Default)]
struct ProjectSidebar;
impl Sidebar<MyApp> for ProjectSidebar {
    fn ui(&mut self, _app: &MyApp, ui: &mut egui::Ui, cx: &mut UiContext<'_, MyApp>) {
        if ui.button("Home").clicked() {
            cx.open(PaneRef::singleton("home"));
        }
    }
}

#[derive(Default)]
struct HomePane;
impl Pane<MyApp> for HomePane {
    fn title(&self, _app: &MyApp) -> String { "Home".into() }
    fn ui(&mut self, _app: &MyApp, ui: &mut egui::Ui, _cx: &mut PaneContext<'_, MyApp>) {
        ui.heading("Hello workbench");
    }
}

fn main() -> Result<(), egui_workbench::WorkbenchError> {
    Workbench::<MyApp>::new("com.example.my-app").title("My App").run()
}
```

## Commands

`Action<T>` remains a 0.2-compatible alias for a unit-output command. New code can use typed outputs:

```rust
const REFRESH: Command<(), RefreshResult> = Command::new("market.refresh");

fn configure(wb: &mut WorkbenchBuilder<App>) {
    wb.command(REFRESH)
        .title("Market: Refresh")
        .shortcut(keys::primary("R"))
        .handler(|app, (), cx| {
            app.mark_refresh_requested();
            Ok(RefreshResult { accepted: true })
        });
}
```

Every invocation gets a `CommandExecutionId`. The runtime records pending/succeeded/failed execution state and serialized output. Argument-bearing commands are intentionally not shortcut-bindable without an argument-producing UI path.

## Events

Events are typed facts and are always queued for application delivery:

```rust
#[derive(Clone)]
struct MarketUpdated { rows: usize }

wb.on::<MarketUpdated>().handler(|app, event, cx| {
    app.last_row_count = event.rows;
    cx.notify(Notification::new(
        NotificationKind::Info,
        "Market updated",
        format!("{} rows", event.rows),
    ));
});
```

Background code can `subscribe::<E>()` through `EventHub`; application event handlers run only when `RuntimeKernel::tick` drains the event queue.

## Services and lifecycle

Immediate and lazy services remain available:

```rust
wb.service(Config::load());
wb.service_factory::<Client, _>(|services| {
    let config = services.resolve::<Config>()?;
    Ok(Client::new(config.endpoint.clone()))
});
```

Long-lived capabilities can be managed services with dependencies and lifecycle hooks:

```rust
wb.managed_service(Database::new())
    .depends_on::<Config>()
    .start(|db, cx| async move { db.connect(cx.cancellation).await })
    .stop(|db, _cx| async move { db.close().await });
```

The application service scope remains writable through `Application::initialize_runtime`, managed services then start in dependency order, and the application scope is sealed after successful startup. Shutdown stops managed services in reverse dependency order before the structured task runtime is drained.

Child `ServiceRegistry` scopes support workspace/window/document/custom shadowing for dynamic resources.

## Structured tasks and workers

Rendering no longer exposes a task spawner. Launch work from commands or `Application::logic`:

```rust
let tasks = cx.tasks().map_err(|e| e.to_string())?;
let events = cx.events().map_err(|e| e.to_string())?;

tasks.spawn_async(TaskSpec::new("Refresh market"), move |task| async move {
    task.detail("Fetching");
    let result = fetch_market().await?;
    events.publish(MarketUpdated { rows: result.len() });
    Ok(result.len())
});
```

Execution classes:

- `spawn_async` — timers/network/async I/O;
- `spawn_blocking` — bounded blocking operations;
- `spawn_cpu` — CPU work gated by a concurrency semaphore;
- `spawn_worker` — supervised long-lived loops with restart policy.

Task scopes inherit cancellation from the application root. `TaskHandle<T>` exposes identity, cancellation, completion and typed result retrieval. All task paths catch panics and move task metadata to a terminal state.

## Documents

`DocumentManager` owns document identity and lifecycle independently from editor panes:

- URI/provider lookup and kind/codec lookup;
- asynchronous open/reload/save/save-as;
- revision versus saved revision dirty tracking;
- optimistic resource revision checks and explicit save conflicts;
- overwrite/reload/save-as conflict resolution;
- autosave policies;
- crash-recovery snapshots;
- per-document serialized undo/redo snapshots;
- close coordination with Save/Discard/Cancel behavior.

A pane can associate itself with a managed document by returning `Some(DocumentId)` from `Pane::document()`. The shell then derives tab dirtiness and last-view close behavior from `DocumentManager`.

See `docs/DOCUMENTS.md`.

## Runtime and shutdown

The semantic runtime lifecycle is explicit:

```text
Bootstrapping
  -> StartingServices
  -> Running
  -> CloseRequested
  -> CheckingDocuments
  -> StoppingServices
  -> StoppingTasks
  -> FlushingPersistence
  -> Closing
```

The eframe adapter cancels the initial native close request while dirty documents, managed services, and structured tasks are resolved, then issues the final native close only when the kernel reaches `Closing`.

See `docs/RUNTIME.md`.

## Declarative command surfaces

Menus, toolbars, and context menus point at command IDs rather than embedding independent callbacks. They therefore share enablement/visibility context expressions, shortcut metadata, invocation provenance, and execution tracking.

## Persistence

Two layers intentionally coexist:

- eframe storage persists shell/user/workspace state;
- `workbench-runtime` provides a UI-independent `PersistenceBackend` plus `VersionedStore` and ordered JSON migrations for application/runtime data.

`MemoryPersistenceBackend` is convenient for tests. `FilePersistenceBackend` writes replacement temp files and surfaces replacement errors.

## Headless testing

`egui-workbench-testing` drives the same `RuntimeKernel<A>` used by the desktop adapter:

```rust
let mut builder = HarnessBuilder::<App>::default();
builder.command(INCREMENT, CommandMetadata::new("Increment"), |app, by, _cx| {
    app.count += by;
    Ok(app.count)
});

let mut harness = builder.build(App::default());
let execution = harness.invoke(INCREMENT, 2);
harness.run_until_idle(8);
assert_eq!(harness.execution(&execution).unwrap().output, Some(serde_json::json!(2)));
```

It can register services, managed services, event handlers, document providers/codecs, dispatch commands, publish events, inspect effects/executions, wait on async semantic conditions, and drive shutdown without eframe.

See `docs/TESTING.md`.

## Agent semantics

`AgentInspector` exposes a refreshed semantic snapshot including pane instances, commands and output types, shortcuts, services and managed-service state, tasks, documents, event types, command executions, selection/context state, and runtime phase. External authenticated transports remain application responsibilities; the framework snapshot is the preferred semantic boundary.

For rendered UI inspection, the default `agent-inspection` feature also enables
egui's inspection protocol. An MCP-capable agent can query the accessibility
tree, drive widgets, resize the viewport, and capture screenshots of a running
workbench. See [`docs/VISUAL_DEBUGGING.md`](docs/VISUAL_DEBUGGING.md).

## Compatibility and migration

0.3 keeps useful 0.2 names such as `Action<T>` and the `TaskSpawner` type alias, but deliberately removes direct render-time semantic mutation. See `docs/MIGRATING-0.3.md` for the behavioral changes.
