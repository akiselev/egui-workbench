//! An opinionated, batteries-included desktop workbench built on eframe + egui.
//!
//! The default [`Preset::VsCode`] shell includes a command center, activity bar,
//! primary sidebar, `egui_dock` editor area, inspector, bottom panel and status bar.

mod agent;
mod application;
mod builder;
mod builtins;
#[path = "runtime.rs"]
mod host_runtime;
mod pane;
mod shell;

pub use agent::*;
pub use application::*;
pub use builder::*;
pub use builtins::*;
pub use host_runtime::{TaskSpawner, Workbench, WorkbenchError};
pub use pane::*;

pub use eframe;
pub use eframe::CreationContext;
pub use egui;
pub use egui_dock;
pub use egui_phosphor::regular as icons;
pub use egui_workbench_core as core;
pub use egui_workbench_runtime as runtime;
pub use egui_workbench_ui as ui;

#[cfg(feature = "plots")]
pub use egui_plot;
#[cfg(feature = "data-grid")]
pub use egui_table;

pub mod prelude {
    pub use crate::egui;
    pub use crate::{
        ActivityRegistration, AgentInspector, AgentSnapshot, Application, BottomPanel,
        CommandContribution, CommandRegistration, ContextMenuDefinition, ContextMenuRegistration,
        DocumentView, EventRegistration, Feature, Inspector, LogicContext, MenuDefinition,
        MenuRegistration, Pane, PaneContext, PaneRegistration, PanelRegistration, Preset, Sidebar,
        StatusSide, TaskSpawner, TaskView, ToolbarDefinition, ToolbarRegistration, UiContext,
        Workbench, WorkbenchBuilder, icons,
    };
    pub use egui_workbench_core::prelude::*;
    pub use egui_workbench_core::{builtin as context, keys};
    pub use egui_workbench_runtime::prelude::*;
    pub use egui_workbench_ui::prelude::*;
}
