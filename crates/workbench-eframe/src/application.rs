use crate::{LogicContext, WorkbenchBuilder};
use egui_workbench_core::ServiceRegistry;
use egui_workbench_runtime::RuntimeHandle;

/// Domain application hosted by the framework-owned eframe shell.
pub trait Application: Sized + 'static {
    fn new(cc: &eframe::CreationContext<'_>) -> Self;
    fn configure(workbench: &mut WorkbenchBuilder<Self>);

    /// 0.2-compatible initialization hook.
    fn initialize(&mut self, _services: &ServiceRegistry) {}

    /// Called after built-in runtime services (events/tasks/documents) are
    /// registered but before managed services start. The application service
    /// scope remains writable during this bootstrap hook, preserving 0.2 service
    /// registration semantics; it is sealed immediately before the first frame.
    fn initialize_runtime(&mut self, runtime: &RuntimeHandle) {
        self.initialize(&runtime.services);
    }

    /// Non-rendering domain logic. All command/event delivery also happens in
    /// `eframe::App::logic`, never from rendered pane callbacks.
    fn logic(&mut self, _cx: &mut LogicContext<'_, Self>) {}

    /// Persist domain-specific state. Workbench shell state is persisted automatically.
    fn save(&mut self, _storage: &mut dyn eframe::Storage) {}

    /// Last synchronous notification after the structured runtime shutdown
    /// protocol has stopped managed services and background tasks.
    fn shutdown_complete(&mut self) {}
}
