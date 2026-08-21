//! Convenience facade for egui-workbench.

pub use egui_workbench_core as core;
pub use egui_workbench_eframe as eframe;
pub use egui_workbench_runtime as runtime;
pub use egui_workbench_testing as testing;
pub use egui_workbench_ui as ui;

pub use egui_workbench_eframe::*;
pub use egui_workbench_runtime::{DocumentManager, EventHub, RuntimeKernel, TaskRuntime};

pub mod prelude {
    pub use egui_workbench_eframe::prelude::*;
    pub use egui_workbench_runtime::prelude::*;
}
