use egui_workbench_core::{
    ContextStore, ObjectRef, PaneKind, PaneRef, ServiceDescriptor, TaskSnapshot,
};
use egui_workbench_runtime::{
    CommandExecutionSnapshot, DocumentRecord, ManagedServiceSnapshot, RuntimePhase,
};
use serde::Serialize;
use std::sync::{Arc, RwLock};

#[derive(Clone, Debug, Serialize)]
// These booleans expose independent command properties to automation clients.
#[allow(clippy::struct_excessive_bools)]
pub struct AgentActionInfo {
    pub id: String,
    pub title: String,
    pub description: String,
    pub category: String,
    pub enabled: bool,
    pub visible: bool,
    pub dangerous: bool,
    pub takes_arguments: bool,
    pub argument_type: String,
    pub output_type: String,
    pub shortcuts: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct AgentPaneKindInfo {
    pub kind: PaneKind,
    pub title: String,
    pub singleton: bool,
}
#[derive(Clone, Debug, Serialize)]
pub struct AgentPaneInfo {
    pub reference: PaneRef,
    pub title: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct AgentSnapshot {
    pub actions: Vec<AgentActionInfo>,
    pub pane_kinds: Vec<AgentPaneKindInfo>,
    pub panes: Vec<AgentPaneInfo>,
    pub selection: Option<ObjectRef>,
    pub tasks: Vec<TaskSnapshot>,
    pub services: Vec<ServiceDescriptor>,
    pub managed_services: Vec<ManagedServiceSnapshot>,
    pub documents: Vec<DocumentRecord>,
    pub event_types: Vec<String>,
    pub command_executions: Vec<CommandExecutionSnapshot>,
    pub runtime_phase: RuntimePhase,
    pub context: Vec<(String, serde_json::Value)>,
}

impl Default for AgentSnapshot {
    fn default() -> Self {
        Self {
            actions: Vec::new(),
            pane_kinds: Vec::new(),
            panes: Vec::new(),
            selection: None,
            tasks: Vec::new(),
            services: Vec::new(),
            managed_services: Vec::new(),
            documents: Vec::new(),
            event_types: Vec::new(),
            command_executions: Vec::new(),
            runtime_phase: RuntimePhase::Bootstrapping,
            context: Vec::new(),
        }
    }
}

impl AgentSnapshot {
    pub(crate) fn context_values(contexts: &ContextStore) -> Vec<(String, serde_json::Value)> {
        contexts
            .iter()
            .map(|(key, value)| (key.to_owned(), value.clone()))
            .collect()
    }
}

/// Live semantic inspection service published by the Workbench runtime.
#[derive(Clone, Default)]
pub struct AgentInspector {
    snapshot: Arc<RwLock<AgentSnapshot>>,
}
impl AgentInspector {
    #[must_use]
    pub fn snapshot(&self) -> AgentSnapshot {
        match self.snapshot.read() {
            Ok(snapshot) => snapshot.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        }
    }
    pub(crate) fn publish(&self, snapshot: AgentSnapshot) {
        match self.snapshot.write() {
            Ok(mut current) => *current = snapshot,
            Err(poisoned) => *poisoned.into_inner() = snapshot,
        }
    }
}
