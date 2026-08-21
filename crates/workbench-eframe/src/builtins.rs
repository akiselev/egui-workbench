use crate::{WorkbenchBuilder, icons};
use egui_workbench_core::{
    Action, KeySequence, KeyStroke, PaneRef, Setting, SettingDescriptor, SettingScope,
    WorkbenchEffect, keys,
};

pub const COMMAND_PALETTE: Action<()> = Action::new("workbench.commandPalette");
pub const QUICK_OPEN: Action<()> = Action::new("workbench.quickOpen");
pub const THEME_PICKER: Action<()> = Action::new("workbench.themePicker");
pub const TOGGLE_PANEL: Action<()> = Action::new("workbench.panel.toggle");
pub const TOGGLE_PRIMARY_SIDEBAR: Action<()> = Action::new("workbench.primarySidebar.toggle");
pub const TOGGLE_SECONDARY_SIDEBAR: Action<()> = Action::new("workbench.secondarySidebar.toggle");
pub const SETTINGS: Action<()> = Action::new("workbench.settings");
pub const KEYBINDINGS: Action<()> = Action::new("workbench.keybindings");
pub const LAYOUTS: Action<()> = Action::new("workbench.layouts");
pub const NAV_BACK: Action<()> = Action::new("workbench.navigation.back");
pub const NAV_FORWARD: Action<()> = Action::new("workbench.navigation.forward");
pub const OPEN_PANE: Action<PaneRef> = Action::new("workbench.pane.open");
pub const SELECT_ACTIVITY: Action<String> = Action::new("workbench.activity.select");
pub const SELECT_THEME: Action<String> = Action::new("workbench.theme.select");
pub const SAFE_MODE_SETTING: Setting<bool> = Setting::new("workbench.safeMode");

pub(crate) fn register<A: 'static>(wb: &mut WorkbenchBuilder<A>) {
    wb.setting(
        SettingDescriptor::typed(SAFE_MODE_SETTING, "Safe mode", false)
            .description("Expose workbench.safeMode to command enablement and application logic.")
            .category("Workbench")
            .scope(SettingScope::User),
    );

    wb.action(COMMAND_PALETTE)
        .title("Show Command Palette")
        .category("Workbench")
        .icon(icons::COMMAND)
        .shortcut(KeySequence::single(KeyStroke::new("P").primary().shift()))
        .handler(|_, (), cx| {
            cx.effect(WorkbenchEffect::ToggleCommandPalette);
            Ok(())
        });
    wb.action(QUICK_OPEN)
        .title("Quick Open")
        .category("Workbench")
        .icon(icons::MAGNIFYING_GLASS)
        .shortcut(keys::primary("P"))
        .handler(|_, (), cx| {
            cx.effect(WorkbenchEffect::ToggleQuickOpen);
            Ok(())
        });
    wb.action(THEME_PICKER)
        .title("Preferences: Color Theme")
        .category("Preferences")
        .icon(icons::CIRCLE_HALF)
        .handler(|_, (), cx| {
            cx.effect(WorkbenchEffect::ToggleThemePicker);
            Ok(())
        });
    wb.action(TOGGLE_PANEL)
        .title("View: Toggle Panel")
        .category("View")
        .shortcut(keys::primary("J"))
        .handler(|_, (), cx| {
            cx.effect(WorkbenchEffect::ToggleBottomPanel);
            Ok(())
        });
    wb.action(TOGGLE_PRIMARY_SIDEBAR)
        .title("View: Toggle Primary Side Bar")
        .category("View")
        .shortcut(keys::primary("B"))
        .handler(|_, (), cx| {
            cx.effect(WorkbenchEffect::TogglePrimarySidebar);
            Ok(())
        });
    wb.action(TOGGLE_SECONDARY_SIDEBAR)
        .title("View: Toggle Secondary Side Bar")
        .category("View")
        .handler(|_, (), cx| {
            cx.effect(WorkbenchEffect::ToggleSecondarySidebar);
            Ok(())
        });
    wb.action(SETTINGS)
        .title("Preferences: Open Settings")
        .category("Preferences")
        .handler(|_, (), cx| {
            cx.effect(WorkbenchEffect::ToggleSettings);
            Ok(())
        });
    wb.action(KEYBINDINGS)
        .title("Preferences: Open Keyboard Shortcuts")
        .category("Preferences")
        .handler(|_, (), cx| {
            cx.effect(WorkbenchEffect::ToggleKeybindings);
            Ok(())
        });
    wb.action(LAYOUTS)
        .title("View: Manage Layouts")
        .category("View")
        .handler(|_, (), cx| {
            cx.effect(WorkbenchEffect::ToggleLayouts);
            Ok(())
        });
    wb.action(NAV_BACK)
        .title("Go Back")
        .category("Navigation")
        .handler(|_, (), cx| {
            cx.navigate(egui_workbench_core::NavigationRequest::Back);
            Ok(())
        });
    wb.action(NAV_FORWARD)
        .title("Go Forward")
        .category("Navigation")
        .handler(|_, (), cx| {
            cx.navigate(egui_workbench_core::NavigationRequest::Forward);
            Ok(())
        });
    wb.action(OPEN_PANE)
        .title("Open Pane")
        .category("Workbench")
        .handler(|_, pane, cx| {
            cx.navigate(egui_workbench_core::NavigationRequest::Open(pane));
            Ok(())
        });
    wb.action(SELECT_ACTIVITY)
        .title("Select Activity")
        .category("Workbench")
        .handler(|_, id, cx| {
            cx.effect(WorkbenchEffect::SelectActivity(id.into()));
            Ok(())
        });
    wb.action(SELECT_THEME)
        .title("Select Theme")
        .category("Preferences")
        .handler(|_, id, cx| {
            cx.effect(WorkbenchEffect::SelectTheme(id.into()));
            Ok(())
        });
}

pub(crate) fn prune_disabled<A: 'static>(wb: &mut WorkbenchBuilder<A>) {
    let gated = [
        (COMMAND_PALETTE.id(), crate::Feature::CommandPalette),
        (QUICK_OPEN.id(), crate::Feature::QuickOpen),
        (THEME_PICKER.id(), crate::Feature::ThemePicker),
        (TOGGLE_PANEL.id(), crate::Feature::BottomPanel),
        (TOGGLE_PRIMARY_SIDEBAR.id(), crate::Feature::PrimarySidebar),
        (
            TOGGLE_SECONDARY_SIDEBAR.id(),
            crate::Feature::SecondarySidebar,
        ),
        (SETTINGS.id(), crate::Feature::Settings),
        (KEYBINDINGS.id(), crate::Feature::Keybindings),
        (LAYOUTS.id(), crate::Feature::Layouts),
        (NAV_BACK.id(), crate::Feature::Navigation),
        (NAV_FORWARD.id(), crate::Feature::Navigation),
    ];
    for (id, feature) in gated {
        if wb.blueprint.features.contains(&feature) {
            continue;
        }
        let id = egui_workbench_core::ActionId::from(id);
        wb.blueprint.actions.remove(&id);
        wb.blueprint.keymap.remove_action(&id);
    }
}
