use crate::{
    Application, Feature, StatusSide, UiContext,
    builder::{CommandContribution, PaneDefinition},
    builtins,
    host_runtime::WorkbenchHost,
    icons,
};
use eframe::egui::{
    self, Align, Align2, Color32, Id, Layout, RichText, ScrollArea, Stroke, Ui, Vec2, WidgetText,
};
use egui_dock::{DockArea, Style, TabViewer, tab_viewer::OnCloseResponse};
use egui_workbench_core::{
    ActionInvocation, ActionSource, DiagnosticSeverity, DocumentId, NavigationRequest,
    NotificationKind, PaneRef, TaskState,
};
use egui_workbench_ui::{EmptyState, PropertyGrid, QuickPick, QuickPickItem, Theme};
use std::{
    collections::{HashMap, VecDeque},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

impl<A: Application> WorkbenchHost<A> {
    pub(crate) fn render_shell(&mut self, ui: &mut Ui) {
        let theme = self.blueprint.themes.active().clone();
        let features = self.blueprint.features.clone();

        if features.contains(&Feature::TitleBar) {
            self.render_title_bar(ui, &theme);
        }
        if features.contains(&Feature::MenuBar) && !self.blueprint.menus.is_empty() {
            self.render_menu_bar(ui, &theme);
        }
        if features.contains(&Feature::Toolbar) && !self.blueprint.toolbars.is_empty() {
            self.render_toolbar(ui, &theme);
        }
        if features.contains(&Feature::StatusBar) {
            self.render_status_bar(ui, &theme);
        }
        if features.contains(&Feature::BottomPanel) && self.runtime.bottom_panel_visible {
            self.render_bottom_panel(ui, &theme);
        }
        if features.contains(&Feature::ActivityBar) {
            self.render_activity_bar(ui, &theme);
        }
        if features.contains(&Feature::PrimarySidebar) && self.runtime.primary_sidebar_visible {
            self.render_primary_sidebar(ui, &theme);
        }
        if features.contains(&Feature::SecondarySidebar) && self.runtime.secondary_sidebar_visible {
            self.render_secondary_sidebar(ui, &theme);
        }

        self.render_editor(ui, &theme);
        self.render_overlays(ui, &theme);
        self.render_toasts(ui, &theme);
        self.render_document_close_guard(ui.ctx());
    }

    fn render_title_bar(&mut self, ui: &mut Ui, theme: &Theme) {
        egui::Panel::top("workbench.title_bar")
            .exact_size(theme.metrics.title_bar_height)
            .frame(
                egui::Frame::default()
                    .fill(theme.tokens.surface)
                    .inner_margin(egui::Margin::symmetric(8, 4)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if self.blueprint.features.contains(&Feature::Navigation) {
                        let back = ui.add_enabled(
                            self.runtime.navigation_history.can_back(),
                            egui::Button::new(icons::ARROW_LEFT).frame(false),
                        );
                        if back.clicked() {
                            self.queue_unit(builtins::NAV_BACK, ActionSource::Button);
                        }
                        let forward = ui.add_enabled(
                            self.runtime.navigation_history.can_forward(),
                            egui::Button::new(icons::ARROW_RIGHT).frame(false),
                        );
                        if forward.clicked() {
                            self.queue_unit(builtins::NAV_FORWARD, ActionSource::Button);
                        }
                    }

                    ui.label(RichText::new(&self.title).strong());
                    ui.add_space(8.0);

                    let width = (ui.available_width() * 0.48).clamp(220.0, 560.0);
                    let command = ui.add_sized(
                        [width, theme.metrics.row_height],
                        egui::Button::new(
                            RichText::new(format!(
                                "{}  Search or run a command…",
                                icons::MAGNIFYING_GLASS
                            ))
                            .color(theme.tokens.text_muted),
                        ),
                    );
                    if command.clicked()
                        && self.blueprint.features.contains(&Feature::CommandPalette)
                    {
                        self.queue_unit(builtins::COMMAND_PALETTE, ActionSource::Button);
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if self.blueprint.features.contains(&Feature::Settings) {
                            if ui.button(icons::GEAR).on_hover_text("Settings").clicked() {
                                self.queue_unit(builtins::SETTINGS, ActionSource::Button);
                            }
                        }
                        if self.blueprint.features.contains(&Feature::Layouts) {
                            if ui
                                .button(icons::LAYOUT)
                                .on_hover_text("Manage layouts")
                                .clicked()
                            {
                                self.queue_unit(builtins::LAYOUTS, ActionSource::Button);
                            }
                        }
                        if self.blueprint.features.contains(&Feature::ThemePicker) {
                            if ui
                                .button(icons::CIRCLE_HALF)
                                .on_hover_text("Select theme")
                                .clicked()
                            {
                                self.queue_unit(builtins::THEME_PICKER, ActionSource::Button);
                            }
                        }
                        if self.blueprint.features.contains(&Feature::Tasks) {
                            let running = self.runtime.tasks.running_count();
                            if running > 0 {
                                ui.label(
                                    RichText::new(format!("{} {running}", icons::SPINNER_GAP))
                                        .color(theme.tokens.info),
                                );
                            }
                        }
                        let notifications = self.runtime.notifications.unread_count();
                        if notifications > 0 {
                            let color = if self
                                .runtime
                                .notifications
                                .active()
                                .any(|n| n.kind == NotificationKind::Error)
                            {
                                theme.tokens.danger
                            } else {
                                theme.tokens.warning
                            };
                            ui.label(
                                RichText::new(format!("{} {notifications}", icons::BELL))
                                    .color(color),
                            );
                        }
                    });
                });
            });
    }

    fn render_menu_bar(&mut self, ui: &mut Ui, theme: &Theme) {
        let mut menus = self.blueprint.menus.clone();
        menus.sort_by(|a, b| b.priority.cmp(&a.priority));
        egui::Panel::top("workbench.menu_bar")
            .frame(
                egui::Frame::default()
                    .fill(theme.tokens.surface)
                    .inner_margin(egui::Margin::symmetric(8, 2)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    for menu in menus {
                        ui.menu_button(menu.title, |ui| {
                            for item in menu.items {
                                match item {
                                    CommandContribution::Separator => {
                                        ui.separator();
                                    }
                                    CommandContribution::Command { id, arguments } => {
                                        let Some(descriptor) =
                                            self.blueprint.actions.descriptor(&id)
                                        else {
                                            continue;
                                        };
                                        if !self
                                            .blueprint
                                            .actions
                                            .is_visible(&id, &self.runtime.contexts)
                                        {
                                            continue;
                                        }
                                        let enabled = self
                                            .blueprint
                                            .actions
                                            .is_enabled(&id, &self.runtime.contexts);
                                        let mut button =
                                            egui::Button::new(&descriptor.metadata.title);
                                        if let Some(shortcut) = self
                                            .blueprint
                                            .keymap
                                            .iter()
                                            .find(|binding| binding.action == id)
                                        {
                                            button =
                                                button.shortcut_text(shortcut.sequence.to_string());
                                        }
                                        if ui.add_enabled(enabled, button).clicked() {
                                            self.queue_action(
                                                ActionInvocation::raw(id, arguments)
                                                    .from_source(ActionSource::Menu),
                                            );
                                            ui.close();
                                        }
                                    }
                                }
                            }
                        });
                    }
                });
            });
    }

    fn render_toolbar(&mut self, ui: &mut Ui, theme: &Theme) {
        let mut toolbars = self.blueprint.toolbars.clone();
        toolbars.sort_by(|a, b| b.priority.cmp(&a.priority));
        egui::Panel::top("workbench.toolbar")
            .frame(
                egui::Frame::default()
                    .fill(theme.tokens.surface_raised)
                    .inner_margin(egui::Margin::symmetric(8, 3)),
            )
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for toolbar in toolbars {
                        for item in toolbar.items {
                            match item {
                                CommandContribution::Separator => {
                                    ui.separator();
                                }
                                CommandContribution::Command { id, arguments } => {
                                    let Some(descriptor) = self.blueprint.actions.descriptor(&id)
                                    else {
                                        continue;
                                    };
                                    if !self
                                        .blueprint
                                        .actions
                                        .is_visible(&id, &self.runtime.contexts)
                                    {
                                        continue;
                                    }
                                    let enabled = self
                                        .blueprint
                                        .actions
                                        .is_enabled(&id, &self.runtime.contexts);
                                    let label = descriptor
                                        .metadata
                                        .icon
                                        .as_deref()
                                        .filter(|value| !value.is_empty())
                                        .map_or_else(
                                            || descriptor.metadata.title.clone(),
                                            |icon| icon.to_owned(),
                                        );
                                    if ui
                                        .add_enabled(enabled, egui::Button::new(label).frame(false))
                                        .on_hover_text(&descriptor.metadata.title)
                                        .clicked()
                                    {
                                        self.queue_action(
                                            ActionInvocation::raw(id, arguments)
                                                .from_source(ActionSource::Button),
                                        );
                                    }
                                }
                            }
                        }
                    }
                });
            });
    }

    fn render_activity_bar(&mut self, ui: &mut Ui, theme: &Theme) {
        egui::Panel::left("workbench.activity_bar")
            .exact_size(theme.metrics.activity_bar_width)
            .resizable(false)
            .frame(
                egui::Frame::default()
                    .fill(theme.tokens.surface)
                    .inner_margin(egui::Margin::symmetric(4, 6)),
            )
            .show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    let activities: Vec<_> = self
                        .blueprint
                        .activities
                        .iter()
                        .map(|a| (a.id.clone(), a.title.clone(), a.icon.clone()))
                        .collect();
                    for (id, title, icon) in activities {
                        let selected = self.runtime.active_activity.as_ref() == Some(&id);
                        let response = ui
                            .add_sized(
                                [theme.metrics.activity_bar_width - 8.0, 38.0],
                                egui::Button::new(RichText::new(icon).size(18.0))
                                    .selected(selected)
                                    .frame(false),
                            )
                            .on_hover_text(title);
                        if response.clicked() {
                            self.queue_action(
                                ActionInvocation::new(builtins::SELECT_ACTIVITY, id.to_string())
                                    .from_source(ActionSource::Button),
                            );
                            self.runtime.primary_sidebar_visible = true;
                        }
                    }
                });
            });
    }

    fn render_primary_sidebar(&mut self, ui: &mut Ui, theme: &Theme) {
        let width = 260.0 * theme.metrics.density;
        egui::Panel::left("workbench.primary_sidebar")
            .default_size(width)
            .min_size(180.0)
            .max_size(520.0)
            .resizable(true)
            .frame(
                egui::Frame::default()
                    .fill(theme.tokens.sidebar)
                    .inner_margin(egui::Margin::symmetric(8, 8)),
            )
            .show(ui, |ui| {
                let Some(active) = self.runtime.active_activity.clone() else {
                    EmptyState::new(
                        "No activity",
                        "Register an activity to populate this sidebar.",
                    )
                    .show(ui);
                    return;
                };
                let Some(index) = self
                    .blueprint
                    .activities
                    .iter()
                    .position(|activity| activity.id == active)
                else {
                    EmptyState::new(
                        "Unknown activity",
                        "The active activity is no longer registered.",
                    )
                    .show(ui);
                    return;
                };

                let title = self.blueprint.activities[index].title.clone();
                ui.horizontal(|ui| {
                    ui.label(RichText::new(title).strong());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .small_button(icons::X)
                            .on_hover_text("Hide primary sidebar")
                            .clicked()
                        {
                            self.queue_unit(builtins::TOGGLE_PRIMARY_SIDEBAR, ActionSource::Button);
                        }
                    });
                });
                ui.separator();

                let activity = &mut self.blueprint.activities[index];
                let app = &self.app;
                let kernel = &mut self.runtime.kernel;
                let mut cx = UiContext {
                    actions: &self.blueprint.actions,
                    keymap: &self.blueprint.keymap,
                    contexts: &kernel.contexts,
                    settings: &kernel.settings,
                    selection: &kernel.selection,
                    tasks: crate::TaskView::new(&kernel.tasks),
                    notifications: &kernel.notifications,
                    diagnostics: &kernel.diagnostics,
                    output: &kernel.output,
                    services: &kernel.services,
                    documents: crate::DocumentView::new(&kernel.documents),
                    undo: &kernel.undo,
                    context_menus: &self.blueprint.context_menus,
                    theme,
                    pending_commands: &mut kernel.pending_commands,
                    effects: &mut kernel.effects,
                };
                activity.sidebar.ui(app, ui, &mut cx);
            });
    }

    fn render_secondary_sidebar(&mut self, ui: &mut Ui, theme: &Theme) {
        egui::Panel::right("workbench.secondary_sidebar")
            .default_size(300.0 * theme.metrics.density)
            .min_size(200.0)
            .max_size(560.0)
            .resizable(true)
            .frame(
                egui::Frame::default()
                    .fill(theme.tokens.sidebar)
                    .inner_margin(egui::Margin::symmetric(8, 8)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("INSPECTOR").small().strong());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .small_button(icons::X)
                            .on_hover_text("Hide inspector")
                            .clicked()
                        {
                            self.queue_unit(
                                builtins::TOGGLE_SECONDARY_SIDEBAR,
                                ActionSource::Button,
                            );
                        }
                    });
                });
                ui.separator();

                if let Some(inspector) = &mut self.blueprint.inspector {
                    let app = &self.app;
                    let kernel = &mut self.runtime.kernel;
                    let mut cx = UiContext {
                        actions: &self.blueprint.actions,
                        keymap: &self.blueprint.keymap,
                        contexts: &kernel.contexts,
                        settings: &kernel.settings,
                        selection: &kernel.selection,
                        tasks: crate::TaskView::new(&kernel.tasks),
                        notifications: &kernel.notifications,
                        diagnostics: &kernel.diagnostics,
                        output: &kernel.output,
                        services: &kernel.services,
                        documents: crate::DocumentView::new(&kernel.documents),
                        undo: &kernel.undo,
                        context_menus: &self.blueprint.context_menus,
                        theme,
                        pending_commands: &mut kernel.pending_commands,
                        effects: &mut kernel.effects,
                    };
                    inspector.ui(app, ui, &mut cx);
                } else if let Some(selection) = self.runtime.selection.primary() {
                    PropertyGrid::new("workbench.default_inspector").show(ui, |grid| {
                        grid.row("Kind", &selection.kind);
                        grid.row("ID", &selection.id);
                        grid.row("Label", selection.label.as_deref().unwrap_or("—"));
                    });
                } else {
                    EmptyState::new(
                        "Nothing selected",
                        "Select an object to inspect its properties.",
                    )
                    .icon(icons::DIAMOND)
                    .show(ui);
                }
            });
    }

    fn render_bottom_panel(&mut self, ui: &mut Ui, theme: &Theme) {
        egui::Panel::bottom("workbench.bottom_panel")
            .default_size(220.0)
            .min_size(100.0)
            .max_size(520.0)
            .resizable(true)
            .frame(
                egui::Frame::default()
                    .fill(theme.tokens.panel)
                    .inner_margin(egui::Margin::symmetric(8, 6)),
            )
            .show(ui, |ui| {
                let mut tabs: Vec<(String, String)> = Vec::new();
                if self.blueprint.features.contains(&Feature::Tasks) {
                    tabs.push(("tasks".into(), "Tasks".into()));
                }
                if self.blueprint.features.contains(&Feature::Notifications) {
                    tabs.push(("notifications".into(), "Notifications".into()));
                }
                if self.blueprint.features.contains(&Feature::Diagnostics) {
                    tabs.push(("problems".into(), "Problems".into()));
                }
                if self.blueprint.features.contains(&Feature::Output) {
                    tabs.push(("output".into(), "Output".into()));
                }
                tabs.extend(
                    self.blueprint
                        .custom_panels
                        .iter()
                        .map(|p| (p.id.clone(), format!("{} {}", p.icon, p.title))),
                );

                ui.horizontal(|ui| {
                    for (id, title) in &tabs {
                        if ui
                            .selectable_label(self.runtime.active_bottom_tab == *id, title)
                            .clicked()
                        {
                            self.runtime.active_bottom_tab = id.clone();
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .small_button(icons::X)
                            .on_hover_text("Hide panel")
                            .clicked()
                        {
                            self.queue_unit(builtins::TOGGLE_PANEL, ActionSource::Button);
                        }
                    });
                });
                ui.separator();

                match self.runtime.active_bottom_tab.as_str() {
                    "tasks" => self.render_tasks(ui, theme),
                    "notifications" => self.render_notifications(ui, theme),
                    "problems" => self.render_diagnostics(ui, theme),
                    "output" => self.render_output(ui, theme),
                    other => {
                        if let Some(index) = self
                            .blueprint
                            .custom_panels
                            .iter()
                            .position(|panel| panel.id == other)
                        {
                            let panel = &mut self.blueprint.custom_panels[index];
                            let app = &self.app;
                            let kernel = &mut self.runtime.kernel;
                            let mut cx = UiContext {
                                actions: &self.blueprint.actions,
                                keymap: &self.blueprint.keymap,
                                contexts: &kernel.contexts,
                                settings: &kernel.settings,
                                selection: &kernel.selection,
                                tasks: crate::TaskView::new(&kernel.tasks),
                                notifications: &kernel.notifications,
                                diagnostics: &kernel.diagnostics,
                                output: &kernel.output,
                                services: &kernel.services,
                                documents: crate::DocumentView::new(&kernel.documents),
                                undo: &kernel.undo,
                                context_menus: &self.blueprint.context_menus,
                                theme,
                                pending_commands: &mut kernel.pending_commands,
                                effects: &mut kernel.effects,
                            };
                            panel.panel.ui(app, ui, &mut cx);
                        }
                    }
                }
            });
    }

    fn render_tasks(&mut self, ui: &mut Ui, theme: &Theme) {
        let snapshots = self.runtime.tasks.snapshots();
        if snapshots.is_empty() {
            EmptyState::new(
                "No background tasks",
                "Long-running work appears here automatically.",
            )
            .icon(icons::SPINNER_GAP)
            .show(ui);
            return;
        }
        ScrollArea::vertical().show(ui, |ui| {
            for task in snapshots {
                ui.horizontal(|ui| {
                    let symbol = match task.state {
                        TaskState::Pending => icons::CIRCLE,
                        TaskState::Running => icons::SPINNER_GAP,
                        TaskState::Succeeded => icons::CHECK,
                        TaskState::Failed => "!",
                        TaskState::Cancelled => icons::X,
                    };
                    let color = match task.state {
                        TaskState::Failed => theme.tokens.danger,
                        TaskState::Succeeded => theme.tokens.success,
                        TaskState::Cancelled => theme.tokens.text_muted,
                        _ => theme.tokens.text,
                    };
                    ui.label(RichText::new(symbol).color(color));
                    ui.vertical(|ui| {
                        ui.label(RichText::new(&task.title).strong());
                        if !task.detail.is_empty() {
                            ui.label(RichText::new(&task.detail).weak());
                        }
                        if let Some(progress) = task.progress {
                            ui.add(egui::ProgressBar::new(progress).desired_width(240.0));
                        }
                        if let Some(error) = &task.error {
                            ui.label(RichText::new(error).color(theme.tokens.danger));
                        }
                    });
                    if task.cancelable
                        && matches!(task.state, TaskState::Pending | TaskState::Running)
                    {
                        if ui.small_button("Cancel").clicked() {
                            self.runtime.task_runtime.cancel(&task.id);
                        }
                    }
                });
                ui.separator();
            }
        });
    }

    fn render_notifications(&mut self, ui: &mut Ui, theme: &Theme) {
        let items: Vec<_> = self.runtime.notifications.iter().rev().cloned().collect();
        if items.is_empty() {
            EmptyState::new(
                "No notifications",
                "Application notifications are collected here.",
            )
            .show(ui);
            return;
        }
        ScrollArea::vertical().show(ui, |ui| {
            for item in items {
                ui.horizontal(|ui| {
                    let color = notification_color(item.kind, theme);
                    ui.label(RichText::new(icons::CIRCLE).color(color));
                    ui.vertical(|ui| {
                        ui.label(RichText::new(&item.title).strong());
                        if !item.message.is_empty() {
                            ui.label(&item.message);
                        }
                        if !item.actions.is_empty() {
                            ui.horizontal_wrapped(|ui| {
                                for action in &item.actions {
                                    if ui.small_button(&action.title).clicked() {
                                        self.queue_action(
                                            ActionInvocation::raw(
                                                action.action_id.clone(),
                                                action.arguments.clone(),
                                            )
                                            .from_source(ActionSource::Button),
                                        );
                                    }
                                }
                            });
                        }
                    });
                    if !item.dismissed && ui.small_button("Dismiss").clicked() {
                        self.runtime.notifications.dismiss(&item.id);
                    }
                });
                ui.separator();
            }
        });
    }

    fn render_diagnostics(&mut self, ui: &mut Ui, theme: &Theme) {
        let items: Vec<_> = self.runtime.diagnostics.iter().cloned().collect();
        if items.is_empty() {
            EmptyState::new(
                "No problems",
                "Diagnostics from the framework and application appear here.",
            )
            .icon(icons::CHECK_CIRCLE)
            .show(ui);
            return;
        }
        ScrollArea::vertical().show(ui, |ui| {
            for item in items {
                let (symbol, color) = match item.severity {
                    DiagnosticSeverity::Hint => ("·", theme.tokens.text_muted),
                    DiagnosticSeverity::Info => ("i", theme.tokens.info),
                    DiagnosticSeverity::Warning => ("!", theme.tokens.warning),
                    DiagnosticSeverity::Error => (icons::X, theme.tokens.danger),
                };
                ui.horizontal(|ui| {
                    ui.label(RichText::new(symbol).color(color).strong());
                    ui.label(RichText::new(&item.source).weak());
                    ui.label(&item.message);
                });
            }
        });
    }

    fn render_output(&mut self, ui: &mut Ui, _theme: &Theme) {
        let channels: Vec<_> = self
            .runtime
            .output
            .channels()
            .map(|(id, channel)| (id.clone(), channel.clone()))
            .collect();
        if channels.is_empty() {
            EmptyState::new(
                "No output",
                "Output channels created by the application appear here.",
            )
            .show(ui);
            return;
        }
        ScrollArea::vertical().stick_to_bottom(true).show(ui, |ui| {
            for (id, channel) in channels {
                ui.collapsing(format!("{} · {}", channel.name, id), |ui| {
                    for line in channel.lines {
                        ui.monospace(line.text);
                    }
                });
            }
        });
    }

    fn render_status_bar(&mut self, ui: &mut Ui, theme: &Theme) {
        egui::Panel::bottom("workbench.status_bar")
            .exact_size(theme.metrics.status_bar_height)
            .frame(
                egui::Frame::default()
                    .fill(theme.tokens.surface_raised)
                    .inner_margin(egui::Margin::symmetric(8, 2)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(self.blueprint.themes.active().name.clone())
                            .small()
                            .color(theme.tokens.text_muted),
                    );
                    if self.runtime.tasks.running_count() > 0 {
                        ui.label(
                            RichText::new(format!(
                                "{} {} running",
                                icons::SPINNER_GAP,
                                self.runtime.tasks.running_count()
                            ))
                            .small(),
                        );
                    }
                    let errors = self.runtime.diagnostics.count(DiagnosticSeverity::Error);
                    let warnings = self.runtime.diagnostics.count(DiagnosticSeverity::Warning);
                    if errors > 0 {
                        ui.label(
                            RichText::new(format!("{} {errors}", icons::X))
                                .small()
                                .color(theme.tokens.danger),
                        );
                    }
                    if warnings > 0 {
                        ui.label(
                            RichText::new(format!("! {warnings}"))
                                .small()
                                .color(theme.tokens.warning),
                        );
                    }

                    self.render_status_contributions(ui, theme, StatusSide::Left);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        self.render_status_contributions(ui, theme, StatusSide::Right);
                        if let Some(primary) = self.runtime.selection.primary() {
                            ui.label(
                                RichText::new(format!("{}:{}", primary.kind, primary.id))
                                    .small()
                                    .color(theme.tokens.text_muted),
                            );
                        }
                    });
                });
            });
    }

    fn render_status_contributions(&mut self, ui: &mut Ui, theme: &Theme, side: StatusSide) {
        let indices: Vec<_> = self
            .blueprint
            .status
            .iter()
            .enumerate()
            .filter(|(_, status)| status.side == side)
            .map(|(index, _)| index)
            .collect();
        for index in indices {
            let status = &mut self.blueprint.status[index];
            let app = &self.app;
            let kernel = &mut self.runtime.kernel;
            let mut cx = UiContext {
                actions: &self.blueprint.actions,
                keymap: &self.blueprint.keymap,
                contexts: &kernel.contexts,
                settings: &kernel.settings,
                selection: &kernel.selection,
                tasks: crate::TaskView::new(&kernel.tasks),
                notifications: &kernel.notifications,
                diagnostics: &kernel.diagnostics,
                output: &kernel.output,
                services: &kernel.services,
                documents: crate::DocumentView::new(&kernel.documents),
                undo: &kernel.undo,
                context_menus: &self.blueprint.context_menus,
                theme,
                pending_commands: &mut kernel.pending_commands,
                effects: &mut kernel.effects,
            };
            let status_id = status.id.clone();
            ui.push_id(status_id, |ui| (status.render)(app, ui, &mut cx));
        }
    }

    fn render_editor(&mut self, ui: &mut Ui, theme: &Theme) {
        let tab_refs: Vec<_> = self
            .runtime
            .dock_state
            .iter_all_tabs()
            .map(|(_, tab)| tab.clone())
            .collect();
        for reference in &tab_refs {
            self.ensure_pane_instance(reference);
        }

        if self.runtime.dock_state.iter_all_tabs().next().is_none() {
            ui.centered_and_justified(|ui| {
                EmptyState::new(
                    "No open panes",
                    "Use Quick Open or an activity sidebar to open a pane.",
                )
                .icon(icons::APP_WINDOW)
                .show(ui);
            });
            return;
        }

        let app = &self.app;
        let definitions = &self.blueprint.panes;
        let actions = &self.blueprint.actions;
        let keymap = &self.blueprint.keymap;
        let rt = &mut self.runtime;
        let dock_state = &mut rt.dock_state;
        let panes = &mut rt.panes;
        let kernel = &mut rt.kernel;
        let mut viewer = WorkbenchTabViewer {
            app,
            definitions,
            actions,
            keymap,
            panes,
            contexts: &kernel.contexts,
            settings: &kernel.settings,
            selection: &kernel.selection,
            tasks: &kernel.tasks,
            task_runtime: &kernel.task_runtime,
            notifications: &kernel.notifications,
            diagnostics: &kernel.diagnostics,
            output: &kernel.output,
            services: &kernel.services,
            documents: &kernel.documents,
            events: &kernel.events,
            undo: &kernel.undo,
            context_menus: &self.blueprint.context_menus,
            pending_commands: &mut kernel.pending_commands,
            effects: &mut kernel.effects,
            pending_document_close: &mut rt.pending_document_close,
            theme,
        };

        let mut style = Style::from_egui(ui.style().as_ref());
        style.tab_bar.bg_fill = theme.tokens.surface;
        style.main_surface_border_stroke = Stroke::new(1.0, theme.tokens.border);
        DockArea::new(dock_state)
            .style(style)
            .show_inside(ui, &mut viewer);
    }

    fn render_overlays(&mut self, ui: &mut Ui, theme: &Theme) {
        let ctx = ui.ctx().clone();
        if self.runtime.command_palette_open
            && self.blueprint.features.contains(&Feature::CommandPalette)
        {
            self.render_command_palette(&ctx, theme);
        }
        if self.runtime.quick_open_open && self.blueprint.features.contains(&Feature::QuickOpen) {
            self.render_quick_open(&ctx, theme);
        }
        if self.runtime.theme_picker_open && self.blueprint.features.contains(&Feature::ThemePicker)
        {
            self.render_theme_picker(&ctx, theme);
        }
        if self.runtime.settings_open && self.blueprint.features.contains(&Feature::Settings) {
            self.render_settings(&ctx, theme);
        }
        if self.runtime.keybindings_open && self.blueprint.features.contains(&Feature::Keybindings)
        {
            self.render_keybindings(&ctx, theme);
        }
        if self.runtime.layouts_open && self.blueprint.features.contains(&Feature::Layouts) {
            self.render_layouts(&ctx, theme);
        }
    }

    fn render_command_palette(&mut self, ctx: &egui::Context, _theme: &Theme) {
        let mut open = self.runtime.command_palette_open;
        let items: Vec<_> = self
            .blueprint
            .actions
            .descriptors()
            .filter(|descriptor| {
                self.blueprint
                    .actions
                    .is_visible(&descriptor.id, &self.runtime.contexts)
            })
            .map(|descriptor| {
                let shortcut = self
                    .blueprint
                    .keymap
                    .iter()
                    .find(|binding| binding.action == descriptor.id)
                    .map(|b| b.sequence.to_string())
                    .unwrap_or_default();
                let detail = if shortcut.is_empty() {
                    descriptor.metadata.description.clone()
                } else if descriptor.metadata.description.is_empty() {
                    shortcut
                } else {
                    format!("{} · {}", descriptor.metadata.description, shortcut)
                };
                QuickPickItem::new(descriptor.id.clone(), descriptor.metadata.title.clone())
                    .detail(detail)
                    .category(descriptor.metadata.category.clone())
                    .icon(descriptor.metadata.icon.clone().unwrap_or_default())
                    .disabled(
                        descriptor.takes_arguments
                            || !self
                                .blueprint
                                .actions
                                .is_enabled(&descriptor.id, &self.runtime.contexts),
                    )
            })
            .collect();
        let picker = QuickPick::new(items).placeholder("Type a command…");
        egui::Window::new("Command Palette")
            .id(Id::new("workbench.command_palette.window"))
            .open(&mut open)
            .anchor(Align2::CENTER_TOP, Vec2::new(0.0, 64.0))
            .default_size(Vec2::new(640.0, 420.0))
            .collapsible(false)
            .resizable(false)
            .title_bar(false)
            .show(ctx, |ui| {
                if let Some(id) = picker.show(ui, &mut self.runtime.palette_state) {
                    self.queue_action(
                        ActionInvocation::raw(id, serde_json::Value::Null)
                            .from_source(ActionSource::CommandPalette),
                    );
                    self.runtime.command_palette_open = false;
                    self.runtime.palette_state.query.clear();
                }
            });
        self.runtime.command_palette_open = open && self.runtime.command_palette_open;
        if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            self.runtime.command_palette_open = false;
        }
    }

    fn render_quick_open(&mut self, ctx: &egui::Context, _theme: &Theme) {
        let mut open = self.runtime.quick_open_open;
        let mut items: Vec<_> = self
            .blueprint
            .panes
            .iter()
            .filter(|definition| definition.singleton)
            .map(|definition| {
                let reference = PaneRef::singleton(definition.kind.clone());
                QuickPickItem::new(reference, definition.title.clone())
                    .detail(format!("Pane · {}", definition.kind))
                    .icon(definition.icon.clone())
            })
            .collect();
        for (_, reference) in self.runtime.dock_state.iter_all_tabs() {
            let Some(definition) = self
                .blueprint
                .panes
                .iter()
                .find(|definition| definition.kind == reference.kind && !definition.singleton)
            else {
                continue;
            };
            items.push(
                QuickPickItem::new(
                    reference.clone(),
                    format!("{} · {}", definition.title, reference.instance),
                )
                .detail(format!("Open pane · {}", definition.kind))
                .icon(definition.icon.clone()),
            );
        }
        let picker = QuickPick::new(items).placeholder("Open a pane…");
        egui::Window::new("Quick Open")
            .id(Id::new("workbench.quick_open.window"))
            .open(&mut open)
            .anchor(Align2::CENTER_TOP, Vec2::new(0.0, 64.0))
            .default_size(Vec2::new(640.0, 420.0))
            .collapsible(false)
            .resizable(false)
            .title_bar(false)
            .show(ctx, |ui| {
                if let Some(reference) = picker.show(ui, &mut self.runtime.quick_open_state) {
                    self.runtime
                        .navigation_requests
                        .push(NavigationRequest::Open(reference));
                    self.runtime.quick_open_open = false;
                    self.runtime.quick_open_state.query.clear();
                }
            });
        self.runtime.quick_open_open = open && self.runtime.quick_open_open;
        if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            self.runtime.quick_open_open = false;
        }
    }

    fn render_theme_picker(&mut self, ctx: &egui::Context, _theme: &Theme) {
        let mut open = self.runtime.theme_picker_open;
        let items: Vec<_> = self
            .blueprint
            .themes
            .iter()
            .map(|theme| {
                QuickPickItem::new(theme.id.clone(), theme.name.clone())
                    .detail(format!("{:?}", theme.kind))
                    .icon(icons::CIRCLE_HALF)
            })
            .collect();
        let picker = QuickPick::new(items).placeholder("Select a color theme…");
        egui::Window::new("Theme Picker")
            .id(Id::new("workbench.theme_picker.window"))
            .open(&mut open)
            .anchor(Align2::CENTER_TOP, Vec2::new(0.0, 64.0))
            .default_size(Vec2::new(520.0, 420.0))
            .collapsible(false)
            .resizable(false)
            .title_bar(false)
            .show(ctx, |ui| {
                if let Some(id) = picker.show(ui, &mut self.runtime.theme_picker_state) {
                    self.queue_action(
                        ActionInvocation::new(builtins::SELECT_THEME, id.to_string())
                            .from_source(ActionSource::CommandPalette),
                    );
                    self.runtime.theme_picker_open = false;
                    self.runtime.theme_picker_state.query.clear();
                }
            });
        self.runtime.theme_picker_open = open && self.runtime.theme_picker_open;
        if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            self.runtime.theme_picker_open = false;
        }
    }

    fn render_settings(&mut self, ctx: &egui::Context, _theme: &Theme) {
        let mut open = self.runtime.settings_open;
        egui::Window::new("Settings")
            .id(Id::new("workbench.settings.window"))
            .open(&mut open)
            .default_size(Vec2::new(720.0, 520.0))
            .show(ctx, |ui| {
                if self.blueprint.settings.is_empty() {
                    EmptyState::new(
                        "No settings",
                        "Register typed settings and the Workbench will edit them here.",
                    )
                    .show(ui);
                    return;
                }
                let descriptors = self.blueprint.settings.clone();
                ScrollArea::vertical().show(ui, |ui| {
                    let mut last_category = String::new();
                    for descriptor in descriptors {
                        if descriptor.category != last_category {
                            if !last_category.is_empty() {
                                ui.add_space(12.0);
                            }
                            last_category = descriptor.category.clone();
                            ui.heading(if last_category.is_empty() {
                                "General"
                            } else {
                                &last_category
                            });
                        }
                        ui.group(|ui| {
                            ui.label(RichText::new(&descriptor.title).strong());
                            if !descriptor.description.is_empty() {
                                ui.label(RichText::new(&descriptor.description).weak());
                            }
                            let current = self
                                .runtime
                                .settings
                                .value(&descriptor.id)
                                .cloned()
                                .unwrap_or(descriptor.default.clone());
                            let next = match current.clone() {
                                serde_json::Value::Bool(mut value) => {
                                    ui.checkbox(&mut value, "Enabled");
                                    serde_json::Value::Bool(value)
                                }
                                serde_json::Value::Number(mut number) => {
                                    if let Some(value) = number.as_i64() {
                                        let mut edited = value;
                                        if ui.add(egui::DragValue::new(&mut edited)).changed() {
                                            number = edited.into();
                                        }
                                    } else if let Some(value) = number.as_u64() {
                                        let mut edited = value;
                                        if ui.add(egui::DragValue::new(&mut edited)).changed() {
                                            number = edited.into();
                                        }
                                    } else if let Some(value) = number.as_f64() {
                                        let mut edited = value;
                                        if ui.add(egui::DragValue::new(&mut edited)).changed() {
                                            if let Some(new_number) =
                                                serde_json::Number::from_f64(edited)
                                            {
                                                number = new_number;
                                            }
                                        }
                                    } else {
                                        ui.monospace(number.to_string());
                                    }
                                    serde_json::Value::Number(number)
                                }
                                serde_json::Value::String(mut value) => {
                                    ui.text_edit_singleline(&mut value);
                                    serde_json::Value::String(value)
                                }
                                value => {
                                    ui.monospace(value.to_string());
                                    value
                                }
                            };
                            if next != current {
                                self.runtime.settings.set_value(descriptor.id, next);
                            }
                        });
                    }
                });
            });
        self.runtime.settings_open = open;
    }

    fn render_keybindings(&mut self, ctx: &egui::Context, theme: &Theme) {
        let mut open = self.runtime.keybindings_open;
        egui::Window::new("Keyboard Shortcuts")
            .id(Id::new("workbench.keybindings.window"))
            .open(&mut open)
            .default_size(Vec2::new(760.0, 520.0))
            .show(ctx, |ui| {
                let conflicts = self.blueprint.keymap.conflicts();
                if !conflicts.is_empty() {
                    ui.label(
                        RichText::new(format!("{} shortcut conflict(s)", conflicts.len()))
                            .color(theme.tokens.warning)
                            .strong(),
                    );
                    ui.separator();
                }
                ScrollArea::vertical().show(ui, |ui| {
                    egui::Grid::new("workbench.keybindings.grid")
                        .striped(true)
                        .num_columns(3)
                        .show(ui, |ui| {
                            ui.strong("Command");
                            ui.strong("Shortcut");
                            ui.strong("When");
                            ui.end_row();
                            for binding in self.blueprint.keymap.iter() {
                                let title = self
                                    .blueprint
                                    .actions
                                    .descriptor(&binding.action)
                                    .map_or_else(
                                        || binding.action.to_string(),
                                        |d| d.metadata.title.clone(),
                                    );
                                ui.label(title);
                                ui.monospace(binding.sequence.to_string());
                                ui.monospace(format!("{:?}", binding.when));
                                ui.end_row();
                            }
                        });
                });
            });
        self.runtime.keybindings_open = open;
    }

    fn render_layouts(&mut self, ctx: &egui::Context, _theme: &Theme) {
        let mut open = self.runtime.layouts_open;
        egui::Window::new("Workspace Layouts")
            .id(Id::new("workbench.layouts.window"))
            .open(&mut open)
            .default_size(Vec2::new(480.0, 360.0))
            .show(ctx, |ui| {
                ui.label(RichText::new("Save current shell + dock arrangement").strong());
                ui.horizontal(|ui| {
                    ui.text_edit_singleline(&mut self.runtime.layout_name);
                    let can_save = !self.runtime.layout_name.trim().is_empty();
                    if ui
                        .add_enabled(can_save, egui::Button::new("Save"))
                        .clicked()
                    {
                        let id =
                            egui_workbench_core::LayoutId::from(self.runtime.layout_name.trim());
                        self.save_layout(id);
                        self.runtime.layout_name.clear();
                    }
                });
                ui.separator();
                let layouts: Vec<_> = self.runtime.saved_layouts.keys().cloned().collect();
                if layouts.is_empty() {
                    EmptyState::new(
                        "No saved layouts",
                        "Save the current workspace arrangement to create one.",
                    )
                    .show(ui);
                    return;
                }
                ScrollArea::vertical().show(ui, |ui| {
                    for id in layouts {
                        ui.horizontal(|ui| {
                            ui.label(id.to_string());
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.small_button("Delete").clicked() {
                                    self.runtime.saved_layouts.remove(&id);
                                }
                                if ui.small_button("Load").clicked() {
                                    self.load_layout(&id);
                                }
                            });
                        });
                        ui.separator();
                    }
                });
            });
        self.runtime.layouts_open = open;
    }

    fn render_toasts(&mut self, ui: &mut Ui, theme: &Theme) {
        if !self.blueprint.features.contains(&Feature::Notifications) {
            return;
        }
        const TOAST_TTL_MS: u64 = 5_000;
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_millis() as u64);
        let mut active: Vec<_> = self.runtime.notifications.active().cloned().collect();
        active.reverse();
        let items: Vec<_> = active
            .into_iter()
            .filter(|item| {
                item.persistent || now_ms.saturating_sub(item.created_at_ms) <= TOAST_TTL_MS
            })
            .take(3)
            .collect();
        if items.is_empty() {
            return;
        }
        let ctx = ui.ctx().clone();
        if items.iter().any(|item| !item.persistent) {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        egui::Area::new(Id::new("workbench.toasts"))
            .anchor(Align2::RIGHT_BOTTOM, Vec2::new(-16.0, -36.0))
            .order(egui::Order::Foreground)
            .show(&ctx, |ui| {
                ui.set_width(340.0);
                for item in items {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(icons::CIRCLE)
                                    .color(notification_color(item.kind, theme)),
                            );
                            ui.vertical(|ui| {
                                ui.label(RichText::new(&item.title).strong());
                                if !item.message.is_empty() {
                                    ui.label(&item.message);
                                }
                                if !item.actions.is_empty() {
                                    ui.horizontal_wrapped(|ui| {
                                        for action in &item.actions {
                                            if ui.small_button(&action.title).clicked() {
                                                self.queue_action(
                                                    ActionInvocation::raw(
                                                        action.action_id.clone(),
                                                        action.arguments.clone(),
                                                    )
                                                    .from_source(ActionSource::Button),
                                                );
                                            }
                                        }
                                    });
                                }
                            });
                            if ui.small_button(icons::X).clicked() {
                                self.runtime.notifications.dismiss(&item.id);
                            }
                        });
                    });
                    ui.add_space(6.0);
                }
            });
    }

    fn render_document_close_guard(&mut self, ctx: &egui::Context) {
        let Some((document, pane)) = self.runtime.pending_document_close.clone() else {
            return;
        };
        let Some(record) = self.runtime.documents.record(&document) else {
            self.runtime
                .navigation_requests
                .push(NavigationRequest::Close(pane));
            self.runtime.pending_document_close = None;
            return;
        };
        egui::Window::new("Unsaved document")
            .id(Id::new(("workbench.document_close", document.as_str())))
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                let label = record.uri.as_ref().map_or_else(
                    || format!("untitled:{document}"),
                    |uri| uri.as_str().to_owned(),
                );
                ui.label(format!("Save changes to {label}?"));
                if let Some(error) = &record.error {
                    ui.colored_label(self.blueprint.themes.active().tokens.danger, error);
                }
                ui.horizontal(|ui| {
                    let can_save = record.uri.is_some()
                        && record.state != egui_workbench_runtime::DocumentState::Saving;
                    if ui
                        .add_enabled(can_save, egui::Button::new("Save"))
                        .clicked()
                    {
                        if self
                            .runtime
                            .documents
                            .request_close(
                                &document,
                                Some(egui_workbench_runtime::CloseDecision::Save),
                                &self.runtime.task_runtime,
                                &self.runtime.events,
                            )
                            .is_err()
                        { /* record error remains visible through the document manager */
                        }
                    }
                    if ui
                        .add_enabled(
                            record.state != egui_workbench_runtime::DocumentState::Saving,
                            egui::Button::new("Discard"),
                        )
                        .clicked()
                    {
                        let _ = self.runtime.documents.request_close(
                            &document,
                            Some(egui_workbench_runtime::CloseDecision::Discard),
                            &self.runtime.task_runtime,
                            &self.runtime.events,
                        );
                        self.runtime
                            .navigation_requests
                            .push(NavigationRequest::Close(pane.clone()));
                        self.runtime.pending_document_close = None;
                    }
                    if ui.button("Cancel").clicked() {
                        let _ = self.runtime.documents.request_close(
                            &document,
                            Some(egui_workbench_runtime::CloseDecision::Cancel),
                            &self.runtime.task_runtime,
                            &self.runtime.events,
                        );
                        self.runtime.pending_document_close = None;
                    }
                });
            });
    }

    fn queue_unit(&mut self, action: egui_workbench_core::Action<()>, source: ActionSource) {
        self.queue_action(ActionInvocation::unit(action).from_source(source));
    }

    fn queue_action(&mut self, invocation: ActionInvocation) {
        self.runtime.dispatch(invocation);
    }
}

fn notification_color(kind: NotificationKind, theme: &Theme) -> Color32 {
    match kind {
        NotificationKind::Info => theme.tokens.info,
        NotificationKind::Success => theme.tokens.success,
        NotificationKind::Warning => theme.tokens.warning,
        NotificationKind::Error => theme.tokens.danger,
    }
}

struct WorkbenchTabViewer<'a, A> {
    app: &'a A,
    definitions: &'a [PaneDefinition<A>],
    actions: &'a egui_workbench_core::ActionRegistry<A>,
    keymap: &'a egui_workbench_core::Keymap,
    panes: &'a mut HashMap<PaneRef, Box<dyn crate::Pane<A>>>,
    contexts: &'a egui_workbench_core::ContextStore,
    settings: &'a egui_workbench_core::SettingStore,
    selection: &'a egui_workbench_core::Selection,
    tasks: &'a egui_workbench_core::TaskManager,
    task_runtime: &'a egui_workbench_runtime::TaskRuntime,
    notifications: &'a egui_workbench_core::NotificationCenter,
    diagnostics: &'a egui_workbench_core::Diagnostics,
    output: &'a egui_workbench_core::OutputChannels,
    services: &'a egui_workbench_core::ServiceRegistry,
    documents: &'a egui_workbench_runtime::DocumentManager,
    events: &'a egui_workbench_runtime::EventHub,
    undo: &'a egui_workbench_core::UndoManager<A>,
    context_menus: &'a [crate::ContextMenuDefinition],
    pending_commands: &'a mut VecDeque<ActionInvocation>,
    effects: &'a mut VecDeque<egui_workbench_core::WorkbenchEffect>,
    pending_document_close: &'a mut Option<(DocumentId, PaneRef)>,
    theme: &'a Theme,
}

impl<A: 'static> WorkbenchTabViewer<'_, A> {
    fn ensure(&mut self, reference: &PaneRef) {
        if self.panes.contains_key(reference) {
            return;
        }
        if let Some(definition) = self
            .definitions
            .iter()
            .find(|definition| definition.kind == reference.kind)
        {
            self.panes
                .insert(reference.clone(), (definition.factory)(reference));
        }
    }
}

impl<A: 'static> TabViewer for WorkbenchTabViewer<'_, A> {
    type Tab = PaneRef;

    fn id(&mut self, tab: &mut Self::Tab) -> Id {
        Id::new(("workbench.pane", tab.kind.as_str(), tab.instance.as_str()))
    }

    fn title(&mut self, tab: &mut Self::Tab) -> WidgetText {
        self.ensure(tab);
        let title = self
            .panes
            .get(tab)
            .map(|pane| pane.title(self.app))
            .or_else(|| {
                self.definitions
                    .iter()
                    .find(|definition| definition.kind == tab.kind)
                    .map(|d| d.title.clone())
            })
            .unwrap_or_else(|| tab.kind.to_string());
        let dirty = self
            .panes
            .get(tab)
            .and_then(|pane| pane.document())
            .and_then(|document| self.documents.record(&document))
            .is_some_and(|record| record.dirty());
        if dirty {
            format!("{} {title}", icons::CIRCLE).into()
        } else {
            title.into()
        }
    }

    fn ui(&mut self, ui: &mut Ui, tab: &mut Self::Tab) {
        self.ensure(tab);
        let Some(pane) = self.panes.get_mut(tab) else {
            EmptyState::new(
                "Missing pane",
                "This pane type is not registered in the current workbench.",
            )
            .show(ui);
            return;
        };
        let mut cx = UiContext {
            actions: self.actions,
            keymap: self.keymap,
            contexts: self.contexts,
            settings: self.settings,
            selection: self.selection,
            tasks: crate::TaskView::new(self.tasks),
            notifications: self.notifications,
            diagnostics: self.diagnostics,
            output: self.output,
            services: self.services,
            documents: crate::DocumentView::new(self.documents),
            undo: self.undo,
            context_menus: self.context_menus,
            theme: self.theme,
            pending_commands: self.pending_commands,
            effects: self.effects,
        };
        pane.ui(self.app, ui, &mut cx);
    }

    fn is_closeable(&self, tab: &Self::Tab) -> bool {
        self.panes.get(tab).is_none_or(|pane| pane.closeable())
    }

    fn on_close(&mut self, tab: &mut Self::Tab) -> OnCloseResponse {
        let document = self.panes.get(tab).and_then(|pane| pane.document());
        if let Some(document) = document {
            let views = self
                .panes
                .values()
                .filter(|pane| pane.document().as_ref() == Some(&document))
                .count();
            if views <= 1 {
                match self
                    .documents
                    .request_close(&document, None, self.task_runtime, self.events)
                {
                    Ok(egui_workbench_runtime::CloseDisposition::NeedsDecision(_)) => {
                        *self.pending_document_close = Some((document, tab.clone()));
                        return OnCloseResponse::Ignore;
                    }
                    Ok(egui_workbench_runtime::CloseDisposition::Saving(_)) => {
                        *self.pending_document_close = Some((document, tab.clone()));
                        return OnCloseResponse::Ignore;
                    }
                    Ok(egui_workbench_runtime::CloseDisposition::Cancelled) => {
                        return OnCloseResponse::Ignore;
                    }
                    Ok(egui_workbench_runtime::CloseDisposition::Closed) => {}
                    Err(_) => return OnCloseResponse::Ignore,
                }
            }
        }
        self.panes.remove(tab);
        OnCloseResponse::Close
    }
}
