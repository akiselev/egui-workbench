//! Headless semantic harness for egui-workbench.
//!
//! It intentionally has no egui/eframe dependency. Tests and agents can execute
//! the same commands, event handlers, tasks, documents and shutdown state machine
//! as a desktop host without opening a window.

use egui_workbench_core::{
    Command, CommandContext, CommandExecutionId, CommandInvocation, CommandMetadata,
    CommandRegistry, ServiceRegistry, SettingStore,
};
#[cfg(test)]
use egui_workbench_runtime::EventHub;
use egui_workbench_runtime::{
    CommandExecutionSnapshot, CommandExecutionState, DocumentCodec, DocumentManager, EventRegistry,
    ManagedServiceCatalog, ManagedServiceRegistration, NoopRepaintSignal, ResourceProvider,
    RuntimeKernel, RuntimeKernelConfig, ShutdownDocumentDecision, TaskRuntime,
};
use serde::{Serialize, de::DeserializeOwned};
use std::{sync::Arc, time::Duration};

pub struct HarnessBuilder<A> {
    commands: CommandRegistry<A>,
    events: EventRegistry<A>,
    services: ServiceRegistry,
    managed: ManagedServiceCatalog,
    documents: DocumentManager,
    settings: SettingStore,
}

impl<A: 'static> Default for HarnessBuilder<A> {
    fn default() -> Self {
        Self {
            commands: CommandRegistry::default(),
            events: EventRegistry::default(),
            services: ServiceRegistry::default(),
            managed: ManagedServiceCatalog::default(),
            documents: DocumentManager::default(),
            settings: SettingStore::default(),
        }
    }
}

impl<A: 'static> HarnessBuilder<A> {
    pub fn command<Args, Output, F>(
        &mut self,
        command: Command<Args, Output>,
        metadata: CommandMetadata,
        handler: F,
    ) where
        Args: DeserializeOwned + 'static,
        Output: Serialize + 'static,
        F: Fn(&mut A, Args, &mut CommandContext) -> Result<Output, String> + Send + Sync + 'static,
    {
        self.commands.register(command, metadata, handler);
    }

    pub fn on<E, F>(&mut self, handler: F)
    where
        E: Clone + Send + Sync + 'static,
        F: Fn(&mut A, &E, &mut egui_workbench_runtime::EventContext) + Send + Sync + 'static,
    {
        self.events.register(handler);
    }

    pub fn service<T: Send + Sync + 'static>(&mut self, service: T) -> Arc<T> {
        self.services.insert(service)
    }

    pub fn service_factory<T, F>(&mut self, factory: F)
    where
        T: Send + Sync + 'static,
        F: Fn(&ServiceRegistry) -> Result<T, egui_workbench_core::ServiceError>
            + Send
            + Sync
            + 'static,
    {
        self.services.insert_factory(factory);
    }

    pub fn managed_service<T: Send + Sync + 'static>(
        &mut self,
        service: T,
    ) -> ManagedServiceRegistration<'_, T> {
        let service = self.services.insert(service);
        self.managed.register(service)
    }

    pub fn resource_provider<P: ResourceProvider>(&mut self, provider: P) {
        self.documents.register_provider(provider);
    }
    pub fn document_codec<C, I, S>(&mut self, codec: C, extensions: I)
    where
        C: DocumentCodec,
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.documents.register_codec(codec, extensions);
    }

    #[must_use]
    pub fn documents(&self) -> &DocumentManager {
        &self.documents
    }
    pub fn settings_mut(&mut self) -> &mut SettingStore {
        &mut self.settings
    }

    /// Build a headless runtime harness.
    ///
    /// # Panics
    ///
    /// Panics if the Tokio runtime or workbench kernel cannot be initialized.
    pub fn build(self, app: A) -> HeadlessHarness<A> {
        let task_runtime = TaskRuntime::new(Arc::new(NoopRepaintSignal), 2)
            .expect("headless Tokio runtime creation failed");
        let mut config = RuntimeKernelConfig::new(self.commands, task_runtime);
        config.events = self.events;
        config.services = self.services;
        config.managed_services = self.managed;
        config.documents = self.documents;
        config.settings = self.settings;
        let kernel = RuntimeKernel::new(config).expect("headless runtime bootstrap failed");
        HeadlessHarness { app, kernel }
    }
}

pub struct HeadlessHarness<A> {
    app: A,
    kernel: RuntimeKernel<A>,
}

impl<A: 'static> HeadlessHarness<A> {
    #[must_use]
    pub fn app(&self) -> &A {
        &self.app
    }
    pub fn app_mut(&mut self) -> &mut A {
        &mut self.app
    }
    #[must_use]
    pub fn runtime(&self) -> &RuntimeKernel<A> {
        &self.kernel
    }
    pub fn runtime_mut(&mut self) -> &mut RuntimeKernel<A> {
        &mut self.kernel
    }

    pub fn dispatch(&mut self, invocation: CommandInvocation) -> CommandExecutionId {
        self.kernel.dispatch(invocation)
    }

    /// Errors when `args` cannot be serialized; nothing is dispatched in that case.
    ///
    /// # Errors
    /// Returns `serde_json::Error` when `args` cannot be serialized to JSON.
    pub fn invoke<Args: Serialize, Output>(
        &mut self,
        command: Command<Args, Output>,
        args: Args,
    ) -> serde_json::Result<CommandExecutionId> {
        self.kernel.invoke(command, args)
    }

    pub fn publish<E: Clone + Send + Sync + 'static>(&self, event: E) -> u64 {
        self.kernel.publish(event)
    }

    pub fn tick(&mut self) -> egui_workbench_runtime::TickReport {
        self.kernel.tick(&mut self.app)
    }

    #[must_use]
    pub fn execution(&self, id: &CommandExecutionId) -> Option<&CommandExecutionSnapshot> {
        self.kernel.execution(id)
    }

    pub fn drain_effects(&mut self) -> Vec<egui_workbench_core::WorkbenchEffect> {
        self.kernel.drain_effects().collect()
    }

    /// Tick the exact runtime kernel while waiting for a semantic condition. This
    /// is intentionally wall-clock based only for external async completion; it
    /// never changes command/event ordering within a tick.
    pub fn wait_until<F>(&mut self, timeout: Duration, mut predicate: F) -> bool
    where
        F: FnMut(&A, &RuntimeKernel<A>) -> bool,
    {
        let start = std::time::Instant::now();
        loop {
            if predicate(&self.app, &self.kernel) {
                return true;
            }
            if start.elapsed() >= timeout {
                return false;
            }
            self.tick();
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    pub fn wait_for_execution(
        &mut self,
        id: &CommandExecutionId,
        timeout: Duration,
    ) -> Option<CommandExecutionSnapshot> {
        let completed = self.wait_until(timeout, |_, kernel| {
            kernel
                .execution(id)
                .is_some_and(|execution| execution.state != CommandExecutionState::Pending)
        });
        completed
            .then(|| self.kernel.execution(id).cloned())
            .flatten()
    }

    /// Drive queued semantic work until commands/events are idle or `max_ticks`
    /// is reached. Async tasks can publish later; tests can call this again after
    /// waiting on a task result or condition.
    pub fn run_until_idle(&mut self, max_ticks: usize) -> usize {
        let mut ticks = 0;
        while ticks < max_ticks {
            ticks += 1;
            let report = self.tick();
            if !report.command_budget_exhausted
                && !report.event_budget_exhausted
                && self.kernel.pending_commands.is_empty()
                && self.kernel.events.queued_len() == 0
            {
                break;
            }
        }
        ticks
    }

    pub fn request_shutdown(&mut self) {
        self.kernel.request_shutdown();
    }
    pub fn resolve_shutdown_documents(&mut self, decision: ShutdownDocumentDecision) {
        self.kernel.resolve_shutdown_documents(decision);
    }

    pub fn shutdown(&mut self) {
        let _ = self.shutdown_with_timeout(Duration::from_secs(2));
    }

    pub fn shutdown_with_timeout(&mut self, timeout: Duration) -> bool {
        self.kernel.request_shutdown();
        self.wait_until(timeout, |_, kernel| kernel.should_close())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_workbench_core::WorkbenchEffect;

    const ADD: Command<u32, u32> = Command::new("counter.add");
    #[derive(Clone)]
    struct Added(u32);

    #[test]
    fn commands_and_events_share_the_same_headless_kernel() {
        let mut builder = HarnessBuilder::<u32>::default();
        builder.command(ADD, CommandMetadata::new("Add"), |state, amount, cx| {
            *state += amount;
            cx.service::<EventHub>().unwrap().publish(Added(amount));
            Ok(*state)
        });
        builder.on::<Added, _>(|state, event, cx| {
            *state += event.0;
            cx.effect(WorkbenchEffect::ToggleBottomPanel);
        });
        let mut harness = builder.build(1);
        let execution = harness.invoke(ADD, 2).unwrap();
        harness.run_until_idle(8);
        assert_eq!(*harness.app(), 5);
        assert_eq!(
            harness.runtime().execution(&execution).unwrap().output,
            Some(serde_json::json!(3))
        );
        assert_eq!(harness.runtime_mut().drain_effects().count(), 1);
    }
}
