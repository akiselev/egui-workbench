use crate::{
    builder::{CommandContribution, ContextMenuDefinition},
    ui::Theme,
};
use egui::Ui;
use egui_workbench_core::{
    Action, ActionId, ActionRegistry, Command, CommandInvocation, CommandSource, ContextStore,
    Diagnostics, DocumentId, Keymap, NavigationRequest, NotificationCenter, ObjectRef,
    OutputChannels, PaneRef, Selection, ServiceRegistry, SettingStore, TaskManager, TaskSnapshot,
    UndoManager, WorkbenchEffect,
};
use egui_workbench_runtime::{
    DocumentError, DocumentManager, DocumentRecord, EventHub, TaskRuntime,
};
use serde::Serialize;
use std::collections::VecDeque;

/// Read-only task surface exposed while rendering. Cancellation/spawning are
/// semantic effects and therefore live in commands or `LogicContext`.
#[derive(Clone, Copy)]
pub struct TaskView<'a> {
    manager: &'a TaskManager,
}
impl<'a> TaskView<'a> {
    #[must_use]
    pub(crate) fn new(manager: &'a TaskManager) -> Self {
        Self { manager }
    }
    #[must_use]
    pub fn snapshots(self) -> Vec<TaskSnapshot> {
        self.manager.snapshots()
    }
    #[must_use]
    pub fn running_count(self) -> usize {
        self.manager.running_count()
    }
}

/// Read-only document surface exposed while rendering. Edits, saves, conflict
/// resolution and close decisions run through commands/logic.
#[derive(Clone, Copy)]
pub struct DocumentView<'a> {
    manager: &'a DocumentManager,
}
impl<'a> DocumentView<'a> {
    #[must_use]
    pub(crate) fn new(manager: &'a DocumentManager) -> Self {
        Self { manager }
    }
    #[must_use]
    pub fn records(self) -> Vec<DocumentRecord> {
        self.manager.records()
    }
    #[must_use]
    pub fn record(self, id: &DocumentId) -> Option<DocumentRecord> {
        self.manager.record(id)
    }
    #[must_use]
    pub fn can_undo(self, id: &DocumentId) -> bool {
        self.manager.can_undo(id)
    }
    #[must_use]
    pub fn can_redo(self, id: &DocumentId) -> bool {
        self.manager.can_redo(id)
    }
    /// Read a typed document value.
    ///
    /// # Errors
    ///
    /// Returns an error when the document is not ready or has a different type.
    pub fn read<T: Send + Sync + 'static, R>(
        self,
        id: &DocumentId,
        read: impl FnOnce(&T) -> R,
    ) -> Result<R, DocumentError> {
        self.manager.read(id, read)
    }
}

/// Dockable workbench content.
///
/// Rendering receives immutable domain state in 0.3. Semantic mutations must be
/// expressed as commands (or document operations) and are executed in the next
/// runtime logic pass.
pub trait Pane<A>: 'static {
    fn title(&self, app: &A) -> String;
    fn ui(&mut self, app: &A, ui: &mut Ui, cx: &mut PaneContext<'_, A>);
    fn closeable(&self) -> bool {
        true
    }
    /// Associate this pane with a runtime-managed document. The shell uses this
    /// for dirty tab decoration and document-aware close behavior.
    fn document(&self) -> Option<DocumentId> {
        None
    }
}

pub trait Sidebar<A>: 'static {
    fn ui(&mut self, app: &A, ui: &mut Ui, cx: &mut UiContext<'_, A>);
}
pub trait BottomPanel<A>: 'static {
    fn ui(&mut self, app: &A, ui: &mut Ui, cx: &mut UiContext<'_, A>);
}
pub trait Inspector<A>: 'static {
    fn ui(&mut self, app: &A, ui: &mut Ui, cx: &mut UiContext<'_, A>);
}

/// Read-oriented UI access plus intent queues. Application panes cannot obtain
/// `&mut A` or mutable Workbench stores from here.
pub struct UiContext<'a, A> {
    pub actions: &'a ActionRegistry<A>,
    pub keymap: &'a Keymap,
    pub contexts: &'a ContextStore,
    pub settings: &'a SettingStore,
    pub selection: &'a Selection,
    pub tasks: TaskView<'a>,
    pub notifications: &'a NotificationCenter,
    pub diagnostics: &'a Diagnostics,
    pub output: &'a OutputChannels,
    pub services: &'a ServiceRegistry,
    pub documents: DocumentView<'a>,
    pub undo: &'a UndoManager<A>,
    pub context_menus: &'a [ContextMenuDefinition],
    pub theme: &'a Theme,
    pub(crate) pending_commands: &'a mut VecDeque<CommandInvocation>,
    pub(crate) effects: &'a mut VecDeque<WorkbenchEffect>,
}

impl<A> UiContext<'_, A> {
    pub fn dispatch(&mut self, invocation: CommandInvocation) {
        self.pending_commands.push_back(invocation);
    }

    /// Errors when `args` cannot be serialized; nothing is dispatched in that case.
    ///
    /// # Errors
    /// Returns `serde_json::Error` when `args` cannot be serialized to JSON.
    pub fn invoke<Args: Serialize, Output>(
        &mut self,
        command: Command<Args, Output>,
        args: Args,
    ) -> serde_json::Result<()> {
        self.invoke_from(command, args, CommandSource::Button)
    }

    /// Errors when `args` cannot be serialized; nothing is dispatched in that case.
    ///
    /// # Errors
    /// Returns `serde_json::Error` when `args` cannot be serialized to JSON.
    pub fn invoke_from<Args: Serialize, Output>(
        &mut self,
        command: Command<Args, Output>,
        args: Args,
        source: CommandSource,
    ) -> serde_json::Result<()> {
        self.dispatch(CommandInvocation::new(command, args)?.from_source(source));
        Ok(())
    }

    pub fn action_button<T: Serialize>(
        &mut self,
        ui: &mut Ui,
        action: Action<T>,
        args: T,
    ) -> egui::Response {
        self.command_button(ui, action, args)
    }

    pub fn command_button<Args: Serialize, Output>(
        &mut self,
        ui: &mut Ui,
        command: Command<Args, Output>,
        args: Args,
    ) -> egui::Response {
        let id = ActionId::from(command.id());
        let enabled = self.actions.is_enabled(&id, self.contexts);
        let visible = self.actions.is_visible(&id, self.contexts);
        if !visible {
            return ui.allocate_response(egui::Vec2::ZERO, egui::Sense::hover());
        }
        let response = ui
            .push_id(command.id(), |ui| {
                if let Some(descriptor) = self.actions.descriptor(&id) {
                    egui_workbench_ui::ActionButton::new(descriptor)
                        .enabled(enabled)
                        .show(ui)
                } else {
                    ui.add_enabled(false, egui::Button::new(command.id()))
                }
            })
            .inner;
        if response.clicked() {
            // Widget helpers cannot surface encode errors; a failed encode dispatches nothing.
            let _ = self.invoke_from(command, args, CommandSource::Button);
        }
        response
    }

    pub fn action_menu_item<T: Serialize>(
        &mut self,
        ui: &mut Ui,
        action: Action<T>,
        args: T,
    ) -> egui::Response {
        self.command_menu_item(ui, action, args)
    }

    pub fn command_menu_item<Args: Serialize, Output>(
        &mut self,
        ui: &mut Ui,
        command: Command<Args, Output>,
        args: Args,
    ) -> egui::Response {
        let id = ActionId::from(command.id());
        let enabled = self.actions.is_enabled(&id, self.contexts);
        let visible = self.actions.is_visible(&id, self.contexts);
        if !visible {
            return ui.allocate_response(egui::Vec2::ZERO, egui::Sense::hover());
        }
        let title = self
            .actions
            .descriptor(&id)
            .map_or(command.id(), |descriptor| {
                descriptor.metadata.title.as_str()
            });
        let shortcut = self
            .keymap
            .iter()
            .find(|binding| binding.action == id)
            .map(|binding| binding.sequence.to_string());
        let mut button = egui::Button::new(title);
        if let Some(shortcut) = shortcut {
            button = button.shortcut_text(shortcut);
        }
        let response = ui
            .push_id(command.id(), |ui| ui.add_enabled(enabled, button))
            .inner;
        if response.clicked() {
            // Widget helpers cannot surface encode errors; a failed encode dispatches nothing.
            let _ = self.invoke_from(command, args, CommandSource::Menu);
        }
        response
    }

    /// Render a declaratively registered context menu into the current popup.
    /// Returns `true` when a matching contribution exists.
    pub fn render_context_menu(&mut self, id: &str, ui: &mut Ui) -> bool {
        let Some(items) = self
            .context_menus
            .iter()
            .find(|menu| menu.id == id)
            .map(|menu| menu.items.clone())
        else {
            return false;
        };
        for item in items {
            match item {
                CommandContribution::Separator => {
                    ui.separator();
                }
                CommandContribution::Command { id, arguments } => {
                    if !self.actions.is_visible(&id, self.contexts) {
                        continue;
                    }
                    let Some(descriptor) = self.actions.descriptor(&id) else {
                        continue;
                    };
                    let enabled = self.actions.is_enabled(&id, self.contexts);
                    let shortcut = self
                        .keymap
                        .iter()
                        .find(|binding| binding.action == id)
                        .map(|binding| binding.sequence.to_string());
                    let mut button = egui::Button::new(&descriptor.metadata.title);
                    if let Some(shortcut) = shortcut {
                        button = button.shortcut_text(shortcut);
                    }
                    if ui.add_enabled(enabled, button).clicked() {
                        self.dispatch(
                            CommandInvocation::raw(id, arguments)
                                .from_source(CommandSource::ContextMenu),
                        );
                        ui.close();
                    }
                }
            }
        }
        true
    }

    pub fn effect(&mut self, effect: WorkbenchEffect) {
        self.effects.push_back(effect);
    }
    pub fn select(&mut self, object: ObjectRef) {
        self.effect(WorkbenchEffect::SetSelection(object));
    }
    pub fn clear_selection(&mut self) {
        self.effect(WorkbenchEffect::ClearSelection);
    }
    pub fn open(&mut self, pane: PaneRef) {
        self.effect(WorkbenchEffect::Navigate(NavigationRequest::Open(pane)));
    }
    pub fn focus(&mut self, pane: PaneRef) {
        self.effect(WorkbenchEffect::Navigate(NavigationRequest::Focus(pane)));
    }
    pub fn close(&mut self, pane: PaneRef) {
        self.effect(WorkbenchEffect::Navigate(NavigationRequest::Close(pane)));
    }
}

pub type PaneContext<'a, A> = UiContext<'a, A>;

/// Mutable semantic access available only during the non-rendering logic phase.
pub struct LogicContext<'a, A> {
    pub contexts: &'a mut ContextStore,
    pub settings: &'a mut SettingStore,
    pub selection: &'a mut Selection,
    pub tasks: &'a TaskManager,
    pub task_runtime: &'a TaskRuntime,
    pub task_spawner: &'a TaskRuntime,
    pub notifications: &'a mut NotificationCenter,
    pub diagnostics: &'a mut Diagnostics,
    pub output: &'a mut OutputChannels,
    pub services: &'a ServiceRegistry,
    pub documents: &'a DocumentManager,
    pub events: &'a EventHub,
    pub undo: &'a mut UndoManager<A>,
    pub(crate) pending_commands: &'a mut VecDeque<CommandInvocation>,
    pub(crate) effects: &'a mut VecDeque<WorkbenchEffect>,
}

impl<A> LogicContext<'_, A> {
    pub fn dispatch(&mut self, invocation: CommandInvocation) {
        self.pending_commands.push_back(invocation);
    }
    /// Errors when `args` cannot be serialized; nothing is dispatched in that case.
    ///
    /// # Errors
    /// Returns `serde_json::Error` when `args` cannot be serialized to JSON.
    pub fn invoke<Args: Serialize, Output>(
        &mut self,
        command: Command<Args, Output>,
        args: Args,
    ) -> serde_json::Result<()> {
        self.invoke_from(command, args, CommandSource::Programmatic)
    }
    /// Errors when `args` cannot be serialized; nothing is dispatched in that case.
    ///
    /// # Errors
    /// Returns `serde_json::Error` when `args` cannot be serialized to JSON.
    pub fn invoke_from<Args: Serialize, Output>(
        &mut self,
        command: Command<Args, Output>,
        args: Args,
        source: CommandSource,
    ) -> serde_json::Result<()> {
        self.dispatch(CommandInvocation::new(command, args)?.from_source(source));
        Ok(())
    }
    pub fn effect(&mut self, effect: WorkbenchEffect) {
        self.effects.push_back(effect);
    }
    pub fn select(&mut self, object: ObjectRef) {
        self.effect(WorkbenchEffect::SetSelection(object));
    }
    pub fn clear_selection(&mut self) {
        self.effect(WorkbenchEffect::ClearSelection);
    }
    pub fn open(&mut self, pane: PaneRef) {
        self.effect(WorkbenchEffect::Navigate(NavigationRequest::Open(pane)));
    }
    pub fn focus(&mut self, pane: PaneRef) {
        self.effect(WorkbenchEffect::Navigate(NavigationRequest::Focus(pane)));
    }
    pub fn close(&mut self, pane: PaneRef) {
        self.effect(WorkbenchEffect::Navigate(NavigationRequest::Close(pane)));
    }
}
