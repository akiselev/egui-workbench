//! UI-agnostic primitives used by `egui-workbench`.
//!
//! The crate follows one rule: retain application semantics, not widgets. Actions,
//! settings, tasks, selection, navigation, state machines and services live here;
//! rendering stays immediate-mode in the UI crates.

mod action;
mod context;
mod diagnostics;
mod effect;
mod history;
mod ids;
mod keymap;
mod navigation;
mod notification;
mod output;
mod selection;
mod service;
mod setting;
mod state;
mod task;

pub use action::*;
pub use context::*;
pub use diagnostics::*;
pub use effect::*;
pub use history::*;
pub use ids::*;
pub use keymap::*;
pub use navigation::*;
pub use notification::*;
pub use output::*;
pub use selection::*;
pub use service::*;
pub use setting::*;
pub use state::*;
pub use task::*;

pub mod prelude {
    pub use crate::{
        Action, ActionContext, ActionId, ActionInvocation, ActionMetadata, ActionRegistry, Command,
        CommandContext, CommandExecutionId, CommandInvocation, CommandMetadata, CommandRegistry,
        CommandSource, ContextExpr, ContextKey, ContextStore, DataState, Diagnostic,
        DiagnosticSeverity, Diagnostics, DocumentId, FnUndoCommand, Fresh, KeyBinding,
        KeyModifiers, KeySequence, KeyStroke, Keymap, Lens, NavigationHistory, NavigationRequest,
        Notification, NotificationCenter, NotificationKind, ObjectRef, OutputChannels, PaneRef,
        Property, Selection, ServiceDescriptor, ServiceError, ServiceRegistry, ServiceScope,
        Setting, SettingDescriptor, SettingScope, SettingStore, StateMachine, TaskKind,
        TaskManager, TaskReporter, TaskScope, TaskSnapshot, TaskState, UndoManager, UndoScope,
        UndoStack, WorkbenchEffect, WorkspaceId,
    };
}
