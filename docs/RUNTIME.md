# Runtime kernel

## Ownership

`RuntimeKernel<A>` owns semantic execution independently of eframe. Construct it from `RuntimeKernelConfig<A>` with a command registry and `TaskRuntime`; optionally supply event handlers, services, managed services, documents, settings, and budgets.

`RuntimeKernel::new` performs bootstrap and startup. GUI hosts that must create native-resource-dependent services use the two-phase `bootstrap` -> application initialization -> `start` sequence.

## Tick contract

A tick performs:

1. command delivery up to the command budget;
2. event delivery up to the event budget;
3. follow-up command delivery using remaining command budget;
4. budget diagnostics;
5. document autosave scheduling;
6. finished-task metadata pruning;
7. shutdown state-machine advancement.

Commands and events created after a budget is exhausted remain queued for the next tick. This bounds pathological command/event chains without changing FIFO order inside the processed prefix.

## Command execution

`dispatch` records an execution as pending and queues it. Handler success stores serialized output and publishes `CommandSucceeded`; handler failure stores the error, creates an error notification, and publishes `CommandFailed`.

`RuntimeCommandContextExt` exposes `events()`, `tasks()`, and `documents()` from command handlers through the service registry.

## Startup

During bootstrap the kernel guarantees registered `EventHub`, `TaskRuntime`, and `DocumentManager` services. Managed-service startup runs after application initialization. Dependency cycles/missing dependencies/start failures leave the runtime in `Failed`; successful startup seals application-scope services and enters `Running`.

## Shutdown

`request_shutdown()` moves a running kernel to `CloseRequested`. Dirty documents create a `CheckingDocuments` blocker. Once resolved, services stop, task root cancellation is issued and tracked tasks are drained, persistence reaches its flush boundary, and phase becomes `Closing`.

The runtime intentionally exposes the state machine rather than calling process exit itself.
