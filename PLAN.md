# egui-workbench 0.4.0 Implementation Plan — Deterministic Runtime + Frame Host

## Status

Target release: `0.4.0`

Supersedes: the earlier `egui-workbench-0.4.0-implementation-plan.md`.

Primary repositories:

- `egui-workbench`
- `deterministic-rs`

Scope:

- correctness fixes carried forward from the previous 0.4 plan;
- a deterministic, host-independent Workbench machine;
- replacement of the `workbench-eframe` orchestration layer with a Workbench-owned frame/host stack;
- native desktop and WASM/browser hosts over the same semantic/frame contracts;
- hierarchical scopes and generation-safe lifetime ownership;
- a fully connected scoped service registry with typed factories;
- command authorization, schema, provenance, confirmation, and idempotency;
- safe persistence/resource semantics;
- multi-window support;
- extension/plugin contribution ownership and crash isolation;
- generic document/editor/history/derived-data infrastructure;
- deterministic-rs-driven scheduling, time, host events, faults, replay, reduction, and invariant checking;
- adversarial validation of both runtime semantics and UI/frame orchestration.

This release is intentionally architecture-heavy. `0.4.0` is the point at which Workbench stops treating the desktop event loop as an ambient environment and instead defines the application host protocol explicitly.

---

# 1. Release thesis

`0.3` established the beginnings of the semantic application runtime: commands, events, tasks, services, documents, undo, persistence, shutdown, docking, and an eframe shell.

The old 0.4 plan correctly moved runtime semantics behind explicit time/executor/filesystem/process abstractions and introduced deterministic-rs as a testing backend. It still left one large nondeterministic boundary:

```text
OS/browser event loop
        |
      eframe
        |
Workbench shell
        |
 RuntimeKernel
        |
deterministic-rs
```

That boundary is too high-level for the framework Workbench is becoming. Repaint scheduling, focus, window creation/destruction, input ordering, resize/close races, IME state, and asynchronous runtime completion can all participate in real application bugs.

The revised 0.4 architecture is therefore:

```text
                          Application<A>
                               |
                       WorkbenchBuilder
                               |
                        WorkbenchMachine
                +--------------+--------------+
                |                             |
          RuntimeKernel                   FrameKernel
       semantic application            host/UI reactor
                |                             |
       ScopeManager                    window/viewports
       CommandBus                      normalized input
       EventHub                        repaint scheduler
       ServiceHost                     egui frame bridge
       DocumentManager                 host effects
       Editor runtime                       |
       ExtensionManager                     |
       TaskRuntime                          |
                +--------------+-------------+
                               |
                        KernelEnvironment
                  clock / ids / executor /
                     timers / wake / trace
                               |
                 Host services via ServiceHost
                               |
          +--------------------+--------------------+
          |                    |                    |
       NativeHost            WebHost              SimHost
    winit + wgpu + OS     browser + WASM      deterministic-rs
          |                    |                    |
    native factories      browser factories   simulated factories
```

The authoritative application is the combination of `RuntimeKernel` and `FrameKernel`, driven by explicit input and host events.

Native desktop, browser/WASM, and deterministic simulation are interpreters of the same host contracts.

## 1.1 Architectural law

Simulation-enabled Workbench code must not obtain nondeterminism through ambient APIs.

It may not directly choose:

- wall/monotonic time;
- scheduler ordering;
- random IDs;
- filesystem results;
- process results;
- network results;
- host window/input ordering;
- repaint timing;
- service initialization ordering;
- extension process outcomes.

Those choices enter through explicit environment/service/host boundaries.

## 1.2 Determinism contract levels

0.4 defines three different contracts rather than claiming impossible cross-platform pixel determinism.

### Level A — semantic determinism

Given the same:

- initial semantic state;
- scenario operations;
- host/service observations;
- scheduler decisions;
- fault decisions;

the following must be identical:

- command results;
- document versions;
- scope/service/task lifecycle;
- extension lifecycle;
- semantic traces;
- canonical runtime state digest.

This is the strongest and release-critical contract.

### Level B — frame determinism

For the same build/target/font configuration and normalized host input:

- window/viewport state transitions;
- focus;
- repaint requests/deadlines;
- egui interaction outcomes;
- emitted host effects;
- semantic UI/accessibility structure;
- optionally clipped-primitive digests;

must replay consistently.

Cross-architecture float/font differences are not part of the Level B guarantee unless separately proven.

### Level C — visual/backend correctness

Pixels, GPU command timing, compositor behavior, driver behavior, OS window-manager behavior, and browser rendering remain integration-test concerns.

Screenshot/visual tests are useful but are not the authority for semantic correctness.

---

# 2. Non-goals for 0.4

- Do not rewrite `egui`.
- Do not rewrite `winit` or `wgpu`.
- Do not fork eframe wholesale. Replace its orchestration policy with Workbench-owned integration code and reuse lower-level ecosystem crates.
- Do not make GPU execution or compositor timing part of the deterministic contract.
- Do not require `A: Send + Sync` merely to support multiple windows.
- Do not expose native thread/process/filesystem concepts as mandatory kernel capabilities.
- Do not use Rust trait objects across dynamic-library/process ABI boundaries.
- Do not turn Workbench into a complete IDE/text editor/CAD system. Ship framework primitives and small reference editors.
- Do not make deterministic-rs a mandatory production dependency of the normal Workbench facade.
- Do not make browser capability absence look like runtime failure. Unsupported host capabilities are modeled explicitly.
- Do not preserve 0.3 APIs where doing so would preserve a correctness bug.
- Do not let deterministic tests use separate “mock-only” control paths that production does not use.

---

# 3. Crate layout

Target Workbench workspace:

```text
crates/
  workbench-core/                   pure IDs/types/contracts
  workbench-platform/               minimal kernel environment contracts
  workbench-runtime/                host-independent semantic runtime
  workbench-frame/                  deterministic frame/window reactor
  workbench-frame-egui/             RawInput/FullOutput egui bridge
  workbench-frame-native/           winit + egui-winit + wgpu native host
  workbench-frame-web/              WASM/browser host
  workbench-editor/                 generic document/editor framework
  workbench-extension/              extension ownership/lifecycle
  workbench-extension-protocol/     serialized out-of-process protocol
  workbench-outboard/               optional Outboard transport adapter
  workbench-ui/                     reusable egui widgets/themes
  workbench-testing/                headless/reference/model harnesses
  workbench/                        batteries-included facade

examples/
  empire-demo/
  editor-demo/
  multi-window-demo/
  extension-demo/
  web-demo/
  replay-demo/
```

The old `workbench-eframe` crate is removed after native parity is reached.

## 3.1 deterministic-rs integration crate

Keep the cross-repository dependency one-way and optional.

Preferred location:

```text
deterministic-rs/
  crates/
    deterministic-workbench/
```

`deterministic-workbench` depends on the Workbench semantic/frame contracts and deterministic-rs primitives. Normal Workbench builds do not depend on deterministic-rs.

During development use:

- a temporary super-workspace; or
- `[patch]` path overrides; or
- an integration lock file pinning both repository commits.

Released archives must remain independently buildable.

---

# 4. P0 correctness stabilization carried forward from the old plan

These bugs are fixed before major architectural migration so the refactor does not encode broken behavior.

## 4.1 Task scope cancellation poisoning

Current failure mode:

- cancelling a non-application scope leaves a cached cancellation token cancelled;
- recreating the same logical scope causes new tasks to inherit stale cancellation.

Required behavior:

- cancellation belongs to a concrete scope generation;
- destroy/cancel retires that generation;
- recreated logical scopes receive a new generation and token;
- task scopes no longer maintain an independent cancellation cache.

Acceptance:

1. create document scope generation N;
2. spawn task;
3. cancel/destroy N;
4. recreate same logical document scope as N+1;
5. spawn task;
6. new task runs normally;
7. stale handles from N cannot affect N+1.

## 4.2 Non-cancelable task handles

```rust
pub enum CancelResult {
    Requested,
    NotCancelable,
    AlreadyFinished,
}

impl<T> TaskHandle<T> {
    pub fn cancel(&self) -> CancelResult;
}
```

A `TaskHandle` must not expose a raw token that bypasses `TaskSpec::cancelable(false)`.

## 4.3 Command serialization failures

Replace silent `Value::Null` fallback:

```rust
pub fn try_new<Args: Serialize, Output>(
    command: Command<Args, Output>,
    args: Args,
) -> Result<CommandInvocation, CommandEncodingError>;
```

`unit()` may remain infallible.

Encoding failures are diagnostics/results, never dispatchable null arguments.

## 4.4 Document dirty/save-point identity

Separate:

- invalidation generation;
- semantic content version;
- backing-resource revision.

```rust
pub struct DocumentRecord {
    pub generation: u64,
    pub version: ContentVersionId,
    pub saved_version: Option<ContentVersionId>,
    pub resource_revision: Option<ResourceRevision>,
}

impl DocumentRecord {
    pub fn dirty(&self) -> bool {
        Some(self.version.clone()) != self.saved_version
    }
}
```

Required regression:

```text
open V1 -> edit V2 -> undo to V1 => clean
redo to V2 => dirty
```

## 4.5 Save As collision policy

```rust
pub enum SaveTargetPolicy {
    CreateNew,
    ReplaceIfRevision(ResourceRevision),
    ReplaceExisting,
}
```

`Save As` never silently overwrites an existing destination.

## 4.6 Dirty reload guard

```rust
pub enum ReloadPolicy {
    RequireClean,
    DiscardLocalChanges,
    Merge,
}
```

No internal API may silently discard dirty state.

## 4.7 Fully asynchronous shutdown

Remove synchronous `block_on()` from frame/runtime paths.

`RuntimeKernel::request_shutdown()` begins an explicit state machine covering:

- document save/confirmation;
- extension stop;
- service stop;
- task/worker drain/cancel;
- persistence flush;
- frame/window teardown.

The machine continues rendering progress/blockers while shutdown advances.

## 4.8 Managed service health

Health is operational, not metadata-only.

Support:

- scheduled health checks using kernel time;
- on-demand checks;
- `Healthy`, `Degraded`, `Failed`;
- health transition events;
- restart policy where declared;
- deterministic fault injection.

## 4.9 Lossless resource identity

Replace lossy file URI conversion with structured resources:

```rust
pub enum ResourceLocator {
    File(PathBuf),
    Uri(DocumentUri),
}
```

Serialized native paths use a byte-preserving/platform-aware encoding.

---

# 5. KernelEnvironment: minimal, locality-aware PAL

The old PAL was too desktop-shaped because it made filesystem/process and a `Send + Sync` task executor universal runtime fields.

0.4 narrows the always-present kernel environment to facilities required to advance the machine itself.

```rust
pub struct KernelEnvironment {
    pub clock: ClockHandle,
    pub ids: IdSourceHandle,
    pub executor: KernelExecutorHandle,
    pub timers: TimerHandle,
    pub wake: RuntimeWakeHandle,
    pub trace: TraceSinkHandle,
}
```

Host facilities such as filesystem, file dialogs, clipboard, notifications, network, worker pools, process launch, persistence stores, and secrets are services registered through `ServiceHost`.

## 5.1 Clock

```rust
pub trait RuntimeClock: 'static {
    fn monotonic_now(&self) -> MonoInstant;
    fn wall_now(&self) -> WallTimestamp;
}
```

`wall_now()` is an observation and must not be used for semantic ordering or IDs.

Use `MonoInstant` for:

- timers;
- debouncing;
- health scheduling;
- repaint deadlines;
- timeout policies.

## 5.2 IDs

```rust
pub trait IdSource: 'static {
    fn next(&self, domain: IdDomain) -> StableRuntimeId;
}
```

Prefer deterministic counters for ephemeral runtime identity even in production.

Persistent/public IDs may use a separate service/policy when cryptographic/global uniqueness is actually required.

## 5.3 Executor locality

The kernel must support browser and same-thread GUI semantics without forcing `Send + Sync`.

```rust
pub trait KernelExecutor: 'static {
    fn spawn_local(
        &self,
        spec: ExecutorTaskSpec,
        task: LocalBoxFuture<'static, ()>,
    ) -> Result<ExecutorTaskHandle, ExecutorError>;

    fn drive(
        &self,
        budget: DriveBudget,
    ) -> Result<DriveReport, ExecutorError>;
}
```

There is no `spawn_blocking()` in the kernel contract.

CPU-bound/blocking work goes through a scoped `WorkerPool` service.

Optional production-only Send work may be exposed by that service:

```rust
#[async_trait(?Send)]
pub trait WorkerPool: Service {
    async fn run(&self, job: WorkerJob) -> Result<WorkerOutput, WorkerError>;
}
```

This distinction is important:

- semantic async control flow stays local and deterministic;
- native worker threads are an explicit service boundary;
- browser workers can implement the same service when available;
- deterministic-rs can model completion ordering/faults without executing ambient blocking work.

## 5.4 Timers

```rust
pub trait TimerService: 'static {
    fn sleep_until(&self, deadline: MonoInstant) -> LocalBoxFuture<'static, ()>;
}
```

No `std::thread::sleep`, `tokio::time::sleep`, browser timer, or wall-clock polling occurs in semantic crates.

## 5.5 Runtime wake

The machine needs a single explicit wake abstraction:

```rust
pub enum WakeReason {
    TaskReady,
    TimerDue,
    RuntimeEvent,
    RepaintRequested(WindowId),
    ServiceChanged(ServiceInstanceId),
    External,
}

pub trait RuntimeWake: 'static {
    fn wake(&self, reason: WakeReason);
}
```

Native maps this to event-loop wake/user events.

Web maps it to browser scheduling.

Simulation records/schedules it as a deterministic host event.

## 5.6 No ambient runtime APIs

Simulation-enabled crates must not directly call:

- `Uuid::new_v4`;
- `rand::thread_rng`;
- `SystemTime::now`;
- `Instant::now`;
- `std::fs`;
- `tokio::fs`;
- `std::process::Command`;
- `std::thread::sleep`;
- direct Tokio spawn/blocking APIs;
- winit APIs;
- web-sys APIs;
- `requestAnimationFrame`;
- browser timers.

---

# 6. WorkbenchMachine: one explicit reactor

Introduce:

```rust
pub struct WorkbenchMachine<A> {
    runtime: RuntimeKernel<A>,
    frame: FrameKernel,
}

pub struct MachineInput {
    pub host_events: Vec<HostEvent>,
    pub operation_budget: MachineBudget,
}

pub struct MachineOutput {
    pub host_effects: Vec<HostEffect>,
    pub quiescence: QuiescenceState,
    pub trace_cursor: TraceCursor,
}
```

The machine is advanced explicitly:

```rust
impl<A> WorkbenchMachine<A> {
    pub fn step(
        &mut self,
        input: MachineInput,
    ) -> Result<MachineOutput, MachineError>;
}
```

## 6.1 Canonical step order

Each machine step uses a stable ordering contract.

```text
1. ingest ordered host events
2. update FrameKernel host/window/input state
3. drive controlled/local executor budget
4. collect task/service completions
5. process command budget
6. process event-delivery budget
7. advance scope/service/task lifecycle
8. advance documents/editors/extensions/shutdown
9. run requested egui frame(s)
10. translate FullOutput into HostEffects
11. enqueue repaint/wake/timer effects
12. evaluate invariants
13. emit canonical traces/state digest checkpoints
```

Changing this order is a behavioral change and needs determinism/replay tests.

## 6.2 Budgets

Use explicit budgets to prevent a producer from starving the frame/event loop:

```rust
pub struct MachineBudget {
    pub executor_polls: u32,
    pub commands: u32,
    pub events: u32,
    pub lifecycle_steps: u32,
    pub frames: u32,
}
```

Budgets are part of deterministic configuration and recorded in repro metadata.

---

# 7. FrameKernel: replace eframe orchestration

`workbench-frame` is host-independent.

It owns:

- semantic Workbench window identities;
- mapping to host viewport identities;
- normalized input queues;
- focus state;
- pointer/keyboard/IME routing state;
- visibility/minimized/suspended state;
- repaint deadlines;
- pending host effects;
- per-window egui frame state handles;
- frame lifecycle and close-request state.

It does not own:

- native window objects;
- DOM elements;
- GPU device/surface objects;
- OS clipboard;
- filesystem;
- browser permissions.

## 7.1 HostEvent

Initial contract:

```rust
pub enum HostEvent {
    Wake(WakeReason),

    WindowCreated {
        window: WindowId,
        host: HostWindowId,
        metrics: WindowMetrics,
    },

    WindowCloseRequested {
        window: WindowId,
    },

    WindowDestroyed {
        window: WindowId,
    },

    WindowFocused {
        window: WindowId,
        focused: bool,
    },

    WindowResized {
        window: WindowId,
        metrics: WindowMetrics,
    },

    WindowScaleChanged {
        window: WindowId,
        pixels_per_point: f32,
    },

    VisibilityChanged {
        window: WindowId,
        visibility: VisibilityState,
    },

    Input {
        window: WindowId,
        event: NormalizedInputEvent,
    },

    RepaintDue {
        window: WindowId,
        deadline: MonoInstant,
    },

    RenderPresented {
        window: WindowId,
        frame: FrameId,
    },

    RenderFailed {
        window: WindowId,
        frame: FrameId,
        error: RenderFailure,
    },
}
```

Host events must carry all information needed to replay the transition; code may not reread ambient host state during processing.

## 7.2 Normalized input

Define a Workbench-level input representation with conversions to egui `RawInput`.

It must include:

- pointer move/button/wheel;
- touch;
- key down/up;
- modifiers;
- text input;
- IME composition start/update/commit/cancel;
- focus;
- drag/drop;
- clipboard gesture eligibility;
- optional browser user-activation token;
- viewport metrics changes.

Keep raw OS/browser event objects out of semantic/frame state.

## 7.3 HostEffect

```rust
pub enum HostEffect {
    CreateWindow {
        window: WindowId,
        spec: WindowSpec,
    },

    DestroyWindow {
        window: WindowId,
    },

    SetWindowTitle {
        window: WindowId,
        title: String,
    },

    SetCursor {
        window: WindowId,
        cursor: CursorIcon,
    },

    SetIme {
        window: WindowId,
        request: ImeRequest,
    },

    RequestRepaint {
        window: WindowId,
        at: MonoInstant,
    },

    Render {
        window: WindowId,
        frame: FramePacket,
    },

    Accessibility {
        window: WindowId,
        update: AccessibilityUpdate,
    },

    CapturePointer {
        window: WindowId,
        capture: PointerCapture,
    },
}
```

File dialogs, clipboard, process launch, network, notifications, etc. remain scoped services rather than frame effects.

## 7.4 Frame invariants

At minimum:

- each live semantic `WindowId` maps to at most one live host window;
- no effect targets a destroyed window generation;
- focused window exists;
- focused editor/pane belongs to that window;
- pointer capture belongs to a live window/viewport;
- IME target belongs to a live focused input target;
- repaint deadline never moves backward due to stale work;
- hidden/suspended windows do not produce unbounded render loops;
- a close request cannot destroy dirty semantic state without runtime policy;
- `WindowDestroyed` eventually tears down window scope resources;
- stale render results cannot mutate a recreated window generation.

---

# 8. `workbench-frame-egui`: deterministic egui bridge

The egui integration is explicit:

```text
normalized Workbench host input
        ->
build egui::RawInput
        ->
egui::Context::run(...)
        ->
egui::FullOutput
        ->
Workbench host effects + paint packet
```

## 8.1 Time

`RawInput.time` and `predicted_dt` are sourced from `KernelEnvironment`, never ambient host time.

In simulation they come from deterministic-rs virtual time.

## 8.2 Repaint

All `request_repaint` / delayed repaint outcomes are converted into explicit `HostEffect::RequestRepaint`.

The host does not independently invent repaint semantics.

## 8.3 Viewports

Workbench `WindowId` remains authoritative.

egui viewport IDs and native/browser handles are adapter identities.

No runtime subsystem stores an egui viewport ID as semantic window identity.

## 8.4 Platform output

Translate egui platform output through defined effects/services.

Examples:

- cursor icon -> frame effect;
- IME request -> frame effect;
- open URL -> `OpenExternal` service command;
- clipboard copy -> `Clipboard` service;
- accessibility -> frame effect;
- viewport commands -> frame/window effects.

Do not let `workbench-frame-egui` directly call OS/browser APIs.

## 8.5 Frame digest

Provide optional canonical frame diagnostics:

```rust
pub struct FrameDigest {
    pub window: WindowId,
    pub frame: FrameId,
    pub interaction_digest: Digest,
    pub accessibility_digest: Option<Digest>,
    pub primitive_digest: Option<Digest>,
}
```

The release gate should rely primarily on interaction/accessibility/host-effect digests, not pixels.

---

# 9. NativeHost

`workbench-frame-native` owns desktop-specific resources.

Expected dependencies:

- `winit`;
- `egui-winit` where useful for event translation;
- `wgpu`;
- `egui-wgpu`;
- platform integration crates as needed.

Responsibilities:

- event-loop bootstrap;
- actual window creation/destruction;
- native input normalization;
- mapping event-loop wake/user events to `HostEvent::Wake`;
- surface/device setup;
- rendering `FramePacket`;
- DPI/scale/resize handling;
- IME and accessibility integration;
- native lifecycle/suspend/resume;
- translation of host errors into explicit events.

## 9.1 No semantic ownership

NativeHost may cache backend resources keyed by `(WindowId, generation)`, but it does not own:

- document lifetime;
- extension lifetime;
- command state;
- save decisions;
- shutdown policy;
- editor ownership.

## 9.2 Native frame loop

Conceptual loop:

```text
winit event
    -> normalize HostEvent
    -> WorkbenchMachine::step
    -> interpret HostEffects
    -> request OS redraw/wake as necessary
```

When no work is due, the event loop sleeps until the earliest explicit wake/repaint deadline.

## 9.3 eframe parity checklist before deletion

Before removing `workbench-eframe`, NativeHost must demonstrate:

- single-window launch;
- resize/DPI;
- repaint-after async task;
- clipboard;
- text/IME;
- file drop;
- accessibility;
- persistence bootstrap;
- clean/dirty close flow;
- multiple viewports/windows;
- renderer recovery from surface loss;
- shutdown;
- macOS/Windows/Linux smoke behavior.

---

# 10. WebHost / WASM

`workbench-frame-web` is a first-class host, not a pile of `cfg(target_arch = "wasm32")` branches inside native code.

Responsibilities:

- browser bootstrap;
- canvas creation/attachment;
- DOM/browser event normalization;
- browser focus/visibility lifecycle;
- IME/text bridge;
- `requestAnimationFrame` scheduling as interpretation of `RequestRepaint`;
- timers/wake integration;
- WebGPU or supported egui-wgpu web rendering;
- browser resize/device-pixel-ratio handling;
- accessibility bridge where feasible;
- panic/error reporting into Workbench diagnostics.

## 10.1 Browser capability model

Browser host facilities are registered as services based on actual capability/permission support.

Examples:

```text
Clipboard
FileOpen
FileSave
PersistentStorage
OpenExternal
Network
WorkerPool
Notifications
Secrets
ProcessHost
```

`ProcessHost` is normally absent.

A service lookup can distinguish:

- available;
- available with constraints;
- permission required;
- user activation required;
- unsupported.

Do not synthesize a fake process implementation to satisfy a universal trait.

## 10.2 User activation

Some browser operations require a trusted user gesture.

Normalize user activation into a short-lived host token:

```rust
pub struct UserActivationToken {
    id: ActivationId,
    expires_at: MonoInstant,
}
```

Invocation context may carry one.

Browser service implementations validate it.

Deterministic simulation can explicitly test:

- valid activation;
- expired activation;
- no activation;
- permission denial;
- user cancellation.

## 10.3 WASM execution

The semantic kernel is locality-safe and does not require `Send`.

Use the same `KernelExecutor` contract.

Production web implementation may use `wasm_bindgen_futures::spawn_local` internally, but semantic crates never call it directly.

Optional web workers are exposed through `WorkerPool`, not through the core executor.

## 10.4 Web persistence

Provide service implementations for browser-backed persistence, initially:

- IndexedDB for durable structured data;
- browser storage only where size/semantics are sufficient;
- explicit versioning/migration;
- failure/quota/permission results visible to the runtime.

Do not make browser persistence pretend to have POSIX rename/fsync semantics.

Document persistence is expressed through higher-level resource providers where raw filesystem semantics do not exist.

---

# 11. ScopeManager: one lifetime graph

Carry forward the old plan and make it authoritative for every managed resource.

Core IDs:

- `WindowId`
- `ExtensionId`
- `ScopeId`
- `EditorKind`
- `EditorInstanceId`
- `EditorGroupId`
- `ContentVersionId`
- `ContributionId`
- `PrincipalId`
- `ServiceInstanceId`
- `ServiceFactoryId`
- `FrameId`
- `HostWindowId`

```rust
pub enum RuntimeScopeId {
    Application,
    Workspace(WorkspaceId),
    Window(WindowId),
    Document(DocumentId),
    Extension(ExtensionId),
    Custom(ScopeId),
}
```

Each concrete scope handle includes a generation.

```rust
pub struct ScopeRef {
    pub id: RuntimeScopeId,
    pub generation: u64,
}
```

## 11.1 ScopeNode

```rust
struct ScopeNode {
    id: RuntimeScopeId,
    generation: u64,
    parent: Option<ScopeRef>,
    children: BTreeSet<RuntimeScopeId>,
    state: ScopeState,
    cancellation: ScopeCancellation,
    owned_services: BTreeSet<ServiceInstanceId>,
    owned_tasks: BTreeSet<TaskId>,
    owned_workers: BTreeSet<WorkerId>,
    owned_contributions: BTreeSet<ContributionId>,
}
```

## 11.2 Responsibilities

- validate parentage;
- prevent cycles;
- create child generations;
- deterministic child-first teardown;
- expose cancellation;
- reject stale-generation mutation;
- own service instances/factories;
- own tasks/workers;
- own extension contributions;
- coordinate document/window/editor scopes;
- emit traceable lifecycle events.

## 11.3 Replace parallel scope models

Migrate:

- old `TaskScope`;
- old `UndoScope`;
- service scope strings;
- window-local strings;
- command target context;

onto generation-safe runtime scope IDs.

---

# 12. ServiceHost: fully connect registry + factories

0.4 must finish the service system rather than merely exposing a registry type.

The ServiceHost is the dependency/lifecycle container for both application services and host capability services.

## 12.1 Typed public API

Desired ergonomics:

```rust
wb.services()
    .register::<ProjectIndex>(
        ServiceDescriptor::new("project.index")
            .scope(ServiceScope::Workspace)
            .startup(StartupPolicy::Lazy)
            .health(HealthPolicy::Periodic(...)),
        ProjectIndexFactory::new(),
    )?;
```

Host bootstrap:

```rust
services.register::<dyn Clipboard>(
    ServiceDescriptor::new("host.clipboard")
        .scope(ServiceScope::Application),
    NativeClipboardFactory::new(),
)?;
```

Web may register a different factory or not register the capability.

## 12.2 ServiceKey

Service identity must not be “TypeId only”.

```rust
pub struct ServiceKey {
    pub type_id: TypeId,
    pub name: ServiceId,
}
```

This permits multiple implementations of one interface.

## 12.3 Factory contract

Typed facade:

```rust
#[async_trait(?Send)]
pub trait ServiceFactory<S: ?Sized + Service>: 'static {
    async fn create(
        &self,
        cx: ServiceFactoryContext<'_>,
    ) -> Result<ServiceHandle<S>, ServiceError>;
}
```

Erasure happens behind the registry boundary.

`ServiceFactoryContext` exposes only controlled facilities:

- target `ScopeRef`;
- dependency resolver;
- kernel clock/timers;
- scoped task spawner;
- principal/capabilities;
- trace;
- service configuration.

It does not expose arbitrary runtime mutable state.

## 12.4 Factory metadata

```rust
pub struct ServiceDescriptor {
    pub key: ServiceKey,
    pub scope: ServiceScope,
    pub startup: StartupPolicy,
    pub restart: RestartPolicy,
    pub health: HealthPolicy,
    pub dependencies: Vec<ServiceDependency>,
    pub required_capabilities: CapabilitySet,
}
```

## 12.5 States

```rust
pub enum ServiceState {
    Declared,
    Starting,
    Ready,
    Degraded,
    Stopping,
    Stopped,
    Failed(ServiceFailure),
}
```

State transitions are traceable and validated.

## 12.6 Lookup and shadowing

Lookup is scope-aware.

Default resolution:

```text
requesting scope
    -> parent
    -> ...
    -> application
```

Child scope registrations may shadow parent services only when descriptor policy permits it.

Resolution order must be deterministic. Never depend on randomized hash iteration.

## 12.7 Dependency graph

Factories declare dependencies.

ServiceHost must:

- detect cycles before making a service visible;
- start dependencies first;
- use stable ordering for independent dependencies;
- stop dependents before dependencies;
- report dependency failure causally;
- ensure a service cannot remain `Ready` with a destroyed required dependency scope.

## 12.8 Lazy vs eager

Support:

- eager on scope creation;
- lazy on first request;
- explicit/manual.

A lazy factory start race must collapse to one in-flight creation.

## 12.9 Generation safety

A factory that finishes after its scope was destroyed must not install its service.

Required race:

```text
request service
factory awaits
scope destroyed
factory resolves Ready
=> result discarded/closed, never installed
```

## 12.10 Health and restart

Health checks use deterministic timers.

Restart decisions are explicit state-machine transitions, not hidden Tokio retry loops.

Fault/restart timing enters deterministic-rs decisions where nondeterministic.

## 12.11 Teardown

Scope destruction:

1. mark scope stopping;
2. reject new service starts;
3. stop dependents;
4. cancel scoped tasks/workers;
5. await bounded stop hooks;
6. remove service instances;
7. invalidate generation;
8. emit lifecycle completion.

## 12.12 Host capability services

At minimum define portable service contracts for:

- `FileSystem` where true filesystem semantics exist;
- `ResourceProvider`;
- `FileDialog`;
- `FileWatcher`;
- `Clipboard`;
- `OpenExternal`;
- `AppPaths`;
- `SecretStore`;
- `SystemNotifications`;
- `WorkerPool`;
- `ProcessHost`;
- optional `NetworkHost`;
- persistence store(s).

These are services, not fields in `KernelEnvironment`.

---

# 13. Commands: authorization, schema, provenance, idempotency

Carry forward the old command architecture.

## 13.1 Principal

```rust
pub enum Principal {
    User,
    Agent(PrincipalId),
    Extension(ExtensionId),
    Automation(PrincipalId),
    Framework,
}
```

## 13.2 Capabilities

Initial set:

```rust
pub enum Capability {
    DocumentRead,
    DocumentWrite,
    FileSystemRead,
    FileSystemWrite,
    Network,
    ProcessLaunch,
    ClipboardRead,
    ClipboardWrite,
    Secrets,
    WindowManagement,
    ExtensionManagement,
    DestructiveWorkspaceMutation,
}
```

Service-specific capability subtypes may be added without weakening the shared enforcement path.

## 13.3 InvocationContext

```rust
pub struct InvocationContext {
    pub principal: Principal,
    pub source: CommandSource,
    pub workspace: Option<WorkspaceId>,
    pub window: Option<WindowId>,
    pub document: Option<DocumentId>,
    pub activation: Option<UserActivationToken>,
}
```

## 13.4 Enforcement pipeline

All invocations use:

```text
encode/schema
 -> context enablement
 -> capability authorization
 -> host/user-activation preconditions
 -> confirmation
 -> execution-ID dedupe
 -> handler
```

UI, agents, extensions, automation, programmatic callers, and replay use the same pipeline.

## 13.5 Schemas

Support optional JSON Schema metadata, likely with `schemars`.

0.4-native and agent/extension-facing commands provide schemas.

## 13.6 Execution ID dedupe

Externally supplied `CommandExecutionId` indexes pending/completed execution records.

Retrying the same execution ID returns/observes the original execution rather than re-running an idempotent-sensitive operation.

The dedupe index is bounded and explicitly persisted only when required by protocol semantics.

---

# 14. Resource and persistence architecture

The old raw filesystem abstraction remains useful for true native filesystems, but 0.4 must not force browser resources through POSIX semantics.

## 14.1 ResourceProvider

Introduce a higher-level portable contract:

```rust
#[async_trait(?Send)]
pub trait ResourceProvider: Service {
    async fn read(
        &self,
        locator: &ResourceLocator,
    ) -> Result<ResourceSnapshot, ResourceError>;

    async fn write(
        &self,
        request: ResourceWriteRequest,
    ) -> Result<ResourceWriteResult, ResourceError>;

    async fn metadata(
        &self,
        locator: &ResourceLocator,
    ) -> Result<ResourceMetadata, ResourceError>;
}
```

Native file provider uses `FileSystem`.

Browser-backed providers may use handles/IndexedDB/server resources.

## 14.2 Native filesystem safe-save primitives

Native `FileSystem` must model:

- read;
- metadata/revision;
- parent creation;
- temporary sibling creation;
- write;
- data sync;
- rename/replace;
- directory sync where supported;
- remove;
- watcher observations.

Atomic-save policy remains above raw filesystem operations so deterministic-fs can inject faults at every durability boundary.

## 14.3 ResourceRevision

Backing-store concurrency token remains distinct from `ContentVersionId`.

No timestamp is assumed to be a valid revision token.

---

# 15. Multi-window architecture

Window lifetime is semantic and scope-owned.

Host windows are replaceable realizations.

## 15.1 Window state

```rust
pub struct WindowState {
    pub scope: ScopeRef,
    pub dock_state: DockState<PaneRef>,
    pub active_activity: Option<ActivityId>,
    pub overlays: OverlayState,
    pub key_state: KeyboardState,
    pub focused_editor: Option<EditorInstanceId>,
    pub host_generation: u64,
}
```

Application model `A` remains shared unless the downstream application explicitly chooses another architecture.

## 15.2 Targeted effects

All shell/window operations are targeted:

```rust
pub struct WindowEffect {
    pub target: WindowTarget,
    pub effect: WorkbenchEffect,
}
```

`WindowTarget`:

- current;
- specific;
- primary;
- all.

## 15.3 Window-aware context keys

No single global `workbench.activePane`.

Context evaluation always has an explicit window/context scope.

## 15.4 Documents across windows

One document may have multiple editor sessions across windows.

Closing a view:

- destroys that editor session;
- does not close the document unless it is the last view and policy says so;
- does not cancel tasks/services belonging to another window;
- preserves shared document version/save state.

## 15.5 Deterministic window races

Simulation must cover:

- close request while save runs;
- async result arriving after window scope destruction;
- editor move between windows while derived work finishes;
- focus change concurrent with command-palette invocation;
- window recreation with stale host event;
- delayed `WindowDestroyed`;
- repaint due after close;
- renderer failure/surface recreation.

---

# 16. Extension and plugin system

Carry forward contribution ownership and make lifecycle deterministic.

## 16.1 ContributionOwner

```rust
pub enum ContributionOwner {
    Framework,
    Application,
    Extension(ExtensionId),
}
```

Every dynamic contribution has:

- `ContributionId`;
- owner;
- owner scope generation.

Registration returns a handle.

## 16.2 Transactional registration

```rust
let mut tx = extensions.begin("org.example.foo", manifest)?;

tx.command(...);
tx.pane(...);
tx.menu(...);
tx.service(...);
tx.service_factory(...);
tx.document_codec(...);
tx.resource_provider(...);
tx.editor(...);

let handle = tx.commit()?;
```

Nothing becomes visible until validation/commit succeeds.

## 16.3 Extension scope

Each loaded extension receives an extension scope.

Its:

- services;
- factories;
- tasks;
- workers;
- subscriptions;
- commands;
- editor registrations;
- panes;
- document/resource providers;

are owned by that scope/contribution transaction.

## 16.4 Unload protocol

1. mark extension stopping;
2. reject new invocations from extension principal;
3. freeze/remove activation of contributions;
4. resolve affected panes/editors/documents according to policy;
5. stop extension services;
6. cancel extension tasks/workers;
7. tear down out-of-process transport;
8. remove all contributions;
9. destroy extension scope;
10. emit `ExtensionUnloaded`.

Failures produce explicit `Failed`/`Degraded` states rather than a half-unloaded invisible condition.

## 16.5 In-process extension

```rust
pub trait WorkbenchExtension<A> {
    fn manifest(&self) -> ExtensionManifest;

    fn contribute(
        &self,
        tx: &mut ExtensionTransaction<A>,
    ) -> Result<(), ExtensionError>;
}
```

Compile-time compatibility.

## 16.6 Out-of-process extension

Use `workbench-extension-protocol`.

May contribute serialized/declarative forms for:

- commands;
- menus/toolbars/context menus;
- resource/document providers;
- background services;
- diagnostics/output;
- declarative panels/views;
- agent tools.

No Rust trait object or arbitrary egui closure crosses the process boundary.

## 16.7 Outboard adapter

`workbench-outboard` owns:

- process launch through capability/service boundary;
- transport;
- reconnect;
- crash isolation;
- process lifecycle.

Workbench owns:

- semantics;
- capabilities;
- contribution ownership;
- execution IDs;
- lifecycle policy.

---

# 17. Document model 0.4

## 17.1 Three separate identities

Never conflate:

```text
generation
    cache/observer invalidation counter

ContentVersionId
    semantic history state identity

ResourceRevision
    backing-store optimistic concurrency identity
```

## 17.2 Events

Stable traceable events:

- `DocumentOpened`
- `DocumentChanged { from, to, generation }`
- `DocumentSaved { version, resource_revision }`
- `DocumentConflict`
- `DocumentReloaded`
- `DocumentRecovered`
- `DocumentClosed`

## 17.3 History independent of persistence codec

```rust
pub enum HistoryMode {
    Snapshot,
    Operation,
    Custom,
    Disabled,
}
```

Persistence serialization is not the universal undo mechanism.

---

# 18. `workbench-editor`

A document is persistent semantic content.

An editor session is one view onto it.

## 18.1 Session

```rust
pub struct EditorSession {
    pub id: EditorInstanceId,
    pub document: DocumentId,
    pub editor: EditorKind,
    pub window: WindowId,
    pub group: EditorGroupId,
}
```

View-only state includes:

- cursor;
- selection;
- camera;
- scroll;
- expanded nodes;
- active tool;
- temporary interaction state.

It does not dirty the document unless converted into a semantic document edit.

## 18.2 Editor registration

```rust
wb.editor::<ProjectEditor>("project.editor")
    .documents(["project"])
    .title("Project")
    .priority(100);
```

```rust
pub struct EditorDescriptor {
    pub id: EditorKind,
    pub accepted_documents: Vec<DocumentKind>,
    pub title: String,
    pub priority: i32,
    pub capabilities: EditorCapabilities,
}
```

## 18.3 Editor trait

Rendering is semantically read-only:

```rust
pub trait Editor<A>: 'static {
    fn ui(
        &mut self,
        app: &A,
        document: &DocumentSnapshot,
        ui: &mut egui::Ui,
        cx: &mut EditorContext<'_, A>,
    );
}
```

`EditorContext` queues:

- semantic edits;
- commands;
- frame/shell intents.

It does not expose mutable document contents.

## 18.4 Transactional edits

```rust
pub struct DocumentEditInvocation {
    pub document: DocumentId,
    pub edit_kind: EditKind,
    pub payload: serde_json::Value,
    pub base_version: ContentVersionId,
    pub principal: Principal,
}
```

Apply path:

1. validate document;
2. authorize;
3. validate base version/conflict policy;
4. apply atomically;
5. create history record;
6. allocate content version;
7. increment generation;
8. publish change event;
9. mark derived data stale;
10. request repaint via explicit wake/frame path.

## 18.5 History implementations

### SnapshotHistory

Small/reference documents only.

### OperationHistory

Stores semantic edit plus undo token.

Undo/redo restore version identity correctly.

### CustomHistory

Document implementation owns checkpoint/branch strategy.

Support coalescing for:

- typing;
- drags;
- slider/tool gestures;
- grouped structured edits.

## 18.6 Derived data

```rust
pub struct DerivedArtifact<T> {
    pub document: DocumentId,
    pub based_on: ContentVersionId,
    pub value: T,
}
```

Store by:

```text
(DocumentId, ContentVersionId, DerivedKey)
```

`commit_if_current()` rejects stale work.

Use for:

- syntax/validation;
- indexes;
- thumbnails;
- compilation;
- simulation;
- CAD tessellation/BVH/diagnostics;
- previews.

## 18.7 Editor groups

Groups may:

- hold tabs;
- split/move sessions;
- move sessions between windows;
- preserve view state;
- focus an existing editor;
- restore layouts.

## 18.8 Reference editors

Ship:

1. text editor:
   - range edits;
   - typing coalescing;
   - cursor/selection view state;
   - save/undo/redo;
   - async word/line stats.

2. structured JSON editor:
   - tree + raw views;
   - path operations: set/insert/remove/move;
   - shared history/save point.

3. non-UI CAD-style model:
   - semantic entity IDs;
   - operation history;
   - simulated derived tessellation;
   - stale-result rejection.

---

# 19. deterministic-rs changes required by Workbench

The old plan required only incremental `ControlledExecutor::step/drive`.

The frame-host architecture needs a broader but still general-purpose deterministic-rs evolution.

These changes should remain generic and useful outside Workbench.

## 19.1 D0 — incremental controlled execution

Add:

```rust
pub enum StepOutcome {
    Polled(TaskId),
    AdvancedTime(SimInstant),
    DeliveredExternal(ExternalEventId),
    Idle,
    Completed,
}

impl ControlledExecutor {
    pub fn step(
        &mut self,
        decisions: &mut dyn DecisionSource,
    ) -> Result<StepOutcome, ExecutorError>;

    pub fn drive(
        &mut self,
        decisions: &mut dyn DecisionSource,
        budget: DriveBudget,
    ) -> Result<DriveReport, ExecutorError>;
}
```

`run()` becomes a loop over the same primitive so there is one scheduler semantics.

## 19.2 D1 — local/non-Send controlled tasks

Controlled simulation must support UI/runtime futures that are not `Send`.

Introduce a local controlled task API.

```rust
pub trait ControlledSpawner {
    fn spawn_local(
        &self,
        spec: TaskSpec,
        future: LocalBoxFuture<'static, ()>,
    ) -> Result<TaskId, SpawnError>;
}
```

The simulator itself may run on one thread.

`Send` is metadata/capability, not a requirement for semantic tasks.

This directly supports:

- WASM;
- same-thread UI state;
- non-`Send` application models.

## 19.3 D2 — external event queue

Add a generic deterministic external-event facility.

```rust
pub struct ScheduledExternalEvent<E> {
    pub id: ExternalEventId,
    pub due: SimInstant,
    pub source: ExternalSourceId,
    pub payload: E,
}
```

Required operations:

- enqueue now;
- enqueue at time;
- cancel;
- choose among simultaneously deliverable external events;
- record delivery decision;
- replay exact delivery;
- expose causal relation to generated events/effects.

Workbench uses this for:

- input;
- window events;
- wakeups;
- service completion;
- extension/process observations;
- repaint deadlines.

The abstraction must remain generic.

## 19.4 D3 — decision classes

Decision tapes should classify choices:

```rust
pub enum DecisionClass {
    Scheduler,
    ExternalEvent,
    Fault,
    TimeAdvance,
    Scenario,
    Custom(String),
}
```

This enables reducers to remove irrelevant classes independently.

User/scenario actions remain explicit scenario input, not random scheduler decisions.

## 19.5 D4 — scenario attachments

Rev the `.dtrepro` format compatibly to permit typed/opaque scenario attachments.

Example metadata:

```text
application = egui-workbench
application_version = 0.4.0
scenario_schema = workbench-op/v1
scenario_attachment = ops.cbor
build_fingerprint = ...
font_fingerprint = ...
machine_budget = ...
```

Do not encode large operation sequences into diagnostic strings.

## 19.6 D5 — hierarchical causal trace

Add/extend causal IDs so traces can express:

```text
host input
 -> command
 -> task
 -> service call
 -> wake
 -> frame
 -> host effect
```

Observers must not affect decision order.

## 19.7 D6 — state digest hooks

Provide an application-defined canonical digest hook:

```rust
pub trait StateDigest {
    fn write_digest(&self, out: &mut DigestWriter);
}
```

Support multiple named digest domains:

- semantic;
- frame;
- world/service;
- combined.

## 19.8 D7 — hierarchical reduction

Reducer should separately minimize:

1. scenario operations;
2. external host events;
3. scheduler choices;
4. injected faults;
5. time advances.

Preserve a declared `FailureSignature`.

Support sparse replay where irrelevant decisions may be omitted.

## 19.9 D8 — counterfactual mutation

Expose systematic mutation helpers:

- choose different runnable task;
- delay/advance an external event;
- remove fault;
- replace fault outcome;
- suppress scenario operation;
- change simultaneous-event ordering.

The validation workflow uses counterfactual success to demonstrate causal relevance.

## 19.10 D9 — deterministic event-loop driver

Add a generic adapter for host-reactor style systems:

```rust
pub trait DeterministicMachine {
    type Event;
    type Effect;
    type Error;

    fn inject(&mut self, event: Self::Event) -> Result<(), Self::Error>;
    fn step(&mut self) -> Result<Vec<Self::Effect>, Self::Error>;
    fn quiescence(&self) -> Quiescence;
}
```

The exact generic API may differ, but deterministic-rs needs a reusable pattern for systems that alternate:

```text
external event -> internal progress -> effects -> modeled world -> new events
```

Do not hard-code Workbench types into deterministic-rs core.

## 19.11 D10 — escape audit expansion

Extend escape auditing to catch direct use of:

- winit/event-loop APIs in simulation-enabled crates;
- web-sys timer/event APIs;
- `requestAnimationFrame`;
- random hash seeds where iteration affects behavior;
- ambient thread spawn;
- direct blocking APIs.

Permit narrow adapter-crate allowlists.

---

# 20. `deterministic-workbench` adapter

This crate binds the generic simulator to Workbench.

It implements/provides:

- deterministic clock;
- deterministic ID source;
- deterministic kernel executor;
- deterministic timer service;
- deterministic runtime wake;
- deterministic trace sink;
- `SimHost`;
- deterministic host-service factories;
- deterministic filesystem/resource worlds;
- deterministic extension/process world;
- scenario runner;
- state digest;
- Workbench invariant set;
- Workbench failure signatures.

## 20.1 SimHost

SimHost interprets `HostEffect`.

Examples:

```text
CreateWindow
    -> create virtual host window
    -> schedule WindowCreated

RequestRepaint(t)
    -> schedule RepaintDue at t

DestroyWindow
    -> choose immediate/delayed destruction according to model/fault
    -> schedule WindowDestroyed

Render
    -> record frame digest
    -> optionally schedule RenderPresented/RenderFailed
```

## 20.2 Virtual display model

Configurable:

- number of screens;
- dimensions;
- scale factors;
- window constraints;
- visibility;
- focus policy.

The simulator does not rasterize pixels unless a specialized test explicitly wants CPU rendering.

## 20.3 Simulated host service factories

At minimum:

- deterministic resource provider/filesystem;
- clipboard;
- file dialog;
- watcher;
- open-external;
- worker pool;
- process/extension world;
- network where needed;
- persistence store.

Each exposes typed faults.

---

# 21. Workbench scenarios

Keep scenario inputs separate from scheduler decisions.

```rust
pub enum WorkbenchOp {
    Invoke(CommandInvocation),
    Edit(DocumentEditInvocation),

    OpenDocument(ResourceLocator),
    CloseDocument(DocumentId),

    OpenWindow(WindowSpec),
    CloseWindow(WindowId),
    FocusWindow(WindowId),

    OpenEditor(EditorOpenRequest),
    MoveEditor(EditorMoveRequest),
    CloseEditor(EditorInstanceId),

    LoadExtension(ExtensionSpec),
    UnloadExtension(ExtensionId),

    ResolveDocumentConflict(ConflictResolution),
    RespondToConfirmation(ConfirmationResponse),

    InjectInput {
        window: WindowId,
        event: NormalizedInputEvent,
    },

    RequestShutdown,
    ResolveShutdown(ShutdownResolution),
}
```

Scenario generation may be model-based, but generated actions are recorded as scenario input.

---

# 22. Trace model

Workbench semantic trace events include:

- command queued/started/succeeded/failed;
- command authorization/confirmation;
- event published/delivered;
- scope created/stopping/destroyed;
- task spawned/cancelled/completed;
- service declared/starting/ready/degraded/stopping/failed;
- service dependency resolution;
- document opened/edited/saved/conflicted/recovered/closed;
- editor opened/moved/closed;
- extension loaded/crashed/unloaded;
- window requested/created/focused/close-requested/destroyed;
- normalized input accepted;
- frame started/completed;
- repaint requested/due;
- host effect emitted/interpreted;
- shutdown transition.

All traces:

- carry causal IDs;
- use stable identifiers;
- are observer-invariant;
- avoid pointer addresses;
- avoid wall-clock timestamps for ordering.

---

# 23. Invariants and failure signatures

## 23.1 Runtime invariants

- no task belongs to destroyed scope generation;
- no managed service is `Ready` with a destroyed required dependency scope;
- no service instance survives owner scope destruction;
- no stale factory completion installs into a recreated scope;
- no editor references a closed/missing document;
- no duplicate singleton pane in one window;
- no pending command remains after quiescence unless live work owns it;
- save point references a reachable content version;
- clean document means current version equals saved version;
- current derived artifact matches current content version;
- extension contributions do not survive extension destruction;
- window-local context references only live entities;
- shutdown transitions are legal and eventually quiesce without intentional blockers.

## 23.2 Frame invariants

- no host effect targets stale/destroyed window generation;
- focus points to a live window;
- pointer capture/IME points to live targets;
- no closed window keeps generating repaint effects;
- semantic window count and host mapping are internally consistent;
- repaint deadline ordering is valid;
- one host event is consumed at most once;
- stale `WindowDestroyed` cannot destroy a new generation.

## 23.3 Service invariants

- factory dependency graph acyclic;
- one lazy singleton start in flight per `(service, scope generation)`;
- dependents stop before dependencies;
- failed transaction leaves zero visible contributions/services;
- capability-denied factory cannot reach privileged service operation.

## 23.4 FailureSignature

A signature must be stable enough for reduction.

Examples:

```text
InvariantViolation(kind, semantic_ids...)
UnexpectedCommandResult(command, class)
DocumentVersionMismatch(document, expected, actual)
StaleHostEffect(window_generation, effect_kind)
ServiceLifecycleViolation(service, transition)
ReplayDivergence(trace_index, domain)
Panic(component, normalized_site)
```

---

# 24. Fault campaigns

## 24.1 Documents/storage

- failure after temp write before replace;
- write failure;
- sync failure;
- replace/rename failure;
- external revision change during save;
- autosave races edit;
- recovery snapshot plus external change;
- quota/out-of-space/read-only/short write;
- browser persistence quota/permission failure.

## 24.2 Tasks/scheduler

- completion immediately before cancel;
- cancel immediately before completion;
- stale derived task completes after newer edit;
- worker completion after scope destruction;
- service stop races task completion;
- timer and user input due simultaneously.

## 24.3 Services/factories

- dependency factory fails;
- factory completes after owner scope closes;
- lazy singleton requested concurrently;
- health fails during dependent operation;
- restart occurs during shutdown;
- browser capability disappears/permission denied.

## 24.4 Extensions

- process crash during command;
- crash while resource provider owns open documents;
- unload during worker activity;
- restart retries stale execution ID;
- denied capability;
- transport disconnect during contribution transaction.

## 24.5 Windows/UI

- close request while save in flight;
- window destroyed late;
- stale resize/focus event after window recreation;
- same document in two windows and one closes;
- editor moved while derived result completes;
- command palette invocation races focus change;
- repaint deadline races close;
- IME commit races editor close;
- pointer capture target disappears;
- render surface fails and recreates.

## 24.6 Shutdown

- dirty document conflict;
- service stop failure;
- persistence flush failure;
- extension crash;
- uncooperative task;
- web page visibility/suspend during shutdown;
- window destroy before semantic shutdown completes.

---

# 25. Deterministic UI/model-based testing

0.4 should add model-based UI/frame testing without making pixels authoritative.

## 25.1 Input generators

Generate constrained sequences of:

- pointer motion/click/drag;
- keyboard shortcuts;
- text/IME;
- focus changes;
- resize/DPI changes;
- window close/open;
- tab moves;
- editor operations.

Generators know enough semantic structure to target live controls/entities rather than random screen coordinates only.

## 25.2 Semantic targeting

Expose test-only semantic widget/action IDs where possible.

A generated action may mean:

```text
activate command "workbench.save"
drag editor E12 to group G3
focus document D7
close window W2
```

The adapter can translate these into normalized input when a true input-path test is needed.

This permits both:

- high-level semantic model testing;
- low-level input delivery testing.

## 25.3 Reduction

A failing UI sequence should reduce from hundreds of events to the smallest causal sequence while preserving failure signature.

Example:

```text
421 inputs
63 scheduler choices
8 faults

=> reduce

7 inputs
3 scheduler choices
1 fault
```

## 25.4 Real-session capture

Native/Web hosts may optionally record normalized host events and scenario-relevant external observations into a replay log.

The log must avoid uncontrolled secrets/large payloads by default.

A real bug report can then be converted into a deterministic scenario/repro where external resources are captured/modelled.

---

# 26. `workbench-testing` 0.4

## 26.1 Harness modes

```rust
HarnessBuilder::headless()
HarnessBuilder::virtual_time()
HarnessBuilder::controlled(seed)
HarnessBuilder::replay(repro)
HarnessBuilder::frame_controlled(seed)
```

Controlled/replay modes are enabled through deterministic-workbench.

## 26.2 Primitives

Add:

- `TestClock`;
- `TestIdSource`;
- local executor test adapter;
- `FaultPlan`;
- `TraceRecorder`;
- `ReplayDriver`;
- `InvariantSet`;
- `ReferenceModel`;
- `CanonicalStateSnapshot`;
- `FrameDigest`;
- `assert_quiescent()`;
- `assert_invariants()`;
- `run_ops()`;
- `run_seed()`;
- `run_campaign()`.

Remove wall-clock sleeps/polling from semantic/frame tests.

## 26.3 Reference models

Create compact pure models for:

- scope lifetime;
- service/factory lifecycle;
- document history/save point;
- shutdown;
- extension load/unload;
- window/editor ownership;
- frame window mapping/focus/repaint state.

Generate operation sequences and compare implementation/reference after each step.

---

# 27. deterministic-rs reproduction workflow

For every discovered deterministic failure:

```text
discover
 -> save exact repro
 -> replay twice
 -> verify observer invariance
 -> explain causal timeline
 -> reduce scenario/events/schedule/faults
 -> replay minimized repro
 -> perturb causal choice
 -> demonstrate failure disappears/changes
 -> run stability campaign around fix
```

Artifacts retained:

- original `.dtrepro`;
- minimized `.dtrepro`;
- scenario attachment;
- machine/build/font fingerprints where relevant;
- state digest;
- failure signature;
- explain output;
- counterfactual result.

---

# 28. Implementation sequence

Each milestone must leave both repositories buildable at its declared integration point.

Do not implement the whole architecture on one long-lived broken branch.

## M0 — correctness baseline

Repository: `egui-workbench`

Deliver:

- P0 task cancellation fixes;
- non-cancelable handle fix;
- command encoding fix;
- content-version/save-point correctness;
- Save As policy;
- reload guard;
- async shutdown state-machine skeleton;
- resource identity fix;
- regression tests.

Gate:

```bash
cargo fmt --all -- --check
cargo test --workspace
cargo clippy --workspace --all-targets --all-features -- -D warnings
```

No new architecture lands on top of known 0.3 semantic bugs.

---

## D0 — deterministic-rs incremental/local executor

Repository: `deterministic-rs`

Deliver:

- `ControlledExecutor::step`;
- budgeted `drive`;
- local/non-`Send` controlled futures;
- tests proving `run()` is defined in terms of same stepping semantics;
- replay compatibility tests.

Gate:

- existing deterministic-rs tests unchanged semantically;
- same seed produces same old traces where format/semantics promise compatibility;
- local task interleavings can be explored/replayed.

Dependency: none.

---

## M1 — minimal KernelEnvironment

Repository: `egui-workbench`

Deliver:

- `workbench-platform`;
- clock;
- IDs;
- locality-safe kernel executor;
- timers;
- wake;
- trace;
- migrate runtime off ambient time/IDs/Tokio spawn/sleep;
- remove fs/process from mandatory environment.

Create initial native implementations only for kernel facilities.

Gate:

- runtime semantics compile without Tokio feature;
- no ambient time/random/thread use in simulation-enabled runtime;
- headless tests use explicit drive;
- old wall-clock polling removed.

Depends on: M0; D0 for integration tests, but native migration can start in parallel.

---

## M2 — ScopeManager + generation safety

Repository: `egui-workbench`

Deliver:

- unified scope IDs;
- scope tree;
- generations;
- cancellation;
- child-first teardown;
- migrate tasks/undo;
- ownership indexes.

Gate:

- destroy scope => zero owned live tasks/services/contributions;
- stale handles rejected;
- recreated logical scopes function.

Depends on: M1.

---

## M3 — ServiceHost and factory system

Repository: `egui-workbench`

Deliver:

- fully wired typed service registration;
- service factories;
- scoped lookup/inheritance;
- lazy/eager startup;
- dependency DAG;
- deterministic ordering;
- health;
- teardown;
- service contribution handles;
- extension/application/framework owners;
- host capability descriptor/availability model.

Gate:

- application can register/retrieve typed singleton service;
- factory can depend on another service;
- lazy concurrent requests start once;
- scope destruction during factory startup cannot install stale service;
- child override/shadowing works according to policy;
- health/stop transitions traced.

Depends on: M2.

---

## D1 — deterministic-rs external event model

Repository: `deterministic-rs`

Deliver:

- scheduled external events;
- simultaneous-event decisions;
- decision classes;
- causal IDs;
- replay;
- time-integrated event delivery.

Gate:

- deterministic test machine can interleave task polls/timers/external events;
- exact replay detects any changed choice domain.

Depends on: D0.

---

## M4 — command security/schema/idempotency

Repository: `egui-workbench`

Deliver:

- principals;
- capabilities;
- invocation context;
- optional user activation token;
- schemas;
- confirmation policy;
- execution-ID dedupe;
- migrate UI/programmatic invocation paths.

Gate:

- every source shares one policy path;
- denied capability cannot invoke handler;
- duplicate execution ID executes once.

Depends on: M2/M3.

---

## M5 — WorkbenchMachine + FrameKernel contracts

Repository: `egui-workbench`

Deliver:

- `workbench-frame`;
- `WorkbenchMachine`;
- `HostEvent`;
- `HostEffect`;
- normalized input types;
- window generation mapping;
- repaint scheduler;
- frame invariants;
- machine budgets.

No eframe deletion yet.

Provide a compatibility bridge so the current eframe shell can drive the new machine temporarily.

Gate:

- pure headless tests can open/close/focus virtual semantic windows;
- stale host event tests pass;
- current app can still run through compatibility bridge.

Depends on: M1/M2.

---

## M6 — egui bridge

Repository: `egui-workbench`

Deliver:

- `workbench-frame-egui`;
- normalized input -> `RawInput`;
- kernel clock -> egui time;
- `FullOutput` -> host effects/services;
- repaint translation;
- viewport identity mapping;
- frame digests.

Gate:

- deterministic synthetic inputs produce stable interaction/host-effect digest on fixed build;
- no OS/browser call in frame-egui;
- repaint is explicit.

Depends on: M5.

---

## M7 — native host parity, single window

Repository: `egui-workbench`

Deliver:

- `workbench-frame-native`;
- native event loop;
- winit event normalization;
- wgpu renderer integration;
- wake;
- resize/DPI;
- text/IME;
- clipboard service;
- file dialog/resource factories;
- persistence bootstrap;
- eframe compatibility tests.

Gate:

- `empire-demo` runs without eframe;
- async task can wake/repaint;
- dirty close flow works;
- Linux smoke;
- no eframe code on primary native path.

Depends on: M3/M5/M6.

---

## D2 — repro attachments + hierarchical reduction

Repository: `deterministic-rs`

Deliver:

- scenario attachments;
- named digest domains;
- decision-class-aware reducers;
- external event reduction;
- counterfactual mutation helpers;
- explain output with causal event hierarchy.

Gate:

- synthetic reactor failure reduces while retaining signature;
- backward compatibility reader for old repro format.

Depends on: D1.

---

## M8 — resource providers + host service backends

Repository: `egui-workbench`

Deliver:

- `ResourceProvider`;
- safe native file provider over filesystem service;
- watcher;
- clipboard;
- open external;
- worker pool;
- process host;
- app paths;
- notifications;
- secret store contract;
- persistence stores;
- capability-aware service lookup.

Gate:

- DocumentManager can substitute resource provider without source changes;
- native filesystem failure tests;
- unsupported service is explicit.

Depends on: M3/M7.

---

## M9 — multi-window native

Repository: `egui-workbench`

Deliver:

- semantic window scopes;
- multiple native windows;
- targeted effects;
- window-aware context keys;
- document/editor view ownership;
- renderer/window teardown;
- independent repaint state.

Gate:

- two native windows;
- shared document in both;
- close one without cancelling other;
- editor move;
- last-view dirty close semantics;
- stale close/resize/focus host events rejected.

Depends on: M7/M8.

---

## M10 — document 0.4 migration

Repository: `egui-workbench`

Deliver:

- content versions;
- save point;
- resource revisions;
- stable document events;
- Save As/reload/conflict/recovery;
- history separation;
- resource providers.

Gate:

- reference-model document properties;
- deterministic storage fault tests.

Depends on: M8.

---

## M11 — editor framework

Repository: `egui-workbench`

Deliver:

- `workbench-editor`;
- editor registry/factories;
- sessions/groups;
- transactional edits;
- history implementations;
- derived data;
- `DocumentEditorPane`;
- text/JSON reference editors;
- CAD-style non-UI model.

Gate:

- multi-view undo/save;
- view state does not dirty;
- stale derived result rejected;
- editor move between windows works.

Depends on: M9/M10.

---

## M12 — extension ownership/protocol

Repository: `egui-workbench`

Deliver:

- contribution registry;
- transactional extension registration;
- extension scopes;
- static extensions;
- service/factory contributions;
- serializable protocol;
- lifecycle/unload;
- capability enforcement;
- Outboard adapter boundary.

Gate:

- transaction rollback atomic;
- unload leaves zero owned residue;
- simulated plugin crash cannot corrupt host;
- duplicate execution ID retry remains idempotent.

Depends on: M3/M4/M11.

---

## D3 — generic deterministic machine driver + audit expansion

Repository: `deterministic-rs`

Deliver:

- reusable reactor/machine integration helper;
- state digest interface;
- event/effect causal tracing;
- escape audit rules for event-loop/web/timer/thread escapes.

Gate:

- non-Workbench example demonstrates generic use;
- no Workbench-specific type in deterministic-rs core.

Depends on: D1/D2.

---

## M13 — deterministic-workbench + SimHost

Repositories: both

Deliver:

- cross-repo adapter;
- deterministic kernel environment;
- SimHost;
- virtual display;
- deterministic service factories;
- Workbench scenarios;
- Workbench invariants/failure signatures;
- state/frame digests.

Gate:

- same seed => exact decision tape + semantic digest;
- different seeds explore distinct legal schedules;
- exact replay;
- intentionally seeded runtime/frame race is discovered.

Depends on: M6/M10/M11/M12; D3.

---

## M14 — WebHost / WASM

Repository: `egui-workbench`

Deliver:

- `workbench-frame-web`;
- browser bootstrap;
- canvas/rendering;
- normalized browser input;
- IME;
- focus/visibility;
- requestAnimationFrame interpretation;
- browser wake/timers;
- IndexedDB persistence service;
- browser clipboard/file/open-external capability factories;
- user-activation handling;
- WASM example.

Gate:

```bash
cargo check --target wasm32-unknown-unknown --workspace
```

plus browser tests:

- launch;
- edit;
- save to browser-backed resource;
- clipboard permitted/denied;
- activation-required command;
- visibility suspend/resume;
- deterministic scenario equivalence for semantic state.

Depends on: M6/M8/M11.

---

## M15 — deterministic UI campaigns

Repositories: both

Deliver:

- model-based scenario/input generators;
- window/focus/IME/repaint fault campaigns;
- reduction of input + scheduler + fault choices;
- real normalized-session capture/import;
- `replay-demo`.

Required seeded failures:

1. stale derived result after editor move;
2. service factory completes after scope destruction;
3. stale host close/resize event targets recreated window;
4. repaint due after close;
5. extension unload races command/service completion.

Each must:

- be discovered;
- save `.dtrepro`;
- replay exactly;
- reduce;
- produce explain timeline;
- disappear/change under causal counterfactual;
- have a regression fix/test.

Depends on: M13/M14.

---

## M16 — eframe removal + release validation

Repository: `egui-workbench`

Deliver:

- delete `workbench-eframe`;
- remove eframe dependency from normal facade;
- native/web host documentation;
- migration guide;
- architecture docs;
- changelog;
- `VALIDATION-0.4.md`;
- deterministic repro corpus;
- manual platform reports.

Gate: full Definition of Done.

Depends on all prior milestones.

---

# 29. Parallelization map

Safe parallel tracks:

```text
Track A — deterministic-rs
D0 -> D1 -> D2 -> D3

Track B — runtime semantics
M0 -> M1 -> M2 -> M3 -> M4

Track C — frame/native
                 M5 -> M6 -> M7 -> M9

Track D — resources/docs/editor
                       M8 -> M10 -> M11

Track E — extensions
                                  M12

Track F — simulation
D3 + M6/M10/M11/M12 -> M13 -> M15

Track G — web
M6 + M8 + M11 -> M14

Final
M13 + M14 + M15 -> M16
```

Do not begin the full editor/extension rewrite before M1-M3 establish the correct environment/scope/service foundation.

---

# 30. Required tests by subsystem

## Kernel/environment

- no ambient wall time;
- no ambient random IDs;
- local task execution;
- deterministic drive budgets;
- wake coalescing does not lose work;
- timer ordering.

## Commands

- encoding failure never dispatches;
- duplicate execution ID executes once;
- capability denial never reaches handler;
- confirmation cannot be bypassed;
- activation-required browser command cannot run without valid token;
- FIFO/order invariants under budgets.

## Scopes/tasks/services

- inherited lookup;
- permitted shadowing;
- dependency cycles rejected;
- dependency startup/stop order;
- one lazy start;
- stale scope generation rejected;
- cancellation does not poison recreation;
- noncancelable handle cannot cancel;
- factory completion after scope close discarded;
- health transitions/restart;
- child teardown deterministic.

## Documents/editors

- undo to save point => clean;
- redo => dirty;
- branch after undo invalidates redo;
- Save As collision;
- dirty reload guard;
- recovery preserves backing revision;
- multiple editors share document version;
- view state does not dirty;
- stale derived result cannot install;
- custom history avoids persistence snapshots.

## Frame/windows

- host event ordering explicit;
- stale generation events rejected;
- focus isolated per window;
- repaint deadlines deterministic;
- async wake causes repaint;
- close one window does not cancel another;
- move editor preserves session/document semantics;
- last-view dirty logic;
- IME target disappears safely;
- pointer capture disappears safely;
- renderer failure produces explicit host event.

## Extensions

- transaction atomicity;
- unload removes every contribution;
- extension service/factory ownership;
- capability policy;
- crash isolation;
- reconnect/idempotent retry;
- resource-provider crash behavior.

## Determinism

- same seed -> same decisions/trace/digest;
- verbose trace observers do not change choices;
- exact replay divergence detected;
- sparse replay works;
- hierarchical reduction removes irrelevant inputs/schedules/faults;
- counterfactual changes failure;
- no escape findings in simulation-enabled crates.

## Web

- WASM compile;
- browser launch;
- local non-Send runtime;
- capability absence;
- permission denial;
- user activation;
- browser storage;
- visibility/suspend;
- input/IME;
- semantic replay equivalence.

---

# 31. Escape-audit gate

Simulation-enabled Workbench crates:

```text
workbench-core
workbench-platform
workbench-runtime
workbench-frame
workbench-frame-egui
workbench-editor
workbench-extension
workbench-testing
```

must pass deterministic-rs escape audit without broad suppressions.

Explicit adapter boundaries:

```text
workbench-frame-native
workbench-frame-web
workbench-outboard
deterministic-workbench simulated world adapters where explicitly modeled
```

The audit may allow narrow files/modules by rule, never disable entire categories globally.

---

# 32. Release validation matrix

## 32.1 Rust toolchain

At declared MSRV and current stable where practical:

```bash
cargo fmt --all -- --check
cargo check --workspace --all-targets --all-features
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
cargo test --workspace --doc
cargo doc --workspace --all-features --no-deps
```

## 32.2 Feature matrix

Validate:

- default;
- no-default-features where meaningful;
- editor-only;
- extensions-disabled;
- native-host-only;
- web-host;
- integration workspace with deterministic-workbench.

## 32.3 WASM

```bash
rustup target add wasm32-unknown-unknown
cargo check --target wasm32-unknown-unknown --workspace --all-features
```

Run browser tests with the project-selected WASM test runner.

Record actual browser/version/environment.

## 32.4 Native platforms

Manual observed validation on:

- Linux;
- Windows;
- macOS.

Must include:

- multiple windows;
- DPI/resize;
- IME;
- clipboard;
- save/replace;
- path identity;
- watcher;
- extension lifecycle;
- shutdown;
- async wake/repaint.

## 32.5 Deterministic workflow

Required:

```text
discover -> save -> exact replay -> explain -> reduce -> perturb -> stability proof
```

Create `VALIDATION-0.4.md` with:

- exact command;
- exit status;
- repo commits;
- seed;
- repro hash;
- minimized repro hash;
- failure signature;
- explain output path;
- counterfactual result;
- state digest;
- platform/browser observations;
- known nondeterministic boundaries;
- unresolved findings.

“Tests passed” without retained evidence is not enough.

---

# 33. Migration from 0.3

Provide `docs/MIGRATING-0.4.md`.

Expected breaking mappings:

```text
CommandInvocation::new
    -> CommandInvocation::try_new

TaskRuntime-owned Tokio
    -> KernelEnvironment + scoped task runtime

TaskScope / UndoScope
    -> generation-safe RuntimeScopeId/ScopeRef

direct service registry mutations
    -> ServiceHost registration handles / factories

manual singleton service construction
    -> ServiceFactory + scope/lifecycle policy

DocumentUri::file(lossy)
    -> ResourceLocator::File

revision/saved_revision
    -> generation/version/saved_version/resource_revision

Pane::document() editor uses
    -> DocumentEditorPane + EditorSession

dynamic contribution Vec mutations
    -> contribution transactions/handles

global shell/window state
    -> targeted WindowId/WindowTarget APIs

CommandSource-only provenance
    -> InvocationContext + Principal

eframe App ownership
    -> WorkbenchMachine + NativeHost/WebHost

eframe repaint calls
    -> RuntimeWake / HostEffect::RequestRepaint

native platform calls in UI/runtime
    -> scoped host services

desktop-only executor assumptions
    -> local KernelExecutor + WorkerPool service
```

Compatibility shims may remain only when semantics are sound.

---

# 34. Definition of Done for 0.4.0

0.4.0 is complete only when all conditions hold.

1. Every carried-forward P0 correctness issue has a regression test.
2. Simulation-enabled semantic/frame crates contain no ambient time/random/fs/process/thread/event-loop/browser escape.
3. `WorkbenchMachine` is the common authority for native, web, and simulation.
4. `RuntimeKernel` and `FrameKernel` advance through explicit drive/step contracts.
5. Service registration and service factories are fully operational and scope-owned.
6. Service dependency/lifecycle/health/teardown semantics are generation-safe and deterministic.
7. Scopes own tasks, workers, services, factories/contributions, and destroy them cleanly.
8. Command capabilities/confirmation/idempotency apply to UI, agents, automation, and extensions.
9. Native desktop no longer depends on eframe orchestration.
10. Two native windows operate independently over one application/runtime.
11. Web/WASM launches the same Workbench application model through WebHost.
12. Browser capability absence/user-activation requirements are modeled explicitly.
13. Extensions register/unregister atomically and plugin crashes do not corrupt host state.
14. Document save-point/resource-revision semantics are correct under undo/redo/recovery/conflict flows.
15. Text and structured reference editors prove multi-view editing/history.
16. Stale derived work cannot install after content/window/scope generation changes.
17. deterministic-rs supports incremental local task driving and external host events.
18. deterministic-workbench can simulate runtime + frame host scheduling.
19. Same seed/repro produces matching semantic trace and digest.
20. At least five intentionally seeded Workbench runtime/frame/service races are automatically discovered.
21. Each seeded race is saved, exactly replayed, reduced, explained, counterfactually perturbed, fixed, and retained as regression evidence.
22. Escape audit is clean for simulation-enabled crates.
23. Linux/Windows/macOS manual validation records real observed results.
24. Browser validation records real observed results.
25. `VALIDATION-0.4.md` contains commands, exit codes, seeds, hashes, traces, and remaining boundaries.
26. `docs/MIGRATING-0.4.md` covers all breaking public API changes.
27. `workbench-eframe` and the normal eframe dependency are removed.

---

# 35. Recommended first implementation slice

The first implementation wave should be:

```text
M0
D0
M1
M2
M3
```

Do not start by rewriting the renderer or building the editor framework.

Reason:

- deterministic execution requires the locality-safe kernel environment;
- the frame reactor needs explicit wake/time/executor semantics;
- every major runtime resource needs generation-safe scopes;
- WASM requires host facilities to be optional services rather than mandatory desktop APIs;
- deterministic service initialization/failure testing requires factories to be real first-class runtime objects.

Concrete first wave:

1. fix the 0.3 correctness regressions;
2. add deterministic-rs incremental/local execution;
3. introduce minimal `KernelEnvironment`;
4. remove Tokio/time/ID ambient ownership from semantic runtime;
5. add generation-safe `ScopeManager`;
6. wire `ServiceHost` to actual typed registration/factory creation;
7. migrate existing services/tasks onto scope ownership;
8. run the expanded deterministic escape audit immediately.

After that, `WorkbenchMachine`/`FrameKernel` can be introduced without creating another temporary mock abstraction.

---

# 36. Implementation discipline for agents

Every PR/milestone should contain:

- scope and non-goals;
- changed public APIs;
- architecture invariant affected;
- tests added;
- exact validation commands;
- manual observations where UI/platform behavior changed;
- migration note;
- deterministic seed/repro when concurrency/lifecycle behavior changed.

Agents must not mark a milestone validated because `cargo test` is green alone.

For runtime/frame/service work they must inspect actual traces/state and deliberately exercise at least one failure path.

For native/web work they must run the application and record observed behavior.

For deterministic work they must retain replayable evidence.

---

# 37. Architectural endpoint

At the end of 0.4, the framework should be understood as:

> A deterministic, portable Workbench application runtime with an egui presentation engine and explicit native/browser/simulation hosts.

Not:

> An eframe application with a collection of reusable IDE widgets.

That endpoint is what makes the rest of the 0.4 work cohere:

- scoped services and factories;
- deterministic runtime execution;
- deterministic window/input/repaint lifecycle;
- WASM without desktop-shaped abstractions;
- multi-window correctness;
- crash-safe extensions;
- document/editor histories;
- exact replay and reduction of application/UI races.

The core design test for every new API is:

> Can the same application semantics run under NativeHost, WebHost, and SimHost without a separate code path for correctness?

If the answer is no, the abstraction boundary is not finished.
