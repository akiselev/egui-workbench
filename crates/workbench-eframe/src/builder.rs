use crate::{BottomPanel, Inspector, Pane, Sidebar};
use egui::Ui;
use egui_workbench_core::{
    Action, ActionId, ActionRegistry, ActivityId, Command, CommandMetadata, ContextExpr,
    KeyBinding, KeySequence, Keymap, PaneKind, PaneRef, ServiceError, ServiceRegistry,
    SettingDescriptor,
};
use egui_workbench_runtime::{
    DocumentCodec, DocumentManager, EventContext, EventRegistry, ManagedServiceCatalog,
    ManagedServiceRegistration, PersistenceBackend, ResourceProvider, VersionedStore,
};
use egui_workbench_ui::{Theme, ThemeCatalog};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::{collections::HashSet, marker::PhantomData, sync::Arc};

type StatusRenderer<A> = Box<dyn FnMut(&A, &mut Ui, &mut crate::UiContext<'_, A>)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    VsCode,
    Minimal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Feature {
    TitleBar,
    ActivityBar,
    PrimarySidebar,
    SecondarySidebar,
    BottomPanel,
    StatusBar,
    CommandPalette,
    QuickOpen,
    ThemePicker,
    Settings,
    Keybindings,
    Notifications,
    Tasks,
    Diagnostics,
    Output,
    Navigation,
    Layouts,
    Persistence,
    Documents,
    MenuBar,
    Toolbar,
    ContextMenus,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusSide {
    Left,
    Right,
}

#[derive(Clone, Debug)]
pub enum CommandContribution {
    Command { id: ActionId, arguments: Value },
    Separator,
}

#[derive(Clone, Debug)]
pub struct MenuDefinition {
    pub id: String,
    pub title: String,
    pub priority: i32,
    pub items: Vec<CommandContribution>,
}

#[derive(Clone, Debug)]
pub struct ToolbarDefinition {
    pub id: String,
    pub priority: i32,
    pub items: Vec<CommandContribution>,
}

#[derive(Clone, Debug)]
pub struct ContextMenuDefinition {
    pub id: String,
    pub items: Vec<CommandContribution>,
}

pub(crate) type PaneFactory<A> = Arc<dyn Fn(&PaneRef) -> Box<dyn Pane<A>> + Send + Sync>;

pub(crate) struct PaneDefinition<A> {
    pub kind: PaneKind,
    pub title: String,
    pub icon: String,
    pub singleton: bool,
    pub default_instance: Option<String>,
    pub factory: PaneFactory<A>,
}

pub(crate) struct ActivityDefinition<A> {
    pub id: ActivityId,
    pub title: String,
    pub icon: String,
    pub default: bool,
    pub sidebar: Box<dyn Sidebar<A>>,
}

pub(crate) struct PanelDefinition<A> {
    pub id: String,
    pub title: String,
    pub icon: String,
    pub panel: Box<dyn BottomPanel<A>>,
}

pub(crate) struct StatusDefinition<A> {
    pub id: String,
    pub side: StatusSide,
    pub priority: i32,
    pub render: StatusRenderer<A>,
}

pub(crate) struct Blueprint<A> {
    pub actions: ActionRegistry<A>,
    pub event_handlers: EventRegistry<A>,
    pub keymap: Keymap,
    pub panes: Vec<PaneDefinition<A>>,
    pub activities: Vec<ActivityDefinition<A>>,
    pub custom_panels: Vec<PanelDefinition<A>>,
    pub status: Vec<StatusDefinition<A>>,
    pub menus: Vec<MenuDefinition>,
    pub toolbars: Vec<ToolbarDefinition>,
    pub context_menus: Vec<ContextMenuDefinition>,
    pub inspector: Option<Box<dyn Inspector<A>>>,
    pub settings: Vec<SettingDescriptor>,
    pub themes: ThemeCatalog,
    pub services: ServiceRegistry,
    pub managed_services: ManagedServiceCatalog,
    pub documents: DocumentManager,
    pub features: HashSet<Feature>,
}

pub struct WorkbenchBuilder<A> {
    pub(crate) blueprint: Blueprint<A>,
}

impl<A: 'static> WorkbenchBuilder<A> {
    pub(crate) fn new(preset: Preset) -> Self {
        let features = match preset {
            Preset::VsCode => HashSet::from([
                Feature::TitleBar,
                Feature::ActivityBar,
                Feature::PrimarySidebar,
                Feature::SecondarySidebar,
                Feature::BottomPanel,
                Feature::StatusBar,
                Feature::CommandPalette,
                Feature::QuickOpen,
                Feature::ThemePicker,
                Feature::Settings,
                Feature::Keybindings,
                Feature::Notifications,
                Feature::Tasks,
                Feature::Diagnostics,
                Feature::Output,
                Feature::Navigation,
                Feature::Layouts,
                Feature::Persistence,
                Feature::Documents,
                Feature::MenuBar,
                Feature::Toolbar,
                Feature::ContextMenus,
            ]),
            Preset::Minimal => HashSet::from([Feature::CommandPalette, Feature::Persistence]),
        };
        Self {
            blueprint: Blueprint {
                actions: ActionRegistry::default(),
                event_handlers: EventRegistry::default(),
                keymap: Keymap::default(),
                panes: Vec::new(),
                activities: Vec::new(),
                custom_panels: Vec::new(),
                status: Vec::new(),
                menus: Vec::new(),
                toolbars: Vec::new(),
                context_menus: Vec::new(),
                inspector: None,
                settings: Vec::new(),
                themes: ThemeCatalog::default(),
                services: ServiceRegistry::default(),
                managed_services: ManagedServiceCatalog::default(),
                documents: DocumentManager::default(),
                features,
            },
        }
    }

    pub fn action<T>(&mut self, action: Action<T>) -> CommandRegistration<'_, A, T, ()>
    where
        T: DeserializeOwned + 'static,
    {
        self.command(action)
    }

    pub fn command<Args, Output>(
        &mut self,
        command: Command<Args, Output>,
    ) -> CommandRegistration<'_, A, Args, Output>
    where
        Args: DeserializeOwned + 'static,
        Output: Serialize + 'static,
    {
        let id = command.id();
        CommandRegistration {
            builder: self,
            command,
            metadata: CommandMetadata::new(id),
            shortcuts: Vec::new(),
        }
    }

    pub fn on<E>(&mut self) -> EventRegistration<'_, A, E>
    where
        E: Clone + Send + Sync + 'static,
    {
        EventRegistration {
            builder: self,
            marker: PhantomData,
        }
    }

    pub fn pane<P>(
        &mut self,
        kind: &'static str,
        title: impl Into<String>,
    ) -> PaneRegistration<'_, A>
    where
        P: Pane<A> + Default + 'static,
    {
        self.pane_factory(kind, title, |_| P::default())
    }

    pub fn pane_factory<P, F>(
        &mut self,
        kind: &'static str,
        title: impl Into<String>,
        factory: F,
    ) -> PaneRegistration<'_, A>
    where
        P: Pane<A> + 'static,
        F: Fn(&PaneRef) -> P + Send + Sync + 'static,
    {
        let kind = PaneKind::from(kind);
        self.blueprint
            .panes
            .retain(|definition| definition.kind != kind);
        self.blueprint.panes.push(PaneDefinition {
            kind,
            title: title.into(),
            icon: crate::icons::APP_WINDOW.into(),
            singleton: false,
            default_instance: None,
            factory: Arc::new(move |reference| Box::new(factory(reference))),
        });
        let index = self.blueprint.panes.len() - 1;
        PaneRegistration {
            definition: &mut self.blueprint.panes[index],
        }
    }

    pub fn activity<S>(
        &mut self,
        id: &'static str,
        title: impl Into<String>,
    ) -> ActivityRegistration<'_, A>
    where
        S: Sidebar<A> + Default + 'static,
    {
        let id = ActivityId::from(id);
        self.blueprint
            .activities
            .retain(|definition| definition.id != id);
        self.blueprint.activities.push(ActivityDefinition {
            id,
            title: title.into(),
            icon: crate::icons::DIAMOND.into(),
            default: false,
            sidebar: Box::new(S::default()),
        });
        let index = self.blueprint.activities.len() - 1;
        ActivityRegistration {
            builder: self,
            index,
        }
    }

    pub fn panel<P>(
        &mut self,
        id: &'static str,
        title: impl Into<String>,
        panel: P,
    ) -> PanelRegistration<'_, A>
    where
        P: BottomPanel<A> + 'static,
    {
        self.blueprint
            .custom_panels
            .retain(|definition| definition.id != id);
        self.blueprint.custom_panels.push(PanelDefinition {
            id: id.into(),
            title: title.into(),
            icon: crate::icons::TERMINAL_WINDOW.into(),
            panel: Box::new(panel),
        });
        let index = self.blueprint.custom_panels.len() - 1;
        PanelRegistration {
            definition: &mut self.blueprint.custom_panels[index],
        }
    }

    pub fn inspector<I>(&mut self, inspector: I)
    where
        I: Inspector<A> + 'static,
    {
        self.blueprint.inspector = Some(Box::new(inspector));
    }

    pub fn status<F>(&mut self, id: &'static str, side: StatusSide, priority: i32, render: F)
    where
        F: FnMut(&A, &mut Ui, &mut crate::UiContext<'_, A>) + 'static,
    {
        self.blueprint
            .status
            .retain(|definition| definition.id != id);
        self.blueprint.status.push(StatusDefinition {
            id: id.into(),
            side,
            priority,
            render: Box::new(render),
        });
        self.blueprint.status.sort_by(|a, b| {
            let side_a = match a.side {
                StatusSide::Left => 0,
                StatusSide::Right => 1,
            };
            let side_b = match b.side {
                StatusSide::Left => 0,
                StatusSide::Right => 1,
            };
            side_a
                .cmp(&side_b)
                .then_with(|| b.priority.cmp(&a.priority))
        });
    }

    pub fn menu(
        &mut self,
        id: impl Into<String>,
        title: impl Into<String>,
    ) -> MenuRegistration<'_, A> {
        let id = id.into();
        self.blueprint.menus.retain(|menu| menu.id != id);
        self.blueprint.menus.push(MenuDefinition {
            id,
            title: title.into(),
            priority: 0,
            items: Vec::new(),
        });
        let index = self.blueprint.menus.len() - 1;
        MenuRegistration {
            builder: self,
            index,
        }
    }

    pub fn toolbar(&mut self, id: impl Into<String>) -> ToolbarRegistration<'_, A> {
        let id = id.into();
        self.blueprint.toolbars.retain(|toolbar| toolbar.id != id);
        self.blueprint.toolbars.push(ToolbarDefinition {
            id,
            priority: 0,
            items: Vec::new(),
        });
        let index = self.blueprint.toolbars.len() - 1;
        ToolbarRegistration {
            builder: self,
            index,
        }
    }

    pub fn context_menu(&mut self, id: impl Into<String>) -> ContextMenuRegistration<'_, A> {
        let id = id.into();
        self.blueprint.context_menus.retain(|menu| menu.id != id);
        self.blueprint.context_menus.push(ContextMenuDefinition {
            id,
            items: Vec::new(),
        });
        let index = self.blueprint.context_menus.len() - 1;
        ContextMenuRegistration {
            builder: self,
            index,
        }
    }

    pub fn setting(&mut self, descriptor: SettingDescriptor) {
        self.blueprint
            .settings
            .retain(|existing| existing.id != descriptor.id);
        self.blueprint.settings.push(descriptor);
    }
    pub fn theme(&mut self, theme: Theme) {
        self.blueprint.themes.add(theme);
    }

    pub fn service<T: std::any::Any + Send + Sync>(&mut self, service: T) -> Arc<T> {
        self.blueprint.services.insert(service)
    }
    pub fn service_arc<T: std::any::Any + Send + Sync>(&mut self, service: Arc<T>) {
        self.blueprint.services.insert_arc(service);
    }

    pub fn service_factory<T, F>(&mut self, factory: F)
    where
        T: std::any::Any + Send + Sync,
        F: Fn(&ServiceRegistry) -> Result<T, ServiceError> + Send + Sync + 'static,
    {
        self.blueprint.services.insert_factory(factory);
    }

    pub fn service_factory_infallible<T, F>(&mut self, factory: F)
    where
        T: std::any::Any + Send + Sync,
        F: Fn(&ServiceRegistry) -> T + Send + Sync + 'static,
    {
        self.blueprint.services.insert_factory_infallible(factory);
    }

    pub fn managed_service<T: Send + Sync + 'static>(
        &mut self,
        service: T,
    ) -> ManagedServiceRegistration<'_, T> {
        let service = self.blueprint.services.insert(service);
        self.blueprint.managed_services.register(service)
    }

    pub fn persistence_backend<P: PersistenceBackend>(
        &mut self,
        backend: P,
    ) -> Arc<VersionedStore> {
        self.blueprint.services.insert(VersionedStore::new(backend))
    }

    pub fn resource_provider<P: ResourceProvider>(&mut self, provider: P) {
        self.blueprint.documents.register_provider(provider);
    }
    pub fn document_codec<C, I, S>(&mut self, codec: C, extensions: I)
    where
        C: DocumentCodec,
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.blueprint.documents.register_codec(codec, extensions);
    }

    pub fn enable(&mut self, feature: Feature) {
        self.blueprint.features.insert(feature);
    }
    pub fn disable(&mut self, feature: Feature) {
        self.blueprint.features.remove(&feature);
    }

    pub(crate) fn finish(self) -> Blueprint<A> {
        self.blueprint
    }
}

#[must_use = "command registrations are inert until `.handler(...)` is called"]
pub struct CommandRegistration<'a, A, Args, Output> {
    builder: &'a mut WorkbenchBuilder<A>,
    command: Command<Args, Output>,
    metadata: CommandMetadata,
    shortcuts: Vec<KeySequence>,
}

pub type ActionRegistration<'a, A, T> = CommandRegistration<'a, A, T, ()>;

impl<A: 'static, Args: DeserializeOwned + 'static, Output: Serialize + 'static>
    CommandRegistration<'_, A, Args, Output>
{
    pub fn title(mut self, value: impl Into<String>) -> Self {
        self.metadata.title = value.into();
        self
    }
    pub fn description(mut self, value: impl Into<String>) -> Self {
        self.metadata.description = value.into();
        self
    }
    pub fn category(mut self, value: impl Into<String>) -> Self {
        self.metadata.category = value.into();
        self
    }
    pub fn icon(mut self, value: impl Into<String>) -> Self {
        self.metadata.icon = Some(value.into());
        self
    }
    pub fn when(mut self, value: ContextExpr) -> Self {
        self.metadata.when = value;
        self
    }
    pub fn visible_when(mut self, value: ContextExpr) -> Self {
        self.metadata.visible_when = value;
        self
    }
    pub fn dangerous(mut self) -> Self {
        self.metadata.dangerous = true;
        self
    }

    pub fn handler<F>(self, handler: F)
    where
        F: Fn(&mut A, Args, &mut egui_workbench_core::CommandContext) -> Result<Output, String>
            + Send
            + Sync
            + 'static,
    {
        let command_id = self.command.id();
        let id = egui_workbench_core::ActionId::from(command_id);
        self.builder.blueprint.keymap.remove_action(&id);
        self.builder
            .blueprint
            .actions
            .register(self.command, self.metadata, handler);
        for shortcut in self.shortcuts {
            self.builder
                .blueprint
                .keymap
                .add(KeyBinding::new(shortcut, command_id));
        }
    }
}

impl<A: 'static, Output: Serialize + 'static> CommandRegistration<'_, A, (), Output> {
    pub fn shortcut(mut self, value: KeySequence) -> Self {
        self.shortcuts.push(value);
        self
    }
}

pub struct EventRegistration<'a, A, E> {
    builder: &'a mut WorkbenchBuilder<A>,
    marker: PhantomData<E>,
}
impl<A: 'static, E: Clone + Send + Sync + 'static> EventRegistration<'_, A, E> {
    pub fn handler<F>(self, handler: F)
    where
        F: Fn(&mut A, &E, &mut EventContext) + Send + Sync + 'static,
    {
        self.builder.blueprint.event_handlers.register(handler);
    }
}

pub struct MenuRegistration<'a, A> {
    builder: &'a mut WorkbenchBuilder<A>,
    index: usize,
}
// These chaining methods mutate the underlying builder immediately, so ignoring
// the returned registration does not discard the contribution.
#[allow(clippy::must_use_candidate, clippy::return_self_not_must_use)]
impl<A> MenuRegistration<'_, A> {
    pub fn priority(self, value: i32) -> Self {
        self.builder.blueprint.menus[self.index].priority = value;
        self
    }
    pub fn command<Args: Serialize, Output>(
        self,
        command: Command<Args, Output>,
        args: Args,
    ) -> Self {
        let arguments = serde_json::to_value(args).unwrap_or(Value::Null);
        self.builder.blueprint.menus[self.index]
            .items
            .push(CommandContribution::Command {
                id: ActionId::from(command.id()),
                arguments,
            });
        self
    }
    pub fn separator(self) -> Self {
        self.builder.blueprint.menus[self.index]
            .items
            .push(CommandContribution::Separator);
        self
    }
}

pub struct ToolbarRegistration<'a, A> {
    builder: &'a mut WorkbenchBuilder<A>,
    index: usize,
}
// See `MenuRegistration`: the returned value is only a chaining convenience.
#[allow(clippy::must_use_candidate, clippy::return_self_not_must_use)]
impl<A> ToolbarRegistration<'_, A> {
    pub fn priority(self, value: i32) -> Self {
        self.builder.blueprint.toolbars[self.index].priority = value;
        self
    }
    pub fn command<Args: Serialize, Output>(
        self,
        command: Command<Args, Output>,
        args: Args,
    ) -> Self {
        let arguments = serde_json::to_value(args).unwrap_or(Value::Null);
        self.builder.blueprint.toolbars[self.index]
            .items
            .push(CommandContribution::Command {
                id: ActionId::from(command.id()),
                arguments,
            });
        self
    }
    pub fn separator(self) -> Self {
        self.builder.blueprint.toolbars[self.index]
            .items
            .push(CommandContribution::Separator);
        self
    }
}

pub struct ContextMenuRegistration<'a, A> {
    builder: &'a mut WorkbenchBuilder<A>,
    index: usize,
}
// Contributions take effect immediately; no terminal builder value is required.
#[allow(clippy::must_use_candidate, clippy::return_self_not_must_use)]
impl<A> ContextMenuRegistration<'_, A> {
    pub fn command<Args: Serialize, Output>(
        self,
        command: Command<Args, Output>,
        args: Args,
    ) -> Self {
        let arguments = serde_json::to_value(args).unwrap_or(Value::Null);
        self.builder.blueprint.context_menus[self.index]
            .items
            .push(CommandContribution::Command {
                id: ActionId::from(command.id()),
                arguments,
            });
        self
    }
    pub fn separator(self) -> Self {
        self.builder.blueprint.context_menus[self.index]
            .items
            .push(CommandContribution::Separator);
        self
    }
}

pub struct PaneRegistration<'a, A> {
    definition: &'a mut PaneDefinition<A>,
}
// Pane metadata is updated immediately; `Self` exists only for fluent chaining.
#[allow(clippy::must_use_candidate, clippy::return_self_not_must_use)]
impl<A> PaneRegistration<'_, A> {
    pub fn icon(self, value: impl Into<String>) -> Self {
        self.definition.icon = value.into();
        self
    }
    pub fn singleton(self) -> Self {
        self.definition.singleton = true;
        self
    }
    pub fn default_open(self) -> Self {
        self.definition.singleton = true;
        self.definition.default_instance = Some(self.definition.kind.to_string());
        self
    }
    pub fn default_open_instance(self, instance: impl Into<String>) -> Self {
        self.definition.default_instance = Some(instance.into());
        self
    }
}

pub struct ActivityRegistration<'a, A> {
    builder: &'a mut WorkbenchBuilder<A>,
    index: usize,
}
// Activity metadata is updated immediately; `Self` exists only for fluent chaining.
#[allow(clippy::must_use_candidate, clippy::return_self_not_must_use)]
impl<A> ActivityRegistration<'_, A> {
    pub fn icon(self, value: impl Into<String>) -> Self {
        self.builder.blueprint.activities[self.index].icon = value.into();
        self
    }
    pub fn default(self) -> Self {
        for definition in &mut self.builder.blueprint.activities {
            definition.default = false;
        }
        self.builder.blueprint.activities[self.index].default = true;
        self
    }
}

pub struct PanelRegistration<'a, A> {
    definition: &'a mut PanelDefinition<A>,
}
// Panel metadata is updated immediately; `Self` exists only for fluent chaining.
#[allow(clippy::must_use_candidate, clippy::return_self_not_must_use)]
impl<A> PanelRegistration<'_, A> {
    pub fn icon(self, value: impl Into<String>) -> Self {
        self.definition.icon = value.into();
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq, Eq)]
    struct Config(u32);
    #[derive(Debug, PartialEq, Eq)]
    struct Derived(u32);

    #[test]
    fn builder_services_and_factories_reach_blueprint_registry() {
        let mut builder = WorkbenchBuilder::<()>::new(Preset::Minimal);
        builder.service(Config(21));
        builder.service_factory::<Derived, _>(|services| {
            Ok(Derived(services.resolve::<Config>()?.0 * 2))
        });
        let blueprint = builder.finish();
        assert_eq!(blueprint.services.resolve::<Derived>().unwrap().0, 42);
    }
}
