# egui-workbench 0.4.0 Implementation Plan — Dynamic Workbench + Switchyard

## Status

Target release: `0.4.0`

Primary repositories:

- `egui-workbench`
- `switchyard`

This plan supersedes the deterministic-runtime/frame-host 0.4 plan.

The 0.4 release is no longer centered on `deterministic-rs`, a custom frame kernel, or replacing `eframe`. The release is centered on making Workbench a fast, agent-native desktop application framework with dynamic contribution ownership, Switchyard-backed plugins, hot reload, portable host-rendered UI, preserved state, last-known-good rollback, structured build diagnostics, and a first-class agent development loop.

`deterministic-rs` is explicitly removed from the 0.4 critical path. A future optional integration may use it for selected semantic/runtime tests, but 0.4 does not virtualize the desktop event loop, repaint scheduling, input ordering, or eframe.

---

# 1. Release thesis

The development loop should be:

```text
agent edits extension source
        |
        v
cargo builds affected plugin
        |
        +---- build failure ----> diagnostics in Workbench
        |                         previous generation remains live
        v
Switchyard stages generation N+1
        |
        v
Workbench prepares N+1 contributions
        |
        v
checkpoint -> restore -> health
        |
        v
plugin generation + contribution set activate together
        |
        v
host-owned egui renders the new UI
        |
        v
AgentInspector + egui MCP inspect/exercise it
        |
        +-------------------------> repeat
```

The stable host should normally stay running while most application behavior is developed as extensions. Statically linked applications keep the strongly typed `Application<A>`, `Pane<A>`, command, service, document, and raw egui APIs.

Dynamic extensions are a second contribution path. They never receive `&mut egui::Ui`, Rust trait objects, the concrete application type `A`, `TypeId`, or other compiler-layout-sensitive values.

---

# 2. Architectural decisions

## 2.1 Keep eframe

0.4 keeps `eframe` as the native host.

Do not:

- replace eframe with a Workbench-owned winit/wgpu stack;
- introduce `FrameKernel` or `SimHost`;
- virtualize repaint scheduling or native event ordering;
- make deterministic-rs a normal Workbench dependency.

Multi-window support can build on egui/eframe viewports when it becomes a priority.

## 2.2 Switchyard owns generic plugin machinery

Switchyard owns plugin/generation identity, native/process/Wasm backends, immutable build artifacts, build IDs, checkpoint/restore, health, publication/rollback, process supervision, dependency planning, host-owned generic resources/handles, build/watch infrastructure, transport, and backend-specific safety rules.

Workbench must not duplicate those mechanisms.

## 2.3 Workbench owns application semantics

Workbench owns contribution identity/ownership, commands, panes, menus, toolbars, status, settings/context, documents/editors, Workbench task scopes, UI descriptions/interactions, agent inspection, and policy for open views when contributions change.

## 2.4 egui stays host-owned

Dynamic plugins never receive or retain:

- `egui::Ui`, `egui::Context`, `egui::Response`, `egui::Id`;
- textures or GPU objects;
- `Box<dyn Pane<A>>` or Workbench closures;
- host pointers.

Plugins provide portable snapshots/events. The host maps stable semantic widget keys to egui IDs.

## 2.5 Workspace layout

```text
crates/
  workbench-core/
  workbench-runtime/
  workbench-ui/
  workbench-eframe/
  workbench-testing/
  workbench-extension/          NEW: host contribution ownership/lifecycle
  workbench-ui-protocol/        NEW: portable UI/view/event DTOs + validation
  workbench-extension-api/      NEW: portable Switchyard service/contribution API
  workbench-switchyard/         NEW: Switchyard host adapter
  workbench/                    facade

examples/
  empire-demo/
  extension-demo/
  hot-reload-demo/
  process-extension-demo/       later phase
  wasm-extension-demo/          later phase
```

Switchyard remains generic. Required substrate changes belong in its existing `switchyard-core`, `switchyard-runtime`, `switchyard-build`, `switchyard-process`, `switchyard-wasm`, `cargo-switchyard`, and `switchyard-test` crates.

---

# 3. Shared identity model

Switchyard generation numbers are per plugin. Introduce a globally unambiguous key:

```rust
pub struct GenerationKey {
    pub plugin: PluginId,
    pub generation: GenerationId,
}
```

Every Switchyard registry owning generation-scoped state uses `GenerationKey`, never a bare `GenerationId`.

Workbench separately defines contribution ownership:

```rust
pub enum ContributionOwner {
    Framework,
    Application,
    Extension(ExtensionId),
}

pub struct ContributionGeneration {
    pub owner: ContributionOwner,
    pub generation: u64,
}

pub struct ContributionId {
    pub owner: ContributionOwner,
    pub local_id: String,
}
```

Stable logical IDs such as command IDs, pane kinds, view kinds, and widget keys survive compatible reload. Generation identity tells Workbench which implementation currently owns them.

---

# 4. Phase W0/S0 — evidence and correctness gate

Repositories: `switchyard`, `egui-workbench`

Before integration, establish a trustworthy baseline.

## Switchyard required work

1. Compile/test the entire workspace on Linux, Windows, and macOS.
2. Run fmt, clippy, unit/integration/doc tests.
3. Execute the real native echo reload loop, not only fake-backend tests.
4. Exercise at least 25 native generations with `NeverUnload`.
5. Verify successful reload, compile failure preservation, checkpoint/restore, failed health, failed restore, rollback, and retired mapping retention.
6. Execute process crash/timeout tests.
7. Retain actual validation evidence.

### S0.1 Fix generation ownership collision

Callbacks/tasks currently use bare `GenerationId`. Change all generation-scoped registries to `GenerationKey`.

Regression:

```text
plugin A / generation 1 registers callback + task
plugin B / generation 1 registers callback + task
reload plugin A
=> only A/1 retires; B/1 remains functional
```

### S0.2 Reject cross-plugin service collisions

Do not silently overwrite another plugin's `ServiceId` binding.

```rust
pub enum ServiceConflictPolicy {
    Reject,
    ReplaceSamePlugin,
}
```

0.4 uses `Reject` across distinct plugins.

### S0.3 Enforce monotonic normal reload

Normal installation rejects same/older generation numbers. Rollback remains a separate explicit operation.

### S0.4 Add real uninstall

Add `PluginManager::uninstall(plugin_id)` covering admission stop, quiescence, callback/task/resource retirement, service unbinding, state policy, and explicit partial-cleanup reporting.

### S0.5 Structured build diagnostics

`switchyard-build` must retain Cargo diagnostics and expose them to embedders rather than using Cargo JSON only to locate artifacts.

### S0.6 Library watcher/publication API

Move reusable build/watch events out of CLI-only behavior. Embedders need structured `BuildStarted`, diagnostics, `BuildFailed`, `ArtifactPublished`, and watcher error events.

## Workbench W0 repairs retained from the old plan

Keep only high-value correctness work:

- command argument encoding returns an error instead of silently substituting null;
- task cancellation belongs to a concrete scope generation;
- document semantic version/save-point identity is separate from backing resource revision;
- explicit Save As collision policy;
- explicit dirty-reload policy;
- no synchronous `block_on` in rendering/frame shutdown paths.

Gate: both repos green; real native reload evidence retained; generation ownership regression passes.

---

# 5. Phase W1 — dynamic Workbench contribution ownership

Repository: `egui-workbench`

Make contributions live objects that can be installed/replaced/retired safely.

Add `workbench-extension` with:

```text
ExtensionId
ExtensionState
ContributionOwner
ContributionGeneration
ContributionId
ContributionKind
ContributionHandle
ContributionSet
ExtensionManifest
ExtensionError
```

Transactional registration:

```rust
let mut tx = extensions.begin(owner, generation, manifest)?;
tx.command(...)?;
tx.pane(...)?;
tx.menu(...)?;
tx.toolbar(...)?;
tx.status(...)?;
tx.setting(...)?;
let prepared = tx.prepare()?;
prepared.commit(); // infallible after preparation
```

Nothing becomes globally visible before commit. Convert startup-only commands, panes, activities, panels, status items, menus/toolbars/context menus, settings, and portable event/subscription registrations into owner/generation-aware registries.

Extension scopes own tasks, subscriptions, dynamic command handlers, host-service adapters, and view instances. Never mutate the sealed application root to install extension services.

Dynamic pane wrappers are host-owned. If a new generation retains the same pane/view kind, the open pane survives. If the kind disappears, render a host-owned missing-extension placeholder rather than retaining old plugin code.

Gate: atomic contribution commit; complete unload; stale generation handlers rejected; extension A reload cannot affect extension B; static applications remain compatible; open dynamic pane survives compatible reload.

---

# 6. Phase S1 — staged Switchyard publication

Repository: `switchyard`

Current publication is too monolithic for Workbench because plugin swap and external Workbench contribution swap must commit together.

Target semantics:

```rust
let staged = manager.stage(backend).await?;
let participant = host.prepare(&staged).await?;
let report = staged.commit(participant).await?;
```

Required ordering:

```text
candidate loaded
 -> identity/schema validation
 -> preflight health
 -> external participant prepare
 -> close publication admission gate
 -> checkpoint old generation
 -> restore candidate
 -> final candidate health
 -> external participant commit (infallible)
 -> generation/service-binding swap
 -> reopen admission
 -> old generation quiesce/retire
```

Add a generic publication-participant API with prepare/commit/abort/retirement/rollback/uninstall hooks. It must not mention Workbench.

Keep strict exact service schema as the safe default; reserve explicit compatible/reconfigure modes for later. The canonical Workbench extension service remains schema-stable while its contribution payload changes.

Gate: fake participant proves prepare/restore/health failures leave old plugin+external state active; successful publish, rollback, and uninstall move plugin and external generation together.

---

# 7. Phase W2 — canonical Workbench extension API

Repositories: `egui-workbench`, `switchyard`

Add `workbench-extension-api` and `workbench-switchyard`.

`workbench-extension-api` is a semantic API crate, not another transport layer. It contains portable contribution DTOs and one canonical Switchyard service. It never depends on egui/eframe or host runtime crates.

Dynamic extensions never see concrete `Application<A>`. They interact through commands, portable context, portable view/resource APIs, and explicit host capabilities/services.

## W2.1 Deferred command execution

Current Workbench handlers are synchronous `Fn(&mut A, ...)` closures. Process/Wasm RPC must not block the Workbench/eframe logic thread.

Add a deferred handler class:

```rust
pub enum CommandHandlerKind<A> {
    Sync(SyncCommandHandler<A>),
    Deferred(DeferredCommandHandler),
}

pub type DeferredCommandFuture = Pin<
    Box<dyn Future<Output = Result<DeferredCommandCompletion, CommandError>> + Send + 'static>,
>;

pub struct DeferredCommandRequest {
    pub execution_id: CommandExecutionId,
    pub arguments: serde_json::Value,
    pub source: CommandSource,
    pub context: ContextSnapshot,
}

pub struct DeferredCommandCompletion {
    pub output: serde_json::Value,
    pub invalidate_views: Vec<ViewInstanceId>,
}
```

Runtime:

```text
validate/authorize command on logic thread
 -> create Pending execution record
 -> structured deferred task
 -> Switchyard RPC
 -> generation-check reply
 -> enqueue completion to Workbench logic thread
 -> Succeeded/Failed + output/invalidation
```

Deferred handlers cannot borrow `&mut A` across await.

---

# 8. Phase W3 — `workbench-ui-protocol` v1

Repository: `egui-workbench`

The UI protocol is snapshot-based, not remote immediate mode. A process/Wasm extension is not contacted for every egui widget on every frame.

```text
plugin state
   |
   v
ViewSnapshot rev 42
   |
   v
host ViewCache
   +--> egui frame
   +--> egui frame
   +--> egui frame
   |
widget event
   v
extension RPC
   v
ViewReply rev 43 / ack event N
```

The remainder of this section is normative for v1.

## 8.1 Version and identities

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct UiProtocolVersion {
    pub major: u16,
    pub minor: u16,
}

pub const UI_PROTOCOL_V1: UiProtocolVersion = UiProtocolVersion { major: 1, minor: 0 };

#[serde(transparent)] pub struct ViewKindId(pub String);
#[serde(transparent)] pub struct ViewInstanceId(pub String);
#[serde(transparent)] pub struct WidgetKey(pub String);
#[serde(transparent)] pub struct UiClass(pub String);
#[serde(transparent)] pub struct UiResourceId(pub String);
#[serde(transparent)] pub struct HostWidgetKind(pub String);
#[serde(transparent)] pub struct ViewRevision(pub u64);
#[serde(transparent)] pub struct EventSequence(pub u64);
```

All string IDs derive clone/debug/equality/hash/serde; `ViewRevision` and `EventSequence` additionally derive copy/order/default.

Rules:

- `ViewKindId` is stable contribution identity.
- `ViewInstanceId` is host allocated and survives compatible plugin reload.
- `WidgetKey` is semantic identity, never a tree index.
- revisions/sequences are monotonic per view instance.

## 8.2 Portable values

```rust
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "kebab-case")]
pub enum UiValue {
    Null,
    Bool(bool),
    I64(i64),
    U64(u64),
    F64(f64),
    String(String),
    List(Vec<UiValue>),
    Map(BTreeMap<String, UiValue>),
}
```

No arbitrary Rust serialization and no byte-buffer variant. Bulk bytes use resources. `F64` must be finite. Provide lossless `UiValue <-> serde_json::Value` helpers for command arguments/results.

## 8.3 Snapshot/update envelope

```rust
pub struct ViewSnapshot {
    pub protocol: UiProtocolVersion,
    pub view: ViewInstanceId,
    pub kind: ViewKindId,
    pub revision: ViewRevision,
    pub root: UiNode,
}

pub struct ViewReply {
    pub ack_through: EventSequence,
    pub update: ViewUpdate,
}

#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum ViewUpdate {
    Unchanged { revision: ViewRevision },
    Replace { snapshot: ViewSnapshot },
}
```

`Unchanged` must equal current revision. A replacement must advance revision (except initial host revision 0). Ack never moves backward. Structural patches are deferred until profiling proves snapshots insufficient.

## 8.4 Common node/layout model

```rust
pub struct UiNode {
    pub key: Option<WidgetKey>,
    #[serde(default)] pub classes: Vec<UiClass>,
    #[serde(default)] pub layout: LayoutHints,
    #[serde(default)] pub accessibility: Accessibility,
    pub kind: UiNodeKind,
}

#[derive(Default)]
pub struct Accessibility {
    pub label: Option<String>,
    pub description: Option<String>,
    pub value_text: Option<String>,
}

#[derive(Default)]
pub enum Length { #[default] Auto, Points(f32), Fill, Fraction(f32) }
#[derive(Default)]
pub enum AxisAlign { Start, #[default] Center, End, Stretch }
#[derive(Default)]
pub enum Justify { #[default] Start, Center, End, SpaceBetween }
#[derive(Default)]
pub enum SpacingRole { None, Tight, #[default] Normal, Loose }

#[derive(Default)]
pub struct Insets { pub left: f32, pub right: f32, pub top: f32, pub bottom: f32 }

#[derive(Default)]
pub struct LayoutHints {
    pub width: Length,
    pub height: Length,
    pub min_width: Option<f32>,
    pub max_width: Option<f32>,
    pub min_height: Option<f32>,
    pub max_height: Option<f32>,
    pub margin: Insets,
}
```

All layout enums/structs derive clone/debug/partial-equality/serde. Point/fraction/inset values must be finite. Invalid negative/fraction values are rejected by validation.

Keys are required for `Scroll`, `Collapsing`, every input/control node, and `HostWidget`. Keys are unique across the entire snapshot.

## 8.5 Exact v1 node kinds

```rust
#[serde(tag = "kind", content = "data", rename_all = "kebab-case")]
pub enum UiNodeKind {
    Column(ContainerNode),
    Row(ContainerNode),
    Grid(GridNode),
    Group(GroupNode),
    Frame(FrameNode),
    Scroll(ScrollNode),
    Collapsing(CollapsingNode),
    Separator,
    Spacer(SpacerNode),

    Label(TextNode),
    Heading(HeadingNode),
    RichText(RichTextNode),
    Markdown(MarkdownNode),
    Icon(IconNode),
    Image(ImageNode),
    Progress(ProgressNode),
    Code(CodeNode),
    Badge(BadgeNode),

    Button(ButtonNode),
    Checkbox(CheckboxNode),
    Radio(RadioNode),
    TextField(TextFieldNode),
    MultilineText(MultilineTextNode),
    Slider(SliderNode),
    DragValue(DragValueNode),
    ComboBox(ComboBoxNode),
    Selectable(SelectableNode),
    Link(LinkNode),

    CommandButton(CommandButtonNode),
    CommandLink(CommandLinkNode),
    ObjectLink(ObjectLinkNode),
    HostWidget(HostWidgetNode),
}
```

Structural payloads:

```rust
pub struct ContainerNode {
    pub children: Vec<UiNode>,
    pub align: AxisAlign,
    pub justify: Justify,
    pub spacing: SpacingRole,
    pub wrap: bool,
}

pub struct GridNode { pub rows: Vec<Vec<UiNode>>, pub striped: bool, pub spacing: SpacingRole }
pub struct GroupNode { pub child: Box<UiNode> }
pub enum FrameRole { None, Panel, Card, Inset, Warning }
pub struct FrameNode { pub role: FrameRole, pub child: Box<UiNode> }
pub enum ScrollAxis { Horizontal, Vertical, Both }
pub struct ScrollNode { pub axis: ScrollAxis, pub child: Box<UiNode>, pub stick_to_end: bool }
pub struct CollapsingNode { pub title: String, pub default_open: bool, pub child: Box<UiNode> }
pub struct SpacerNode { pub length: Length }
```

Display payloads:

```rust
pub enum TextRole { Body, Muted, Monospace, Success, Warning, Error }
pub enum TextWrap { Inherit, Wrap, NoWrap }
pub struct TextNode { pub text: String, pub role: TextRole, pub wrap: TextWrap, pub selectable: bool }
pub struct HeadingNode { pub text: String, pub level: u8 }
pub struct RichTextNode { pub spans: Vec<RichTextSpan> }
pub struct RichTextSpan { pub text: String, pub role: TextRole, pub strong: bool, pub italic: bool, pub underline: bool }
pub struct MarkdownNode { pub source: String }
pub struct IconNode { pub name: String, pub size_points: Option<f32> }
pub enum ImageFit { Contain, Cover, Original }
pub struct ImageNode { pub resource: UiResourceId, pub fit: ImageFit, pub alt: Option<String> }
pub struct ProgressNode { pub value: f32, pub text: Option<String> }
pub struct CodeNode { pub code: String, pub language: Option<String> }
pub struct BadgeNode { pub text: String, pub role: TextRole }
```

All payload types derive clone/debug/partial-equality/serde; appropriate enums have defaults in the implementation.

## 8.6 Actions/input payloads

```rust
#[serde(tag = "kind", content = "data", rename_all = "kebab-case")]
pub enum UiAction {
    None,
    InvokeCommand { command: String, arguments: UiValue },
    ExtensionEvent { name: String, payload: UiValue },
    OpenObject { object: egui_workbench_core::ObjectRef },
}

pub enum EventPolicy {
    Immediate,
    OnChange,
    OnCommit,
    Debounced { millis: u32 },
}

pub struct ButtonNode { pub label: String, pub action: UiAction }
pub struct CheckboxNode { pub label: String, pub value: bool, pub policy: EventPolicy, pub action: UiAction }
pub struct RadioNode { pub label: String, pub selected: bool, pub value: UiValue, pub action: UiAction }
pub struct TextFieldNode { pub value: String, pub placeholder: Option<String>, pub password: bool, pub policy: EventPolicy, pub action: UiAction }
pub struct MultilineTextNode { pub value: String, pub placeholder: Option<String>, pub desired_rows: Option<u16>, pub policy: EventPolicy, pub action: UiAction }
pub struct SliderNode { pub value: f64, pub min: f64, pub max: f64, pub step: Option<f64>, pub policy: EventPolicy, pub action: UiAction }
pub struct DragValueNode { pub value: f64, pub speed: Option<f64>, pub min: Option<f64>, pub max: Option<f64>, pub policy: EventPolicy, pub action: UiAction }
pub struct UiOption { pub value: UiValue, pub label: String, pub disabled: bool }
pub struct ComboBoxNode { pub selected: Option<UiValue>, pub placeholder: Option<String>, pub options: Vec<UiOption>, pub policy: EventPolicy, pub action: UiAction }
pub struct SelectableNode { pub label: String, pub selected: bool, pub value: UiValue, pub action: UiAction }
pub struct LinkNode { pub label: String, pub action: UiAction }
```

Workbench-specific controls:

```rust
pub struct CommandButtonNode {
    pub command: String,
    pub arguments: UiValue,
    pub label_override: Option<String>,
}

pub struct CommandLinkNode {
    pub command: String,
    pub arguments: UiValue,
    pub label_override: Option<String>,
}

pub struct ObjectLinkNode {
    pub object: egui_workbench_core::ObjectRef,
    pub label_override: Option<String>,
}

pub struct HostWidgetNode {
    pub kind: HostWidgetKind,
    pub api_version: u32,
    pub properties: UiValue,
}
```

`CommandButton`/`CommandLink` never serialize enabled/visible/title/shortcut policy. The host resolves those from the normal Workbench command registry/context so plugin UI cannot diverge from menus, shortcuts, tests, or agents.

## 8.7 Event model

```rust
pub struct UiEvent {
    pub view: ViewInstanceId,
    pub base_revision: ViewRevision,
    pub widget: WidgetKey,
    pub sequence: EventSequence,
    pub kind: UiEventKind,
    pub value: Option<UiValue>,
    pub extension_event_name: Option<String>,
    pub extension_event_payload: Option<UiValue>,
}

pub enum UiEventKind {
    Click,
    DoubleClick,
    Changed,
    Commit,
    Focused,
    Blurred,
    Submit,
    SelectionChanged,
    LinkActivated,
    Custom(String),
}
```

Host allocates event sequence. Direct command/object actions become host intents without an extension round trip. `ExtensionEvent` becomes `UiEvent`.

## 8.8 Context/view lifecycle requests

```rust
pub struct ContextSnapshot {
    pub revision: u64,
    pub values: BTreeMap<String, UiValue>,
}

pub enum OpenViewReason { Initial, RebindAfterReload, RestoreSession }

pub struct OpenViewRequest {
    pub kind: ViewKindId,
    pub view: ViewInstanceId,
    pub reason: OpenViewReason,
    pub context: ContextSnapshot,
}

pub struct RefreshViewRequest {
    pub view: ViewInstanceId,
    pub current_revision: ViewRevision,
    pub reason: RefreshReason,
    pub context: ContextSnapshot,
}

pub enum RefreshReason {
    HostRequested,
    ContextChanged { keys: Vec<String> },
    PluginInvalidated,
    ResourceChanged { resource: UiResourceId },
}

pub struct UiEventRequest { pub event: UiEvent, pub context: ContextSnapshot }
pub struct CloseViewRequest { pub view: ViewInstanceId }
```

V1 view descriptors subscribe to exact context keys, not wildcard expressions.

## 8.9 Resource protocol

```rust
pub enum UiResourceKind { Image, Svg, MarkdownAsset, Opaque }

pub struct UiResourceDescriptor {
    pub id: UiResourceId,
    pub revision: u64,
    pub kind: UiResourceKind,
    pub media_type: Option<String>,
    pub byte_len: u64,
}

pub struct UiResourceRequest {
    pub id: UiResourceId,
    pub known_revision: Option<u64>,
}

pub struct UiResourceReply {
    pub descriptor: UiResourceDescriptor,
    pub bytes: Vec<u8>,
}
```

Resources are host-cached/versioned independently of view snapshots. Large resources later use Switchyard SHM; do not embed large blobs in UI trees.

## 8.10 Optimistic local input/reconciliation

Host-only state:

```rust
pub struct WidgetRuntimeState {
    pub optimistic_value: Option<UiValue>,
    pub latest_sequence: EventSequence,
    pub acked_sequence: EventSequence,
    pub debounce_deadline: Option<Instant>,
}

pub struct ViewRuntimeState {
    pub view: ViewInstanceId,
    pub current_revision: ViewRevision,
    pub ack_through: EventSequence,
    pub next_sequence: u64,
    pub widgets: HashMap<WidgetKey, WidgetRuntimeState>,
}

impl ViewRuntimeState {
    pub fn effective_value<'a>(&'a self, key: &WidgetKey, authoritative: &'a UiValue) -> &'a UiValue;
    pub fn record_local_change(&mut self, key: WidgetKey, value: UiValue) -> EventSequence;
    pub fn reconcile(&mut self, reply: &ViewReply) -> Result<(), UiProtocolError>;
}
```

Law:

```text
widget.latest_sequence > reply.ack_through
    => preserve optimistic host value
otherwise
    => authoritative snapshot wins; optimistic value may clear
```

This prevents a slow process/Wasm reply from overwriting text typed after the request was sent.

## 8.11 Validation

```rust
pub struct UiProtocolLimits {
    pub max_nodes: usize,
    pub max_depth: usize,
    pub max_children_per_container: usize,
    pub max_string_bytes: usize,
    pub max_total_string_bytes: usize,
    pub max_combo_options: usize,
    pub max_resource_bytes: usize,
}

impl Default for UiProtocolLimits {
    fn default() -> Self {
        Self {
            max_nodes: 10_000,
            max_depth: 64,
            max_children_per_container: 2_048,
            max_string_bytes: 64 * 1024,
            max_total_string_bytes: 4 * 1024 * 1024,
            max_combo_options: 10_000,
            max_resource_bytes: 16 * 1024 * 1024,
        }
    }
}

pub struct SnapshotStats {
    pub nodes: usize,
    pub max_depth: usize,
    pub keyed_nodes: usize,
    pub total_string_bytes: usize,
}

pub fn validate_snapshot(snapshot: &ViewSnapshot, limits: &UiProtocolLimits)
    -> Result<SnapshotStats, UiProtocolError>;
```

Validation covers protocol major, expected view/kind, unique/non-empty keys, required keys, finite numeric values, slider/progress/heading ranges, recursion/count/string/option/resource bounds, and host-widget kind/version support. Malformed candidate UI is an extension diagnostic and never replaces last-known-good UI.

## 8.12 Exact egui renderer boundary

`workbench-ui-protocol` contains no egui. The renderer lives in `workbench-ui`.

```rust
pub struct CommandPresentation {
    pub title: String,
    pub icon: Option<String>,
    pub shortcut: Option<String>,
    pub enabled: bool,
    pub visible: bool,
    pub dangerous: bool,
}

pub trait CommandPresentationResolver {
    fn resolve_command(&self, id: &str) -> Option<CommandPresentation>;
}

pub struct ResolvedImage {
    pub texture: egui::TextureId,
    pub size_points: egui::Vec2,
}

pub trait UiResourceResolver {
    fn resolve_image(&self, resource: &UiResourceId) -> Option<ResolvedImage>;
}

pub struct ObservedWidget {
    pub key: WidgetKey,
    pub role: String,
    pub label: Option<String>,
    pub description: Option<String>,
    pub value: Option<UiValue>,
    pub enabled: bool,
    pub visible: bool,
}

pub enum UiIntent {
    InvokeCommand { command: String, arguments: UiValue },
    ExtensionEvent(UiEvent),
    OpenObject(egui_workbench_core::ObjectRef),
}

pub struct UiRenderDiagnostic {
    pub code: String,
    pub message: String,
    pub widget: Option<WidgetKey>,
}

#[derive(Default)]
pub struct RenderOutput {
    pub intents: Vec<UiIntent>,
    pub observed: Vec<ObservedWidget>,
    pub diagnostics: Vec<UiRenderDiagnostic>,
}

pub struct RenderContext<'a> {
    pub extension_id: &'a str,
    pub commands: &'a dyn CommandPresentationResolver,
    pub resources: &'a dyn UiResourceResolver,
    pub host_widgets: &'a HostWidgetRegistry,
}

pub struct UiProtocolRenderer;

impl UiProtocolRenderer {
    pub fn render(
        &self,
        ui: &mut egui::Ui,
        snapshot: &ViewSnapshot,
        state: &mut ViewRuntimeState,
        cx: &RenderContext<'_>,
    ) -> RenderOutput;
}
```

Stable egui identity:

```rust
fn egui_widget_id(extension_id: &str, view: &ViewInstanceId, key: &WidgetKey) -> egui::Id {
    egui::Id::new((extension_id, &view.0, &key.0))
}
```

Use explicit IDs/`Ui::push_id` for stateful nodes. Never depend on sibling position for plugin widget identity.

Renderer order:

1. resolve host command presentation;
2. select optimistic authoritative value;
3. render host-owned egui node;
4. translate response (`clicked`, `changed`, focus, commit) into protocol semantics;
5. enqueue `UiIntent` only — never perform Switchyard RPC recursively during tree rendering;
6. attach accessibility/widget information where supported;
7. emit `ObservedWidget` for agent inspection;
8. process intents after traversal to avoid re-entrant mutation.

## 8.13 Host-widget renderer escape hatch

```rust
pub struct HostWidgetRenderContext<'a> {
    pub extension_id: &'a str,
    pub view: &'a ViewInstanceId,
    pub key: &'a WidgetKey,
    pub state: &'a mut ViewRuntimeState,
}

#[derive(Default)]
pub struct HostWidgetRenderResult {
    pub intents: Vec<UiIntent>,
    pub observed: Vec<ObservedWidget>,
}

pub struct HostWidgetError {
    pub kind: HostWidgetKind,
    pub api_version: u32,
    pub message: String,
}

pub trait HostWidgetRenderer: Send + Sync + 'static {
    fn kind(&self) -> &HostWidgetKind;
    fn api_version(&self) -> u32;
    fn render(
        &self,
        ui: &mut egui::Ui,
        node: &HostWidgetNode,
        cx: &mut HostWidgetRenderContext<'_>,
    ) -> Result<HostWidgetRenderResult, HostWidgetError>;
}

pub struct HostWidgetRendererKey {
    pub kind: HostWidgetKind,
    pub api_version: u32,
}

#[derive(Default)]
pub struct HostWidgetRegistry {
    renderers: BTreeMap<HostWidgetRendererKey, Arc<dyn HostWidgetRenderer>>,
}
```

Likely first host widgets: `workbench.table@1`, `workbench.tree@1`, `workbench.plot@1`, `workbench.property-grid@1`, `workbench.output@1`. Large datasets use host-widget-specific models/resources, not enormous generic node trees.

No raw `egui::Painter` protocol in v1. If needed, start with `workbench.canvas@1` host widget.

---

# 9. Canonical portable extension service

`workbench-extension-api` is the dynamic extension authoring surface.

```rust
#[switchyard::service(id = "egui-workbench.extension", version = 1)]
pub trait WorkbenchExtensionService {
    async fn describe(&mut self, request: DescribeRequest)
        -> ExtensionResult<ExtensionDescriptor>;
    async fn open_view(&mut self, request: OpenViewRequest)
        -> ExtensionResult<ViewReply>;
    async fn refresh_view(&mut self, request: RefreshViewRequest)
        -> ExtensionResult<ViewReply>;
    async fn ui_event(&mut self, request: UiEventRequest)
        -> ExtensionResult<ViewReply>;
    async fn invoke_command(&mut self, request: ExtensionCommandRequest)
        -> ExtensionResult<ExtensionCommandReply>;
    async fn resource(&mut self, request: UiResourceRequest)
        -> ExtensionResult<Option<UiResourceReply>>;
    async fn close_view(&mut self, request: CloseViewRequest)
        -> ExtensionResult<()>;
}
```

The service schema stays stable while contribution/UI payloads change.

Core DTOs:

```rust
pub struct DescribeRequest {
    pub ui_protocol: UiProtocolVersion,
    pub host_capabilities: Vec<String>,
}

pub struct ExtensionDescriptor {
    pub name: String,
    pub version: String,
    pub commands: Vec<ExtensionCommandDescriptor>,
    pub views: Vec<ExtensionViewDescriptor>,
    pub menus: Vec<ExtensionMenuContribution>,
    pub toolbars: Vec<ExtensionToolbarContribution>,
    pub settings: Vec<ExtensionSettingDescriptor>,
    pub required_host_capabilities: Vec<String>,
}

pub struct ExtensionViewDescriptor {
    pub kind: ViewKindId,
    pub title: String,
    pub icon: Option<String>,
    pub singleton: bool,
    pub context_keys: Vec<String>,
}

pub enum PortableContextExpr {
    Always,
    KeyTruthy { key: String },
    Equals { key: String, value: UiValue },
    Not(Box<PortableContextExpr>),
    All(Vec<PortableContextExpr>),
    Any(Vec<PortableContextExpr>),
}

pub struct ExtensionCommandDescriptor {
    pub id: String,
    pub title: String,
    pub description: String,
    pub category: String,
    pub icon: Option<String>,
    pub dangerous: bool,
    pub when: PortableContextExpr,
    pub visible_when: PortableContextExpr,
    pub argument_schema: Option<serde_json::Value>,
    pub output_schema: Option<serde_json::Value>,
}

pub enum ExtensionCommandItem {
    Command { id: String, arguments: UiValue },
    Separator,
}

pub struct ExtensionMenuContribution {
    pub id: String,
    pub title: String,
    pub priority: i32,
    pub items: Vec<ExtensionCommandItem>,
}

pub struct ExtensionToolbarContribution {
    pub id: String,
    pub priority: i32,
    pub items: Vec<ExtensionCommandItem>,
}

pub struct ExtensionSettingDescriptor {
    pub id: String,
    pub title: String,
    pub description: String,
    pub default_value: UiValue,
    pub schema: Option<serde_json::Value>,
}

pub struct ExtensionCommandRequest {
    pub execution_id: String,
    pub command: String,
    pub arguments: UiValue,
    pub context: ContextSnapshot,
}

pub struct ExtensionCommandReply {
    pub output: UiValue,
    pub invalidate_views: Vec<ViewInstanceId>,
}

pub struct ExtensionProtocolError {
    pub code: String,
    pub message: String,
    pub details: Option<UiValue>,
}

pub type ExtensionResult<T> = Result<T, ExtensionProtocolError>;
```

All wire DTOs derive owned serde traits and validation as appropriate. `PortableContextExpr` is deliberately a small stable subset converted to host `ContextExpr` during contribution preparation.

---

# 10. Phase W4 — real native hot reload

Repositories: `egui-workbench`, `switchyard`

Build `hot-reload-demo` with a stable host and a native Switchyard extension containing a pane/form/command/menu/state.

Manual acceptance:

1. launch host;
2. interact with pane;
3. edit plugin UI/command behavior;
4. successful build publishes without closing pane;
5. state survives;
6. introduce compile error;
7. previous generation/UI remains functional;
8. fix error;
9. next generation activates;
10. rollback works.

Development default native retirement is `NeverUnload`. Do not claim arbitrary native Rust dylibs are safely unloadable.

Add last-known-good snapshot behavior and optional controlled host restart after many retained generations/RSS threshold, preserving shell/plugin state across restart.

Gate: 50-generation stress run; no stale contribution invocation; failed build/candidate never destroys current UI.

---

# 11. Phase W5 — agent-native development loop

Add `cargo workbench dev` (or equivalent library-driven command) that launches the host, starts Switchyard watch/build, routes structured diagnostics into Workbench, emits machine-readable lifecycle events, and preserves the last good generation.

AgentInspector adds:

```rust
pub struct AgentExtensionInfo {
    pub id: String,
    pub generation: u64,
    pub backend: String,
    pub state: String,
    pub last_build: Option<String>,
    pub last_error: Option<String>,
}

pub struct AgentViewInfo {
    pub extension: String,
    pub kind: ViewKindId,
    pub view: ViewInstanceId,
    pub revision: ViewRevision,
    pub ack_through: EventSequence,
    pub widgets: Vec<ObservedWidget>,
}
```

Agent identity is `extension / view instance / widget key`, not screen coordinates. egui MCP remains complementary for rendered inspection and interaction.

---

# 12. Phase S2 — bidirectional host services for process/Wasm

Repository: `switchyard`

Process/Wasm Workbench extensions eventually need to call host services. Current one-way request/response semantics are insufficient.

Add backend-neutral host-provided services:

```text
native: HostV2 service-call function table
process: multiplexed bidirectional framed RPC with request IDs
Wasm: Component Model host imports
```

Capabilities become enforceable adapters, not just descriptive metadata.

Workbench initially exposes only deliberate capabilities such as command invocation, context reads, notifications, filesystem/resource access, clipboard/open-external, worker/network access as separately granted services.

Gate: same extension business logic can run native/process/Wasm against the same semantic service contract; denied capability fails explicitly; process crash cannot corrupt host.

---

# 13. Phase W6 — reusable host widgets/toolkit

Build richer host widgets as actual demos demand them:

- virtual data table/grid;
- tree;
- plot;
- property grid;
- output/terminal view;
- file browser;
- code editor;
- image viewer;
- timeline/node graph later.

These are host-owned egui controls addressed through `HostWidgetKind` + version. Keep large datasets out of the generic `UiNode` tree.

---

# 14. Phase W7 — lifecycle hardening

Cover extension disable/uninstall, open-view removal/reappearance, in-flight stale replies, process crash/reconnect policy, failed staged activation, candidate UI validation failure, service dependency failure, shutdown while extension tasks are live, and restart-threshold state restoration.

Central invariant:

> A failed edit, build, candidate, restore, contribution activation, UI validation/update, or extension crash must not destroy the last known good running Workbench state.

---

# 15. Required protocol tests

Unit/property tests:

1. serde round-trip every v1 node/event/update type;
2. `UiValue <-> serde_json::Value` round-trip;
3. duplicate widget keys rejected;
4. required key absence rejected;
5. NaN/infinity rejected;
6. limits enforced;
7. replacement revision must increase;
8. ack cannot move backward;
9. sibling reorder preserves derived egui ID for same `(extension, view, key)`;
10. optimistic text survives a reply acknowledging an older event;
11. authoritative value wins once its event is acknowledged;
12. direct command action emits host command intent without extension RPC;
13. extension event allocates one monotonic sequence;
14. CommandButton uses host visibility/enablement;
15. unknown host-widget kind/version renders diagnostic placeholder without panic;
16. malformed candidate snapshot never replaces last-good snapshot;
17. old-generation reply is rejected before reconciliation;
18. headless semantic renderer invokes same command ID as egui path;
19. agent observation retains stable keys/labels;
20. 1,000 snapshot revisions do not leak state for removed keys.

End-to-end:

```text
open view rev 1
focus/type in keyed field
reload plugin generation
rebind same view/key
preserve host interaction state where egui permits
emit event -> receive rev 2
introduce compile failure
rev 2 remains visible/usable
fix build
publish next generation
advance view without host restart
```

---

# 16. Switchyard audit findings incorporated by this plan

Critical before Workbench integration:

- generation-scoped callbacks/tasks use bare `GenerationId`; fix with `GenerationKey`;
- publication has no external participant; add staged publication;
- no first-class uninstall; add it;
- build diagnostics are not a first-class embedding API; retain/expose them.

High priority for process/Wasm:

- host capabilities are largely descriptive; add host service invocation;
- process protocol needs duplex/multiplexed RPC;
- Wasm world needs host imports.

Additional hardening:

- reject cross-plugin service provider collisions;
- enforce monotonic normal generations;
- controlled restart policy for long `NeverUnload` sessions;
- do not call Switchyard integration-ready until real native/process validation has executed on actual Rust toolchains.

---

# 17. Explicitly deferred from 0.4

Not on the critical path:

- deterministic-rs integration;
- deterministic frame/window simulation;
- custom winit/wgpu host;
- replacing eframe;
- cross-platform pixel determinism;
- arbitrary safe unloading of native Rust dylibs;
- remote/network Switchyard backend;
- plugin marketplace;
- collaborative documents;
- generalized distributed UI;
- raw egui objects across plugin ABI.

A future optional `workbench-deterministic` crate may test selected semantic components if a concrete bug class justifies it.

---

# 18. Cross-repository merge order

```text
S0/W0 baseline validation + correctness
    |
    +--> Switchyard GenerationKey/uninstall/diagnostics/watcher
    +--> Workbench retained correctness repairs
    |
W1 dynamic contribution ownership
    |
S1 staged Switchyard publication
    |
W2 extension API + workbench-switchyard + deferred commands
    |
W3 UI protocol + renderer
    |
W4 native hot reload demo
    |
W5 agent dev loop
    |
S2 host-service/process/Wasm bridge
    |
W6 toolkit
    |
W7 lifecycle hardening
    |
0.4 release
```

Cross-repository phases must cross-reference exact compatible commits/PRs until releases are published. Do not make unreleased git dependencies part of published crates without an explicit pin/release strategy.

---

# 19. Agent implementation protocol

Each phase is a merge gate. Implementation agents must:

1. read this plan and dependency gates;
2. inspect merged code rather than assuming sketches are exact;
3. keep Switchyard generic and Workbench-specific logic out of Switchyard;
4. add regression tests with lifecycle changes;
5. execute acceptance gates and retain evidence;
6. record deviations and rationale;
7. stop rather than paper over failed publication/rollback/lifecycle tests.

For cross-repository work, land the lower-level Switchyard capability first whenever Workbench depends on it.
