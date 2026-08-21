use crate::{
    AgentActionInfo, AgentInspector, AgentPaneInfo, AgentSnapshot, Application, Feature,
    LogicContext, Preset, WorkbenchBuilder,
    builder::{Blueprint, PaneDefinition},
    builtins,
};
use eframe::egui;
use egui_dock::DockState;
use egui_workbench_core::{
    ActionInvocation, ActionSource, ActivityId, Diagnostic, DiagnosticSeverity, KeyModifiers,
    KeySequence, KeyStroke, LayoutId, NavigationHistory, NavigationRequest, PaneRef, SettingScope,
    SettingStore, ThemeId, WorkbenchEffect,
};
use egui_workbench_runtime::{
    FileResourceProvider, RepaintSignal, RuntimeKernel, RuntimeKernelConfig, ShutdownBlocker,
    ShutdownDocumentDecision, TaskRuntime,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    marker::PhantomData,
    ops::{Deref, DerefMut},
    sync::Arc,
    time::Duration,
};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum WorkbenchError {
    #[error(transparent)]
    Eframe(#[from] eframe::Error),
}

/// 0.2 compatibility name. `TaskSpawner` is now the structured Tokio-backed runtime.
pub type TaskSpawner = TaskRuntime;

struct EguiRepaintSignal(egui::Context);
impl RepaintSignal for EguiRepaintSignal {
    fn request(&self) {
        self.0.request_repaint();
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct SavedLayout {
    pub dock_state: DockState<PaneRef>,
    pub primary_sidebar_visible: bool,
    pub secondary_sidebar_visible: bool,
    pub bottom_panel_visible: bool,
    pub active_activity: Option<ActivityId>,
    #[serde(default)]
    pub active_bottom_tab: String,
}

const PERSISTENCE_SCHEMA_VERSION: u32 = 3;
fn legacy_persistence_schema() -> u32 {
    2
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct PersistentState {
    #[serde(default = "legacy_persistence_schema")]
    pub schema_version: u32,
    pub dock_state: DockState<PaneRef>,
    pub active_activity: Option<ActivityId>,
    pub active_theme: ThemeId,
    pub primary_sidebar_visible: bool,
    pub secondary_sidebar_visible: bool,
    pub bottom_panel_visible: bool,
    #[serde(default)]
    pub active_bottom_tab: String,
    #[serde(default)]
    pub settings: SettingStore,
    #[serde(default)]
    pub selection: egui_workbench_core::Selection,
    #[serde(default)]
    pub saved_layouts: HashMap<LayoutId, SavedLayout>,
    #[serde(default)]
    pub recovery: Vec<egui_workbench_runtime::RecoverySnapshot>,
}

impl PersistentState {
    fn migrate(mut self) -> Self {
        // 0.2 stored workspace/user settings in the same shell snapshot. The
        // existing restore path splits those scopes; schema 3 additionally
        // persists crash-recovery document snapshots.
        if self.schema_version < PERSISTENCE_SCHEMA_VERSION {
            self.schema_version = PERSISTENCE_SCHEMA_VERSION;
        }
        self
    }
}

/// Eframe-specific state surrounding the UI-agnostic [`RuntimeKernel`].
// Visibility and overlay booleans are independent pieces of immediate-mode UI
// state rather than a mutually exclusive state machine.
#[allow(clippy::struct_excessive_bools)]
pub(crate) struct RuntimeState<A> {
    pub kernel: RuntimeKernel<A>,
    pub agent_inspector: Arc<AgentInspector>,
    pub navigation_requests: Vec<NavigationRequest>,
    pub navigation_history: NavigationHistory,

    pub dock_state: DockState<PaneRef>,
    pub panes: HashMap<PaneRef, Box<dyn crate::Pane<A>>>,
    pub active_activity: Option<ActivityId>,
    pub primary_sidebar_visible: bool,
    pub secondary_sidebar_visible: bool,
    pub bottom_panel_visible: bool,
    pub active_bottom_tab: String,

    pub command_palette_open: bool,
    pub quick_open_open: bool,
    pub theme_picker_open: bool,
    pub settings_open: bool,
    pub keybindings_open: bool,
    pub layouts_open: bool,
    pub layout_name: String,
    pub palette_state: egui_workbench_ui::QuickPickState,
    pub quick_open_state: egui_workbench_ui::QuickPickState,
    pub theme_picker_state: egui_workbench_ui::QuickPickState,

    pub pending_chord: Vec<KeyStroke>,
    pub chord_deadline: f64,
    pub saved_layouts: HashMap<LayoutId, SavedLayout>,
    pub shutdown_notified: bool,
    pub pending_document_close: Option<(egui_workbench_core::DocumentId, PaneRef)>,
}

impl<A> Deref for RuntimeState<A> {
    type Target = RuntimeKernel<A>;
    fn deref(&self) -> &Self::Target {
        &self.kernel
    }
}
impl<A> DerefMut for RuntimeState<A> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.kernel
    }
}

pub(crate) struct WorkbenchHost<A: Application> {
    pub title: String,
    pub app: A,
    pub blueprint: Blueprint<A>,
    pub runtime: RuntimeState<A>,
    storage_key: String,
    user_settings_key: String,
}

struct WorkbenchConfig {
    app_id: String,
    title: String,
    preset: Preset,
    native_options: eframe::NativeOptions,
    workspace_id: Option<String>,
    disabled: HashSet<Feature>,
    enabled: HashSet<Feature>,
}

pub struct Workbench<A> {
    config: WorkbenchConfig,
    marker: PhantomData<fn() -> A>,
}

impl<A: Application> Workbench<A> {
    #[must_use]
    pub fn new(app_id: impl Into<String>) -> Self {
        let app_id = app_id.into();
        Self {
            config: WorkbenchConfig {
                title: app_id.clone(),
                app_id,
                preset: Preset::VsCode,
                native_options: eframe::NativeOptions {
                    viewport: egui::ViewportBuilder::default()
                        .with_inner_size([1_280.0, 800.0])
                        .with_min_inner_size([800.0, 600.0]),
                    ..eframe::NativeOptions::default()
                },
                workspace_id: None,
                disabled: HashSet::new(),
                enabled: HashSet::new(),
            },
            marker: PhantomData,
        }
    }

    #[must_use]
    pub fn title(mut self, value: impl Into<String>) -> Self {
        self.config.title = value.into();
        self
    }
    #[must_use]
    pub fn preset(mut self, preset: Preset) -> Self {
        self.config.preset = preset;
        self
    }
    #[must_use]
    pub fn native_options(mut self, options: eframe::NativeOptions) -> Self {
        self.config.native_options = options;
        self
    }
    #[must_use]
    pub fn workspace_id(mut self, value: impl Into<String>) -> Self {
        self.config.workspace_id = Some(value.into());
        self
    }
    #[must_use]
    pub fn disable(mut self, feature: Feature) -> Self {
        self.config.disabled.insert(feature);
        self
    }
    #[must_use]
    pub fn enable(mut self, feature: Feature) -> Self {
        self.config.enabled.insert(feature);
        self
    }

    /// Run the native workbench application.
    ///
    /// # Errors
    ///
    /// Returns an error when eframe cannot create or run the native application.
    pub fn run(self) -> Result<(), WorkbenchError> {
        let WorkbenchConfig {
            app_id,
            title,
            preset,
            native_options,
            workspace_id,
            disabled,
            enabled,
        } = self.config;
        let window_title = title.clone();
        eframe::run_native(
            &window_title,
            native_options,
            Box::new(move |cc| {
                let mut builder = WorkbenchBuilder::<A>::new(preset);
                builtins::register(&mut builder);
                A::configure(&mut builder);
                for feature in disabled {
                    builder.disable(feature);
                }
                for feature in enabled {
                    builder.enable(feature);
                }
                builtins::prune_disabled(&mut builder);
                let blueprint = builder.finish();
                Ok(Box::new(WorkbenchHost::new(
                    cc,
                    &app_id,
                    workspace_id.as_deref(),
                    title,
                    blueprint,
                )))
            }),
        )?;
        Ok(())
    }
}

impl<A: Application> WorkbenchHost<A> {
    fn new(
        cc: &eframe::CreationContext<'_>,
        app_id: &str,
        workspace_id: Option<&str>,
        title: String,
        mut blueprint: Blueprint<A>,
    ) -> Self {
        let mut fonts = egui::FontDefinitions::default();
        egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
        cc.egui_ctx.set_fonts(fonts);

        let storage_key = workspace_id.map_or_else(
            || format!("egui-workbench::{app_id}"),
            |workspace| format!("egui-workbench::{app_id}::workspace::{workspace}"),
        );
        let user_settings_key = format!("egui-workbench::{app_id}::user-settings");
        let mut app = A::new(cc);

        let restored = if blueprint.features.contains(&Feature::Persistence) {
            cc.storage
                .and_then(|storage| eframe::get_value::<PersistentState>(storage, &storage_key))
                .map(PersistentState::migrate)
        } else {
            None
        };

        let legacy_user_settings =
            if blueprint.features.contains(&Feature::Persistence) && workspace_id.is_some() {
                let legacy_key = format!("egui-workbench::{app_id}");
                cc.storage
                    .and_then(|storage| eframe::get_value::<PersistentState>(storage, &legacy_key))
                    .map(PersistentState::migrate)
                    .map(|state| state.settings)
            } else {
                None
            };

        let restored_user_settings = if blueprint.features.contains(&Feature::Persistence) {
            cc.storage
                .and_then(|storage| eframe::get_value::<SettingStore>(storage, &user_settings_key))
        } else {
            None
        };
        let mut settings = SettingStore::default();
        for descriptor in &blueprint.settings {
            let restored_value = match descriptor.scope {
                SettingScope::User => restored_user_settings
                    .as_ref()
                    .and_then(|store| store.value(&descriptor.id))
                    .or_else(|| {
                        restored
                            .as_ref()
                            .and_then(|state| state.settings.value(&descriptor.id))
                    })
                    .or_else(|| {
                        legacy_user_settings
                            .as_ref()
                            .and_then(|store| store.value(&descriptor.id))
                    }),
                SettingScope::Workspace => restored
                    .as_ref()
                    .and_then(|state| state.settings.value(&descriptor.id)),
                SettingScope::Session => None,
            };
            settings.set_value(
                descriptor.id.clone(),
                restored_value
                    .cloned()
                    .unwrap_or_else(|| descriptor.default.clone()),
            );
        }

        let mut dock_state = restored.as_ref().map_or_else(
            || DockState::new(default_panes(&blueprint.panes)),
            |p| p.dock_state.clone(),
        );
        sanitize_dock_state(&blueprint.panes, &mut dock_state);
        if dock_state.iter_all_tabs().next().is_none() {
            dock_state = DockState::new(default_panes(&blueprint.panes));
        }

        let active_activity = restored
            .as_ref()
            .and_then(|p| p.active_activity.clone())
            .filter(|id| {
                blueprint
                    .activities
                    .iter()
                    .any(|activity| activity.id == *id)
            })
            .or_else(|| {
                blueprint
                    .activities
                    .iter()
                    .find(|a| a.default)
                    .or_else(|| blueprint.activities.first())
                    .map(|a| a.id.clone())
            });

        if let Some(restored) = &restored {
            let _ = blueprint.themes.select(&restored.active_theme);
        }
        blueprint.themes.active().apply(&cc.egui_ctx);

        if !blueprint.services.contains::<AgentInspector>() {
            blueprint.services.insert(AgentInspector::default());
        }
        let mut recovery_errors = Vec::new();
        if blueprint.features.contains(&Feature::Documents) {
            blueprint.documents.register_provider(FileResourceProvider);
            if let Some(restored) = &restored {
                for snapshot in &restored.recovery {
                    if let Err(error) = blueprint.documents.restore_recovery(snapshot.clone(), None)
                    {
                        recovery_errors.push(error.to_string());
                    }
                }
            }
        }

        let task_runtime = TaskRuntime::new(
            Arc::new(EguiRepaintSignal(cc.egui_ctx.clone())),
            default_cpu_limit(),
        )
        .expect("failed to create egui-workbench task runtime");
        let mut kernel_config = RuntimeKernelConfig::new(blueprint.actions.clone(), task_runtime);
        kernel_config.events = std::mem::take(&mut blueprint.event_handlers);
        kernel_config.services = blueprint.services.clone();
        kernel_config.managed_services = std::mem::take(&mut blueprint.managed_services);
        kernel_config.documents = blueprint.documents.clone();
        kernel_config.settings = settings;
        let mut kernel = RuntimeKernel::bootstrap(kernel_config);
        kernel.selection = restored
            .as_ref()
            .map_or_else(egui_workbench_core::Selection::default, |p| {
                p.selection.clone()
            });
        for error in recovery_errors {
            kernel.diagnostics.push(Diagnostic::new(
                DiagnosticSeverity::Warning,
                "recovery",
                error,
            ));
        }
        let bootstrap_handle = kernel.handle();
        app.initialize_runtime(&bootstrap_handle);
        kernel
            .start()
            .expect("failed to start egui-workbench managed services");
        let agent_inspector = kernel.services.resolve::<AgentInspector>().expect(
            "AgentInspector service must remain registered after application initialization",
        );

        let mut runtime = RuntimeState {
            kernel,
            agent_inspector,
            navigation_requests: Vec::new(),
            navigation_history: NavigationHistory::default(),
            dock_state,
            panes: HashMap::new(),
            active_activity,
            primary_sidebar_visible: restored.as_ref().is_none_or(|p| p.primary_sidebar_visible),
            secondary_sidebar_visible: restored
                .as_ref()
                .is_none_or(|p| p.secondary_sidebar_visible),
            bottom_panel_visible: restored.as_ref().is_none_or(|p| p.bottom_panel_visible),
            active_bottom_tab: initial_bottom_tab(
                &blueprint,
                restored.as_ref().map(|p| p.active_bottom_tab.as_str()),
            ),
            command_palette_open: false,
            quick_open_open: false,
            theme_picker_open: false,
            settings_open: false,
            keybindings_open: false,
            layouts_open: false,
            layout_name: String::new(),
            palette_state: egui_workbench_ui::QuickPickState::default(),
            quick_open_state: egui_workbench_ui::QuickPickState::default(),
            theme_picker_state: egui_workbench_ui::QuickPickState::default(),
            pending_chord: Vec::new(),
            chord_deadline: 0.0,
            saved_layouts: restored.map_or_else(HashMap::new, |p| p.saved_layouts),
            shutdown_notified: false,
            pending_document_close: None,
        };
        for layout in runtime.saved_layouts.values_mut() {
            sanitize_dock_state(&blueprint.panes, &mut layout.dock_state);
            if layout.active_activity.as_ref().is_some_and(|id| {
                !blueprint
                    .activities
                    .iter()
                    .any(|activity| activity.id == *id)
            }) {
                layout.active_activity = None;
            }
            layout.active_bottom_tab =
                initial_bottom_tab(&blueprint, Some(layout.active_bottom_tab.as_str()));
        }

        let host = Self {
            title,
            app,
            blueprint,
            runtime,
            storage_key,
            user_settings_key,
        };
        host.refresh_agent_snapshot();
        host
    }

    fn build_agent_snapshot(&self) -> AgentSnapshot {
        let actions = self
            .blueprint
            .actions
            .descriptors()
            .map(|descriptor| AgentActionInfo {
                id: descriptor.id.to_string(),
                title: descriptor.metadata.title.clone(),
                description: descriptor.metadata.description.clone(),
                category: descriptor.metadata.category.clone(),
                enabled: self
                    .blueprint
                    .actions
                    .is_enabled(&descriptor.id, &self.runtime.contexts),
                visible: self
                    .blueprint
                    .actions
                    .is_visible(&descriptor.id, &self.runtime.contexts),
                dangerous: descriptor.metadata.dangerous,
                takes_arguments: descriptor.takes_arguments,
                argument_type: descriptor.argument_type.to_owned(),
                output_type: descriptor.output_type.to_owned(),
                shortcuts: self
                    .blueprint
                    .keymap
                    .iter()
                    .filter(|binding| binding.action == descriptor.id)
                    .map(|binding| binding.sequence.to_string())
                    .collect(),
            })
            .collect();
        let pane_kinds = self
            .blueprint
            .panes
            .iter()
            .map(|definition| crate::AgentPaneKindInfo {
                kind: definition.kind.clone(),
                title: definition.title.clone(),
                singleton: definition.singleton,
            })
            .collect();
        let panes = self
            .runtime
            .dock_state
            .iter_all_tabs()
            .map(|(_, reference)| {
                let title = self
                    .blueprint
                    .panes
                    .iter()
                    .find(|definition| definition.kind == reference.kind)
                    .map_or_else(
                        || reference.kind.to_string(),
                        |definition| definition.title.clone(),
                    );
                AgentPaneInfo {
                    reference: reference.clone(),
                    title,
                }
            })
            .collect();
        AgentSnapshot {
            actions,
            pane_kinds,
            panes,
            selection: self.runtime.selection.primary().cloned(),
            tasks: self.runtime.tasks.snapshots(),
            context: AgentSnapshot::context_values(&self.runtime.contexts),
            services: self.runtime.services.descriptors(),
            managed_services: self.runtime.services_snapshot(),
            documents: self.runtime.documents.records(),
            event_types: self
                .runtime
                .event_handlers
                .event_types()
                .into_iter()
                .map(str::to_owned)
                .collect(),
            command_executions: self.runtime.executions(),
            runtime_phase: self.runtime.shutdown().phase,
        }
    }

    fn refresh_agent_snapshot(&self) {
        self.runtime
            .agent_inspector
            .publish(self.build_agent_snapshot());
    }

    fn apply_effects(&mut self, ctx: &egui::Context) {
        let effects: Vec<_> = self.runtime.drain_effects().collect();
        for effect in effects {
            match effect {
                WorkbenchEffect::ToggleCommandPalette => {
                    self.runtime.command_palette_open = !self.runtime.command_palette_open;
                    self.runtime.palette_state.request_focus = true;
                }
                WorkbenchEffect::ToggleQuickOpen => {
                    self.runtime.quick_open_open = !self.runtime.quick_open_open;
                    self.runtime.quick_open_state.request_focus = true;
                }
                WorkbenchEffect::ToggleThemePicker => {
                    self.runtime.theme_picker_open = !self.runtime.theme_picker_open;
                    self.runtime.theme_picker_state.request_focus = true;
                }
                WorkbenchEffect::ToggleBottomPanel => {
                    self.runtime.bottom_panel_visible = !self.runtime.bottom_panel_visible;
                }
                WorkbenchEffect::TogglePrimarySidebar => {
                    self.runtime.primary_sidebar_visible = !self.runtime.primary_sidebar_visible;
                }
                WorkbenchEffect::ToggleSecondarySidebar => {
                    self.runtime.secondary_sidebar_visible =
                        !self.runtime.secondary_sidebar_visible;
                }
                WorkbenchEffect::ToggleSettings => {
                    self.runtime.settings_open = !self.runtime.settings_open;
                }
                WorkbenchEffect::ToggleKeybindings => {
                    self.runtime.keybindings_open = !self.runtime.keybindings_open;
                }
                WorkbenchEffect::ToggleLayouts => {
                    self.runtime.layouts_open = !self.runtime.layouts_open;
                }
                WorkbenchEffect::SelectActivity(id) => {
                    if self
                        .blueprint
                        .activities
                        .iter()
                        .any(|activity| activity.id == id)
                    {
                        self.runtime.active_activity = Some(id);
                    }
                }
                WorkbenchEffect::SelectTheme(id) => {
                    if self.blueprint.themes.select(&id) {
                        self.blueprint.themes.active().apply(ctx);
                    }
                }
                WorkbenchEffect::SaveLayout(id) => self.save_layout(id),
                WorkbenchEffect::LoadLayout(id) => self.load_layout(&id),
                WorkbenchEffect::Navigate(request) => {
                    self.runtime.navigation_requests.push(request);
                }
                // Kernel-internal effects are normally consumed before this adapter sees them.
                WorkbenchEffect::SetSelection(object) => self.runtime.selection.set(object),
                WorkbenchEffect::ClearSelection => self.runtime.selection.clear(),
                WorkbenchEffect::RequestClose => self.runtime.request_shutdown(),
            }
        }
    }

    pub(crate) fn save_layout(&mut self, id: LayoutId) {
        self.runtime.saved_layouts.insert(
            id,
            SavedLayout {
                dock_state: self.runtime.dock_state.clone(),
                primary_sidebar_visible: self.runtime.primary_sidebar_visible,
                secondary_sidebar_visible: self.runtime.secondary_sidebar_visible,
                bottom_panel_visible: self.runtime.bottom_panel_visible,
                active_activity: self.runtime.active_activity.clone(),
                active_bottom_tab: self.runtime.active_bottom_tab.clone(),
            },
        );
    }

    pub(crate) fn load_layout(&mut self, id: &LayoutId) {
        if let Some(layout) = self.runtime.saved_layouts.get(id).cloned() {
            let mut dock_state = layout.dock_state;
            sanitize_dock_state(&self.blueprint.panes, &mut dock_state);
            if dock_state.iter_all_tabs().next().is_none() {
                dock_state = DockState::new(default_panes(&self.blueprint.panes));
            }
            self.runtime.dock_state = dock_state;
            self.runtime.primary_sidebar_visible = layout.primary_sidebar_visible;
            self.runtime.secondary_sidebar_visible = layout.secondary_sidebar_visible;
            self.runtime.bottom_panel_visible = layout.bottom_panel_visible;
            self.runtime.active_activity = layout
                .active_activity
                .filter(|id| {
                    self.blueprint
                        .activities
                        .iter()
                        .any(|activity| activity.id == *id)
                })
                .or_else(|| {
                    self.blueprint
                        .activities
                        .iter()
                        .find(|activity| activity.default)
                        .or_else(|| self.blueprint.activities.first())
                        .map(|activity| activity.id.clone())
                });
            self.runtime.active_bottom_tab =
                initial_bottom_tab(&self.blueprint, Some(layout.active_bottom_tab.as_str()));
            self.prune_pane_instances();
        }
    }

    fn apply_navigation(&mut self) {
        let requests = std::mem::take(&mut self.runtime.navigation_requests);
        for request in requests {
            match request {
                NavigationRequest::Open(reference) | NavigationRequest::Focus(reference) => {
                    self.open_pane(reference, true);
                }
                NavigationRequest::Close(reference) => {
                    if let Some(reference) = self.normalize_pane_ref(reference) {
                        if let Some(path) = self.runtime.dock_state.find_tab(&reference) {
                            self.runtime.dock_state.remove_tab(path);
                        }
                        self.runtime.panes.remove(&reference);
                    }
                }
                NavigationRequest::Back => {
                    if let Some(reference) = self.runtime.navigation_history.back() {
                        self.open_pane(reference, false);
                    }
                }
                NavigationRequest::Forward => {
                    if let Some(reference) = self.runtime.navigation_history.forward() {
                        self.open_pane(reference, false);
                    }
                }
            }
        }
    }

    fn open_pane(&mut self, reference: PaneRef, record_history: bool) {
        let Some(reference) = self.normalize_pane_ref(reference) else {
            return;
        };
        self.ensure_pane_instance(&reference);
        if self.runtime.dock_state.find_tab(&reference).is_none() {
            self.runtime
                .dock_state
                .push_to_focused_leaf(reference.clone());
        }
        if let Some(path) = self.runtime.dock_state.find_tab(&reference) {
            let node = path.node_path();
            let _ = self.runtime.dock_state.set_active_tab(path);
            self.runtime.dock_state.set_focused_node_and_surface(node);
        }
        if record_history {
            self.runtime.navigation_history.visit(reference);
        }
    }

    fn normalize_pane_ref(&mut self, reference: PaneRef) -> Option<PaneRef> {
        let Some(definition) = self
            .blueprint
            .panes
            .iter()
            .find(|definition| definition.kind == reference.kind)
        else {
            self.runtime.diagnostics.push(Diagnostic::new(
                DiagnosticSeverity::Warning,
                "workbench",
                format!("Unknown pane kind: {}", reference.kind),
            ));
            return None;
        };
        Some(if definition.singleton {
            PaneRef::singleton(definition.kind.clone())
        } else {
            reference
        })
    }

    fn prune_pane_instances(&mut self) {
        let open: HashSet<_> = self
            .runtime
            .dock_state
            .iter_all_tabs()
            .map(|(_, tab)| tab.clone())
            .collect();
        self.runtime
            .panes
            .retain(|reference, _| open.contains(reference));
    }

    pub(crate) fn ensure_pane_instance(&mut self, reference: &PaneRef) {
        if self.runtime.panes.contains_key(reference) {
            return;
        }
        if let Some(definition) = self
            .blueprint
            .panes
            .iter()
            .find(|definition| definition.kind == reference.kind)
        {
            self.runtime
                .panes
                .insert(reference.clone(), (definition.factory)(reference));
        }
    }

    fn update_context_keys(&mut self, ctx: &egui::Context) {
        use egui_workbench_core::builtin;
        let has_selection = !self.runtime.selection.is_empty();
        let selection_kind = self
            .runtime
            .selection
            .primary()
            .map(|primary| primary.kind.clone());
        let background_tasks = self.runtime.tasks.running_count() as u64;
        let safe_mode = self
            .runtime
            .settings
            .get(builtins::SAFE_MODE_SETTING)
            .unwrap_or(false);
        let command_palette_open = self.runtime.command_palette_open;
        let dirty_documents = self
            .runtime
            .documents
            .records()
            .iter()
            .filter(|record| record.dirty())
            .count() as u64;
        let active_activity = self
            .runtime
            .active_activity
            .as_ref()
            .map(ToString::to_string);
        self.runtime
            .contexts
            .set(builtin::HAS_SELECTION, has_selection);
        if let Some(kind) = selection_kind {
            self.runtime.contexts.set(builtin::SELECTION_KIND, kind);
        } else {
            self.runtime.contexts.remove(builtin::SELECTION_KIND);
        }
        self.runtime
            .contexts
            .set(builtin::BACKGROUND_TASKS, background_tasks);
        self.runtime.contexts.set(builtin::SAFE_MODE, safe_mode);
        self.runtime
            .contexts
            .set(builtin::COMMAND_PALETTE_OPEN, command_palette_open);
        self.runtime
            .contexts
            .set(builtin::TEXT_INPUT_FOCUSED, ctx.egui_wants_keyboard_input());
        self.runtime
            .contexts
            .set(builtin::DIRTY_DOCUMENTS, dirty_documents);
        if let Some(activity) = active_activity {
            self.runtime
                .contexts
                .set(builtin::ACTIVE_ACTIVITY, activity);
        } else {
            self.runtime.contexts.remove(builtin::ACTIVE_ACTIVITY);
        }
        let active_pane = self
            .runtime
            .dock_state
            .find_active_focused()
            .map(|(_, pane)| format!("{}/{}", pane.kind, pane.instance));
        if let Some(active_pane) = active_pane {
            self.runtime.contexts.set(builtin::ACTIVE_PANE, active_pane);
        } else {
            self.runtime.contexts.remove(builtin::ACTIVE_PANE);
        }
        self.refresh_agent_snapshot();
    }

    pub(crate) fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        let text_input_focused = ctx.egui_wants_keyboard_input();
        if text_input_focused {
            self.runtime.pending_chord.clear();
        }
        let now = ctx.input(|input| input.time);
        if now > self.runtime.chord_deadline {
            self.runtime.pending_chord.clear();
        }
        let events = ctx.input(|input| input.events.clone());
        for event in events {
            let egui::Event::Key {
                key,
                pressed: true,
                repeat: false,
                modifiers,
                ..
            } = event
            else {
                continue;
            };
            if text_input_focused
                && !(modifiers.command || modifiers.ctrl || modifiers.alt || modifiers.mac_cmd)
            {
                continue;
            }
            let stroke = KeyStroke {
                key: format!("{key:?}"),
                modifiers: KeyModifiers {
                    primary: modifiers.command,
                    control: modifiers.ctrl,
                    alt: modifiers.alt,
                    shift: modifiers.shift,
                    command: modifiers.mac_cmd,
                },
            };
            let mut candidate = self.runtime.pending_chord.clone();
            candidate.push(stroke.clone());
            let candidate_sequence = KeySequence(candidate.clone());
            if self.try_sequence(&candidate_sequence) {
                self.runtime.pending_chord.clear();
                continue;
            }
            if self.has_sequence_prefix(&candidate) {
                self.runtime.pending_chord = candidate;
                self.runtime.chord_deadline = now + 1.5;
                continue;
            }
            self.runtime.pending_chord.clear();
            let sequence = KeySequence::single(stroke);
            let _ = self.try_sequence(&sequence);
        }
    }

    fn try_sequence(&mut self, sequence: &KeySequence) -> bool {
        let Some(action) = self
            .blueprint
            .keymap
            .matching(sequence, &self.runtime.contexts)
            .next()
            .map(|binding| binding.action.clone())
        else {
            return false;
        };
        self.runtime.dispatch(ActionInvocation {
            execution_id: egui_workbench_core::CommandExecutionId::new(
                uuid::Uuid::new_v4().to_string(),
            ),
            id: action,
            arguments: serde_json::Value::Null,
            source: ActionSource::Shortcut,
        });
        true
    }

    fn has_sequence_prefix(&self, prefix: &[KeyStroke]) -> bool {
        self.blueprint.keymap.iter().any(|binding| {
            binding.sequence.0.len() > prefix.len()
                && binding.sequence.starts_with_input(prefix)
                && self.runtime.contexts.evaluate(&binding.when)
        })
    }

    fn persistent_state(&self) -> PersistentState {
        let mut settings = self.runtime.settings.clone();
        settings.retain(|id, _| {
            self.blueprint.settings.iter().any(|descriptor| {
                descriptor.id == *id && descriptor.scope == SettingScope::Workspace
            })
        });
        PersistentState {
            schema_version: PERSISTENCE_SCHEMA_VERSION,
            dock_state: self.runtime.dock_state.clone(),
            active_activity: self.runtime.active_activity.clone(),
            active_theme: self.blueprint.themes.active_id().clone(),
            primary_sidebar_visible: self.runtime.primary_sidebar_visible,
            secondary_sidebar_visible: self.runtime.secondary_sidebar_visible,
            bottom_panel_visible: self.runtime.bottom_panel_visible,
            active_bottom_tab: self.runtime.active_bottom_tab.clone(),
            settings,
            selection: self.runtime.selection.clone(),
            saved_layouts: self.runtime.saved_layouts.clone(),
            recovery: if self.blueprint.features.contains(&Feature::Documents) {
                self.runtime.documents.recovery_snapshots()
            } else {
                Vec::new()
            },
        }
    }

    fn render_shutdown_guard(&mut self, ctx: &egui::Context) {
        let Some(ShutdownBlocker::DirtyDocuments(documents)) =
            self.runtime.shutdown().blocker.clone()
        else {
            return;
        };
        egui::Window::new("Unsaved documents")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label(format!(
                    "{} document(s) have unsaved changes.",
                    documents.len()
                ));
                for id in documents.iter().take(8) {
                    if let Some(record) = self.runtime.documents.record(id) {
                        ui.monospace(record.uri.as_ref().map_or_else(
                            || format!("untitled:{id}"),
                            |uri| uri.as_str().to_owned(),
                        ));
                    }
                }
                ui.separator();
                ui.horizontal(|ui| {
                    let can_save_all = documents.iter().all(|id| {
                        self.runtime
                            .documents
                            .record(id)
                            .is_some_and(|record| record.uri.is_some())
                    });
                    if ui
                        .add_enabled(can_save_all, egui::Button::new("Save All"))
                        .clicked()
                    {
                        self.runtime
                            .resolve_shutdown_documents(ShutdownDocumentDecision::SaveAll);
                    }
                    if ui.button("Discard All").clicked() {
                        self.runtime
                            .resolve_shutdown_documents(ShutdownDocumentDecision::DiscardAll);
                    }
                    if ui.button("Cancel").clicked() {
                        self.runtime
                            .resolve_shutdown_documents(ShutdownDocumentDecision::Cancel);
                    }
                });
            });
    }
}

fn sanitize_dock_state<A>(definitions: &[PaneDefinition<A>], dock_state: &mut DockState<PaneRef>) {
    let mut seen = HashSet::new();
    dock_state.retain_tabs(|tab| {
        let Some(definition) = definitions
            .iter()
            .find(|definition| definition.kind == tab.kind)
        else {
            return false;
        };
        if definition.singleton {
            *tab = PaneRef::singleton(definition.kind.clone());
        }
        seen.insert(tab.clone())
    });
}

fn initial_bottom_tab<A>(blueprint: &Blueprint<A>, restored: Option<&str>) -> String {
    let mut valid = Vec::new();
    if blueprint.features.contains(&Feature::Tasks) {
        valid.push("tasks".to_owned());
    }
    if blueprint.features.contains(&Feature::Notifications) {
        valid.push("notifications".to_owned());
    }
    if blueprint.features.contains(&Feature::Diagnostics) {
        valid.push("problems".to_owned());
    }
    if blueprint.features.contains(&Feature::Output) {
        valid.push("output".to_owned());
    }
    valid.extend(blueprint.custom_panels.iter().map(|panel| panel.id.clone()));
    restored
        .filter(|id| valid.iter().any(|candidate| candidate == id))
        .map_or_else(|| valid.first().cloned().unwrap_or_default(), str::to_owned)
}

fn default_panes<A>(definitions: &[PaneDefinition<A>]) -> Vec<PaneRef> {
    definitions
        .iter()
        .filter_map(|definition| {
            let instance = definition.default_instance.as_ref()?;
            Some(if definition.singleton {
                PaneRef::singleton(definition.kind.clone())
            } else {
                PaneRef::new(definition.kind.clone(), instance.clone())
            })
        })
        .collect()
}

fn default_cpu_limit() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get().saturating_sub(1).max(1))
}

impl<A: Application> eframe::App for WorkbenchHost<A> {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if ctx.input(|input| input.viewport().close_requested()) && !self.runtime.should_close() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.runtime.request_shutdown();
        }

        self.apply_effects(ctx);
        self.apply_navigation();
        let _ = self.runtime.tick(&mut self.app);
        self.apply_effects(ctx);
        self.apply_navigation();
        self.update_context_keys(ctx);

        let tasks = self.runtime.tasks.clone();
        let task_runtime = self.runtime.task_runtime.clone();
        let events = self.runtime.events.clone();
        let documents = self.runtime.documents.clone();
        let services = self.runtime.services.clone();
        let kernel = &mut self.runtime.kernel;
        let mut logic = LogicContext {
            contexts: &mut kernel.contexts,
            settings: &mut kernel.settings,
            selection: &mut kernel.selection,
            tasks: &tasks,
            task_runtime: &task_runtime,
            task_spawner: &task_runtime,
            notifications: &mut kernel.notifications,
            diagnostics: &mut kernel.diagnostics,
            output: &mut kernel.output,
            services: &services,
            documents: &documents,
            events: &events,
            undo: &mut kernel.undo,
            pending_commands: &mut kernel.pending_commands,
            effects: &mut kernel.effects,
        };
        self.app.logic(&mut logic);

        let _ = self.runtime.tick(&mut self.app);
        self.apply_effects(ctx);
        self.apply_navigation();
        self.update_context_keys(ctx);

        if self.runtime.should_close() {
            if !self.runtime.shutdown_notified {
                self.app.shutdown_complete();
                self.runtime.shutdown_notified = true;
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else if self.runtime.tasks.running_count() > 0
            || !self.runtime.pending_commands.is_empty()
            || self.runtime.events.queued_len() > 0
        {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.blueprint.themes.active().apply(ui.ctx());
        self.handle_shortcuts(ui.ctx());
        self.render_shell(ui);
        self.render_shutdown_guard(ui.ctx());
        if !self.runtime.pending_commands.is_empty() || !self.runtime.effects.is_empty() {
            ui.ctx().request_repaint();
        }
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        if self.blueprint.features.contains(&Feature::Persistence) {
            eframe::set_value(storage, &self.storage_key, &self.persistent_state());
            let mut user_settings = self.runtime.settings.clone();
            user_settings.retain(|id, _| {
                self.blueprint.settings.iter().any(|descriptor| {
                    descriptor.id == *id && descriptor.scope == SettingScope::User
                })
            });
            eframe::set_value(storage, &self.user_settings_key, &user_settings);
        }
        self.app.save(storage);
    }

    fn persist_egui_memory(&self) -> bool {
        true
    }
}
