# Migrating from 0.2 to 0.3

## Rendering is read-only

`Pane`, `Sidebar`, `BottomPanel`, and `Inspector` now receive `&A`, not `&mut A`.

Before:

```rust
fn ui(&mut self, app: &mut App, ui: &mut egui::Ui, cx: &mut PaneContext<'_, App>)
```

After:

```rust
fn ui(&mut self, app: &App, ui: &mut egui::Ui, cx: &mut PaneContext<'_, App>)
```

Move semantic mutations into commands or `Application::logic`. Local presentation state may remain in the pane itself.

## Actions become commands

`Action<T>` continues to work and aliases `Command<T, ()>`. Use `Command<Args, Output>` when callers/tests/agents need an execution result.

## Render-time task spawning is removed

`UiContext` exposes `TaskView`, not `TaskRuntime`. Register/invoke a command and call `cx.tasks()` in its handler, or start work from `Application::logic`.

`TaskSpawner` remains as a compatibility type alias for `TaskRuntime`; it is not a render-context field.

## Selection/navigation

Rendering calls `cx.select`, `cx.clear_selection`, `cx.open`, `cx.focus`, or `cx.close`, which enqueue typed `WorkbenchEffect`s. Do not mutate shared selection/navigation stores from widget callbacks.

## Events

Use `wb.on::<E>()` for application-level event reactions and `EventHub::subscribe::<E>()` for async service/worker subscriptions. Publishing never runs an application callback synchronously.

## Services

`Application::initialize_runtime(&RuntimeHandle)` is the native-resource-aware initialization hook. The root service scope is mutable during this hook, managed services then start and the scope becomes sealed.

Use child service scopes for runtime-dynamic workspace/window/document services instead of replacing root services after startup.

## Documents

Move dirty/save/recovery/undo semantics out of editor panes and into `DocumentManager`. Return `Pane::document()` for document-associated tabs.

## Testing

Use `egui-workbench-testing::HarnessBuilder` for command/event/service/document/shutdown tests that do not require rendering.
