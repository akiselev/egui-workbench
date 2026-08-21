use crate::{
    DEFAULT_SHUTDOWN_TIMEOUT, DocumentManager, DocumentState, EventContext, EventHub,
    EventRegistry, LifecycleContext, LifecycleError, ManagedServiceCatalog, ManagedServiceHost,
    ManagedServiceSnapshot, TaskRuntime,
};
use egui_workbench_core::{
    ActionId, CommandContext, CommandExecutionId, CommandInvocation, CommandRegistry,
    CommandSource, ContextStore, Diagnostic, DiagnosticSeverity, Diagnostics, DocumentId,
    Notification, NotificationCenter, OutputChannels, Selection, ServiceRegistry, SettingStore,
    TaskManager, UndoManager, WorkbenchEffect,
};
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
    time::Duration,
};
use thiserror::Error;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum CommandExecutionState {
    Pending,
    Succeeded,
    Failed,
}

#[derive(Clone, Debug, Serialize)]
pub struct CommandExecutionSnapshot {
    pub execution_id: CommandExecutionId,
    pub command: ActionId,
    pub source: CommandSource,
    pub state: CommandExecutionState,
    pub output: Option<Value>,
    pub error: Option<String>,
}

#[derive(Clone, Debug)]
pub struct CommandSucceeded {
    pub execution_id: CommandExecutionId,
    pub command: ActionId,
    pub output: Value,
}

#[derive(Clone, Debug)]
pub struct CommandFailed {
    pub execution_id: CommandExecutionId,
    pub command: ActionId,
    pub error: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum RuntimePhase {
    Bootstrapping,
    StartingServices,
    Running,
    CloseRequested,
    CheckingDocuments,
    StoppingServices,
    StoppingTasks,
    FlushingPersistence,
    Closing,
    Failed,
}

#[derive(Clone, Debug, Serialize)]
pub enum ShutdownBlocker {
    DirtyDocuments(Vec<DocumentId>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShutdownDocumentDecision {
    SaveAll,
    DiscardAll,
    Cancel,
}

#[derive(Clone, Debug, Serialize)]
pub struct ShutdownSnapshot {
    pub phase: RuntimePhase,
    pub blocker: Option<ShutdownBlocker>,
    pub error: Option<String>,
}

#[derive(Clone, Debug)]
pub struct KernelBudgets {
    pub commands_per_tick: usize,
    pub events_per_tick: usize,
}
impl Default for KernelBudgets {
    fn default() -> Self {
        Self {
            commands_per_tick: 256,
            events_per_tick: 256,
        }
    }
}

pub struct RuntimeKernelConfig<A> {
    pub commands: CommandRegistry<A>,
    pub events: EventRegistry<A>,
    pub services: ServiceRegistry,
    pub managed_services: ManagedServiceCatalog,
    pub task_runtime: TaskRuntime,
    pub documents: DocumentManager,
    pub settings: SettingStore,
    pub budgets: KernelBudgets,
}

impl<A> RuntimeKernelConfig<A> {
    #[must_use]
    pub fn new(commands: CommandRegistry<A>, task_runtime: TaskRuntime) -> Self {
        Self {
            commands,
            events: EventRegistry::default(),
            services: ServiceRegistry::default(),
            managed_services: ManagedServiceCatalog::default(),
            task_runtime,
            documents: DocumentManager::default(),
            settings: SettingStore::default(),
            budgets: KernelBudgets::default(),
        }
    }
}

#[derive(Debug, Error)]
pub enum KernelError {
    #[error(transparent)]
    Lifecycle(#[from] LifecycleError),
    #[error("runtime cannot start from phase {0:?}")]
    InvalidStartPhase(RuntimePhase),
}

#[derive(Clone, Debug, Default)]
pub struct TickReport {
    pub commands: usize,
    pub events: usize,
    pub command_budget_exhausted: bool,
    pub event_budget_exhausted: bool,
}

/// UI-agnostic semantic runtime. GUI adapters should render state and enqueue
/// intents; this kernel is the only place command/event handlers are executed.
pub struct RuntimeKernel<A> {
    pub commands: CommandRegistry<A>,
    pub event_handlers: EventRegistry<A>,
    pub events: EventHub,
    pub services: ServiceRegistry,
    pub lifecycle: ManagedServiceHost,
    pub contexts: ContextStore,
    pub settings: SettingStore,
    pub selection: Selection,
    pub tasks: TaskManager,
    pub task_runtime: TaskRuntime,
    pub documents: DocumentManager,
    pub notifications: NotificationCenter,
    pub diagnostics: Diagnostics,
    pub output: OutputChannels,
    pub undo: UndoManager<A>,
    pub pending_commands: VecDeque<CommandInvocation>,
    pub effects: VecDeque<WorkbenchEffect>,
    executions: HashMap<CommandExecutionId, CommandExecutionSnapshot>,
    execution_order: VecDeque<CommandExecutionId>,
    budgets: KernelBudgets,
    shutdown: ShutdownSnapshot,
    shutdown_timeout: Duration,
}

impl<A: 'static> RuntimeKernel<A> {
    /// Construct and fully start a runtime kernel. Headless hosts normally use this.
    ///
    /// # Errors
    ///
    /// Returns an error when managed services cannot be started.
    pub fn new(config: RuntimeKernelConfig<A>) -> Result<Self, KernelError> {
        let mut kernel = Self::bootstrap(config);
        kernel.start()?;
        Ok(kernel)
    }

    /// Construct the runtime-owned services without starting managed services or
    /// sealing the application scope. GUI hosts use this short bootstrap window
    /// to run `Application::initialize_runtime` and register resources created
    /// from the native creation context.
    ///
    /// # Panics
    ///
    /// Panics if a pre-registered built-in service has an unexpected concrete type.
    #[must_use]
    pub fn bootstrap(config: RuntimeKernelConfig<A>) -> Self {
        let events = if config.services.contains::<EventHub>() {
            config
                .services
                .resolve::<EventHub>()
                .expect("registered EventHub type mismatch")
                .as_ref()
                .clone()
        } else {
            let value = EventHub::default();
            config.services.insert(value.clone());
            value
        };
        let task_runtime = if config.services.contains::<TaskRuntime>() {
            config
                .services
                .resolve::<TaskRuntime>()
                .expect("registered TaskRuntime type mismatch")
                .as_ref()
                .clone()
        } else {
            config.services.insert(config.task_runtime.clone());
            config.task_runtime
        };
        let documents = if config.services.contains::<DocumentManager>() {
            config
                .services
                .resolve::<DocumentManager>()
                .expect("registered DocumentManager type mismatch")
                .as_ref()
                .clone()
        } else {
            config.services.insert(config.documents.clone());
            config.documents
        };
        let tasks = task_runtime.manager();
        let lifecycle = ManagedServiceHost::new(config.managed_services);
        Self {
            commands: config.commands,
            event_handlers: config.events,
            events,
            services: config.services,
            lifecycle,
            contexts: ContextStore::default(),
            settings: config.settings,
            selection: Selection::default(),
            tasks,
            task_runtime,
            documents,
            notifications: NotificationCenter::default(),
            diagnostics: Diagnostics::default(),
            output: OutputChannels::new(10_000),
            undo: UndoManager::default(),
            pending_commands: VecDeque::new(),
            effects: VecDeque::new(),
            executions: HashMap::new(),
            execution_order: VecDeque::new(),
            budgets: config.budgets,
            shutdown: ShutdownSnapshot {
                phase: RuntimePhase::Bootstrapping,
                blocker: None,
                error: None,
            },
            shutdown_timeout: DEFAULT_SHUTDOWN_TIMEOUT,
        }
    }

    /// Start managed services in dependency order, then freeze the application
    /// service scope. This is idempotent once the runtime is running.
    ///
    /// # Errors
    ///
    /// Returns an error when called in an invalid phase or a managed service fails.
    pub fn start(&mut self) -> Result<(), KernelError> {
        if self.shutdown.phase == RuntimePhase::Running {
            return Ok(());
        }
        if self.shutdown.phase != RuntimePhase::Bootstrapping {
            return Err(KernelError::InvalidStartPhase(self.shutdown.phase));
        }
        self.shutdown.phase = RuntimePhase::StartingServices;
        let lifecycle_cx = LifecycleContext {
            services: self.services.clone(),
            tasks: self.task_runtime.clone(),
            events: self.events.clone(),
            cancellation: self.task_runtime.root_token(),
        };
        if let Err(error) = self.lifecycle.start_all(&lifecycle_cx) {
            self.shutdown.phase = RuntimePhase::Failed;
            self.shutdown.error = Some(error.to_string());
            return Err(error.into());
        }
        self.services.seal();
        self.shutdown = ShutdownSnapshot {
            phase: RuntimePhase::Running,
            blocker: None,
            error: None,
        };
        Ok(())
    }

    pub fn dispatch(&mut self, invocation: CommandInvocation) -> CommandExecutionId {
        let id = invocation.execution_id.clone();
        self.record_execution(CommandExecutionSnapshot {
            execution_id: id.clone(),
            command: invocation.id.clone(),
            source: invocation.source,
            state: CommandExecutionState::Pending,
            output: None,
            error: None,
        });
        self.pending_commands.push_back(invocation);
        id
    }

    /// Errors when `args` cannot be serialized; nothing is dispatched in that case.
    ///
    /// # Errors
    /// Returns `serde_json::Error` when `args` cannot be serialized to JSON.
    pub fn invoke<Args: serde::Serialize, Output>(
        &mut self,
        command: egui_workbench_core::Command<Args, Output>,
        args: Args,
    ) -> serde_json::Result<CommandExecutionId> {
        Ok(self.dispatch(CommandInvocation::new(command, args)?))
    }

    pub fn publish<E: Clone + Send + Sync + 'static>(&self, event: E) -> u64 {
        self.events.publish(event)
    }
    pub fn effect(&mut self, effect: WorkbenchEffect) {
        self.consume_effect(effect);
    }
    pub fn drain_effects(&mut self) -> impl Iterator<Item = WorkbenchEffect> + '_ {
        self.effects.drain(..)
    }

    #[must_use]
    pub fn execution(&self, id: &CommandExecutionId) -> Option<&CommandExecutionSnapshot> {
        self.executions.get(id)
    }

    #[must_use]
    pub fn executions(&self) -> Vec<CommandExecutionSnapshot> {
        self.execution_order
            .iter()
            .filter_map(|id| self.executions.get(id).cloned())
            .collect()
    }

    #[must_use]
    pub fn services_snapshot(&self) -> Vec<ManagedServiceSnapshot> {
        self.lifecycle.snapshots()
    }
    #[must_use]
    pub fn shutdown(&self) -> &ShutdownSnapshot {
        &self.shutdown
    }
    #[must_use]
    pub fn should_close(&self) -> bool {
        self.shutdown.phase == RuntimePhase::Closing
    }

    pub fn request_shutdown(&mut self) {
        if matches!(self.shutdown.phase, RuntimePhase::Running) {
            self.shutdown.phase = RuntimePhase::CloseRequested;
        }
    }

    pub fn resolve_shutdown_documents(&mut self, decision: ShutdownDocumentDecision) {
        if self.shutdown.phase != RuntimePhase::CheckingDocuments {
            return;
        }
        match decision {
            ShutdownDocumentDecision::Cancel => {
                self.shutdown = ShutdownSnapshot {
                    phase: RuntimePhase::Running,
                    blocker: None,
                    error: None,
                };
            }
            ShutdownDocumentDecision::DiscardAll => {
                let ids: Vec<_> = self
                    .documents
                    .records()
                    .into_iter()
                    .filter(super::document::DocumentRecord::dirty)
                    .map(|r| r.id)
                    .collect();
                for id in ids {
                    let _ = self.documents.request_close(
                        &id,
                        Some(crate::CloseDecision::Discard),
                        &self.task_runtime,
                        &self.events,
                    );
                }
                self.shutdown.blocker = None;
                self.shutdown.phase = RuntimePhase::StoppingServices;
            }
            ShutdownDocumentDecision::SaveAll => {
                let ids: Vec<_> = self
                    .documents
                    .records()
                    .into_iter()
                    .filter(super::document::DocumentRecord::dirty)
                    .map(|r| r.id)
                    .collect();
                let mut failed = Vec::new();
                let mut errors = Vec::new();
                for id in ids {
                    if let Err(error) = self.documents.save(&id, &self.task_runtime, &self.events) {
                        failed.push(id);
                        errors.push(error.to_string());
                    }
                }
                if failed.is_empty() {
                    self.shutdown.blocker = None;
                } else {
                    self.shutdown.blocker = Some(ShutdownBlocker::DirtyDocuments(failed));
                    self.shutdown.error = Some(errors.join("; "));
                }
            }
        }
    }

    pub fn tick(&mut self, app: &mut A) -> TickReport {
        let mut report = TickReport::default();
        report.commands += self.process_commands(app, self.budgets.commands_per_tick);

        let mut contexts = Vec::new();
        report.events += self.event_handlers.drain(
            &self.events,
            app,
            &self.services,
            self.budgets.events_per_tick,
            |cx| contexts.push(cx),
        );
        for cx in contexts {
            self.consume_event_context(cx);
        }

        let remaining = self
            .budgets
            .commands_per_tick
            .saturating_sub(report.commands);
        report.commands += self.process_commands(app, remaining);
        report.command_budget_exhausted = !self.pending_commands.is_empty();
        report.event_budget_exhausted = self.events.queued_len() > 0;
        if report.command_budget_exhausted {
            self.diagnostics.push(Diagnostic::new(
                DiagnosticSeverity::Warning,
                "runtime",
                "command budget exhausted; remaining commands deferred",
            ));
        }
        if report.event_budget_exhausted {
            self.diagnostics.push(Diagnostic::new(
                DiagnosticSeverity::Warning,
                "runtime",
                "event budget exhausted; remaining events deferred",
            ));
        }
        self.documents
            .autosave_due(&self.task_runtime, &self.events);
        self.tasks.prune_finished(256);
        self.drive_shutdown();
        report
    }

    fn process_commands(&mut self, app: &mut A, budget: usize) -> usize {
        let mut processed = 0;
        while processed < budget {
            let Some(invocation) = self.pending_commands.pop_front() else {
                break;
            };
            processed += 1;
            let execution_id = invocation.execution_id.clone();
            let command_id = invocation.id.clone();
            let source = invocation.source;
            if !self.executions.contains_key(&execution_id) {
                self.record_execution(CommandExecutionSnapshot {
                    execution_id: execution_id.clone(),
                    command: command_id.clone(),
                    source,
                    state: CommandExecutionState::Pending,
                    output: None,
                    error: None,
                });
            }
            let mut cx = CommandContext::with_services(self.services.clone());
            match self
                .commands
                .invoke(app, &self.contexts, invocation, &mut cx)
            {
                Ok(output) => {
                    self.executions.insert(
                        execution_id.clone(),
                        CommandExecutionSnapshot {
                            execution_id: execution_id.clone(),
                            command: command_id.clone(),
                            source,
                            state: CommandExecutionState::Succeeded,
                            output: Some(output.clone()),
                            error: None,
                        },
                    );
                    self.events.publish(CommandSucceeded {
                        execution_id,
                        command: command_id,
                        output,
                    });
                }
                Err(error) => {
                    let message = error.to_string();
                    self.executions.insert(
                        execution_id.clone(),
                        CommandExecutionSnapshot {
                            execution_id: execution_id.clone(),
                            command: command_id.clone(),
                            source,
                            state: CommandExecutionState::Failed,
                            output: None,
                            error: Some(message.clone()),
                        },
                    );
                    self.notifications.push(Notification::new(
                        egui_workbench_core::NotificationKind::Error,
                        "Command failed",
                        message.clone(),
                    ));
                    self.events.publish(CommandFailed {
                        execution_id,
                        command: command_id,
                        error: message,
                    });
                }
            }
            self.consume_command_context(cx);
        }
        processed
    }

    fn consume_command_context(&mut self, cx: CommandContext) {
        for notification in cx.notifications {
            self.notifications.push(notification);
        }
        for command in cx.follow_up_commands {
            self.dispatch(command);
        }
        for effect in cx.effects {
            self.consume_effect(effect);
        }
    }

    fn consume_event_context(&mut self, cx: EventContext) {
        for notification in cx.notifications {
            self.notifications.push(notification);
        }
        for command in cx.follow_up_commands {
            self.dispatch(command);
        }
        for effect in cx.effects {
            self.consume_effect(effect);
        }
    }

    fn consume_effect(&mut self, effect: WorkbenchEffect) {
        match effect {
            WorkbenchEffect::SetSelection(object) => self.selection.set(object),
            WorkbenchEffect::ClearSelection => self.selection.clear(),
            WorkbenchEffect::RequestClose => self.request_shutdown(),
            external => self.effects.push_back(external),
        }
    }

    fn drive_shutdown(&mut self) {
        match self.shutdown.phase {
            RuntimePhase::CloseRequested => {
                let dirty: Vec<_> = self
                    .documents
                    .records()
                    .into_iter()
                    .filter(super::document::DocumentRecord::dirty)
                    .map(|record| record.id)
                    .collect();
                if dirty.is_empty() {
                    self.shutdown.phase = RuntimePhase::StoppingServices;
                } else {
                    self.shutdown.phase = RuntimePhase::CheckingDocuments;
                    self.shutdown.blocker = Some(ShutdownBlocker::DirtyDocuments(dirty));
                }
            }
            RuntimePhase::CheckingDocuments => {
                // Save-all is asynchronous. Recompute the blocker from live
                // document state so in-flight saves can resolve an existing
                // close prompt without requiring another click.
                let dirty: Vec<_> = self
                    .documents
                    .records()
                    .into_iter()
                    .filter(super::document::DocumentRecord::dirty)
                    .collect();
                if dirty.is_empty() {
                    self.shutdown.blocker = None;
                    self.shutdown.phase = RuntimePhase::StoppingServices;
                } else if self.shutdown.blocker.is_none() {
                    if dirty
                        .iter()
                        .any(|record| record.state != DocumentState::Saving)
                    {
                        self.shutdown.blocker = Some(ShutdownBlocker::DirtyDocuments(
                            dirty.into_iter().map(|record| record.id).collect(),
                        ));
                    }
                } else {
                    self.shutdown.blocker = Some(ShutdownBlocker::DirtyDocuments(
                        dirty.into_iter().map(|record| record.id).collect(),
                    ));
                }
            }
            RuntimePhase::StoppingServices => {
                // Stop hooks run on the runtime and are polled across ticks; the frame
                // thread never blocks on hook futures.
                let cx = LifecycleContext {
                    services: self.services.clone(),
                    tasks: self.task_runtime.clone(),
                    events: self.events.clone(),
                    cancellation: self.task_runtime.root_token(),
                };
                if !self.lifecycle.stop_begun() {
                    self.lifecycle.begin_stop(&cx);
                }
                if let Some(errors) = self.lifecycle.poll_stop() {
                    if !errors.is_empty() {
                        self.shutdown.error = Some(
                            errors
                                .into_iter()
                                .map(|e| e.to_string())
                                .collect::<Vec<_>>()
                                .join("; "),
                        );
                    }
                    self.shutdown.phase = RuntimePhase::StoppingTasks;
                }
            }
            RuntimePhase::StoppingTasks => {
                if !self.task_runtime.shutdown(self.shutdown_timeout) {
                    self.shutdown.error = Some("background tasks exceeded shutdown timeout".into());
                }
                self.shutdown.phase = RuntimePhase::FlushingPersistence;
            }
            RuntimePhase::FlushingPersistence => self.shutdown.phase = RuntimePhase::Closing,
            _ => {}
        }
    }

    fn record_execution(&mut self, snapshot: CommandExecutionSnapshot) {
        const MAX_EXECUTIONS: usize = 1024;
        let id = snapshot.execution_id.clone();
        if !self.executions.contains_key(&id) {
            self.execution_order.push_back(id.clone());
        }
        self.executions.insert(id, snapshot);
        while self.execution_order.len() > MAX_EXECUTIONS {
            if let Some(oldest) = self.execution_order.pop_front() {
                self.executions.remove(&oldest);
            }
        }
    }
}

pub trait RuntimeCommandContextExt {
    /// Resolve the runtime event hub.
    ///
    /// # Errors
    ///
    /// Returns an error if the service cannot be resolved.
    fn events(&self) -> Result<Arc<EventHub>, egui_workbench_core::ServiceError>;
    /// Resolve the task runtime.
    ///
    /// # Errors
    ///
    /// Returns an error if the service cannot be resolved.
    fn tasks(&self) -> Result<Arc<TaskRuntime>, egui_workbench_core::ServiceError>;
    /// Resolve the document manager.
    ///
    /// # Errors
    ///
    /// Returns an error if the service cannot be resolved.
    fn documents(&self) -> Result<Arc<DocumentManager>, egui_workbench_core::ServiceError>;
}

impl RuntimeCommandContextExt for CommandContext {
    fn events(&self) -> Result<Arc<EventHub>, egui_workbench_core::ServiceError> {
        self.service::<EventHub>()
    }
    fn tasks(&self) -> Result<Arc<TaskRuntime>, egui_workbench_core::ServiceError> {
        self.service::<TaskRuntime>()
    }
    fn documents(&self) -> Result<Arc<DocumentManager>, egui_workbench_core::ServiceError> {
        self.service::<DocumentManager>()
    }
}

#[derive(Clone)]
pub struct RuntimeHandle {
    pub services: ServiceRegistry,
    pub events: EventHub,
    pub tasks: TaskRuntime,
    pub documents: DocumentManager,
}

impl<A> RuntimeKernel<A> {
    #[must_use]
    pub fn handle(&self) -> RuntimeHandle {
        RuntimeHandle {
            services: self.services.clone(),
            events: self.events.clone(),
            tasks: self.task_runtime.clone(),
            documents: self.documents.clone(),
        }
    }
}
