# Agent implementation guide

This guide describes the 0.3 invariants that coding agents should preserve.

## Feature workflow

1. Keep domain state in the application/domain model or a managed document/service.
2. Register reusable mutations as `Command<Args, Output>`; keep `Action<T>` only when unit output is enough.
3. Register typed events for facts that other subsystems need to observe.
4. Use context expressions for command enablement/visibility.
5. Render application state immutably. Widget interaction should enqueue a command or typed `WorkbenchEffect`.
6. Put long operations in `TaskRuntime`, launched from command handlers or `Application::logic`.
7. Use managed services for long-lived capabilities/workers with startup/shutdown behavior.
8. Use `DocumentManager` for open/edit/save/dirty/conflict/recovery semantics.
9. Add a headless semantic test before relying on GUI automation.
10. Preserve stable command IDs, pane refs, context keys, service/document metadata, and inspection semantics.

## Do not

- implement a parallel `eframe::App` runtime in domain code;
- mutate `A` directly from pane rendering;
- spawn detached threads for framework-managed work;
- synchronously call subscribers while publishing an event;
- put save/dirty state solely in a pane;
- bypass document conflict checks on normal save;
- add a second callback-only menu/shortcut system;
- mutate the sealed application service scope after startup;
- use screen coordinates as the primary agent interface when a semantic command exists.

## Commands from UI

```rust
if ui.button("Refresh").clicked() {
    cx.invoke(REFRESH, ());
}
```

## Background work from a command

```rust
.handler(|_app, (), cx| {
    let tasks = cx.tasks().map_err(|e| e.to_string())?;
    let events = cx.events().map_err(|e| e.to_string())?;
    tasks.spawn_async(TaskSpec::new("Sync inventory"), move |task| async move {
        task.detail("Fetching assets");
        let count = sync_inventory().await?;
        events.publish(InventorySynced { count });
        Ok(count)
    });
    Ok(())
})
```

## Services

Use `wb.service` for immediate values, `service_factory` for lazy derived values, and `managed_service` when startup/shutdown/health/dependencies matter. Resolve services in UI only for read-only capabilities; mutation-producing work should be command-driven.

## Documents

Register providers/codecs at configuration time. Editor panes should store a `DocumentId`, read through `cx.documents`, and send edits/saves through commands or logic. Associate the pane via `Pane::document()`.

## Agent inspection

The built-in `AgentInspector` service is the semantic snapshot boundary. Prefer command IDs/execution records and pane/document/service metadata to coordinate automation. Keep authentication/transport outside the shell.
