//! UI-agnostic execution kernel for egui-workbench.
//!
//! The runtime owns command/event delivery, structured background work, service
//! lifecycle, documents, shutdown coordination and scoped undo. eframe is only
//! one adapter; headless tests drive the exact same kernel.

mod document;
mod event;
mod kernel;
mod lifecycle;
mod persistence;
mod task;

pub use document::*;
pub use event::*;
pub use kernel::*;
pub use lifecycle::*;
pub use persistence::*;
pub use task::*;

pub mod prelude {
    pub use crate::{
        AutosavePolicy, CloseDecision, CloseDisposition, ConflictResolution, DocumentCodec,
        DocumentKind, DocumentManager, DocumentRecord, DocumentState, DocumentUri, EventContext,
        EventHub, EventRegistry, FilePersistenceBackend, FileResourceProvider, JsonDocumentCodec,
        KernelBudgets, ManagedServiceCatalog, ManagedServiceHost, MemoryPersistenceBackend,
        MemoryResourceProvider, MigrationRegistry, PersistenceBackend, PersistenceError,
        RepaintSignal, RestartPolicy, RuntimeCommandContextExt, RuntimeHandle, RuntimeKernel,
        RuntimeKernelConfig, RuntimePhase, ShutdownDocumentDecision, TaskContext, TaskHandle,
        TaskRuntime, TaskSpec, VersionedStore, WorkerContext,
    };
}
