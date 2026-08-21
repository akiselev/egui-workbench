use crate::{
    ActionId, CommandExecutionId, ContextExpr, ContextStore, NavigationRequest, Notification,
    ServiceRegistry, WorkbenchEffect,
};
use indexmap::IndexMap;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::{
    any::{TypeId, type_name},
    marker::PhantomData,
    sync::Arc,
};
use thiserror::Error;
use uuid::Uuid;

/// A typed semantic command.
///
/// UI controls, shortcuts, agents and programmatic callers should all converge
/// on this type. `Output` is serialized by the erased registry so headless tests
/// and external transports can inspect command results without knowing the Rust
/// type at runtime.
pub struct Command<Args = (), Output = ()> {
    id: &'static str,
    marker: PhantomData<fn(Args) -> Output>,
}

impl<Args, Output> Command<Args, Output> {
    #[must_use]
    pub const fn new(id: &'static str) -> Self {
        Self {
            id,
            marker: PhantomData,
        }
    }

    #[must_use]
    pub const fn id(&self) -> &'static str {
        self.id
    }
}

impl<Args, Output> Copy for Command<Args, Output> {}
impl<Args, Output> Clone for Command<Args, Output> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<Args, Output> std::fmt::Debug for Command<Args, Output> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Command").field(&self.id).finish()
    }
}
impl<Args, Output> PartialEq for Command<Args, Output> {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}
impl<Args, Output> Eq for Command<Args, Output> {}
impl<Args, Output> std::hash::Hash for Command<Args, Output> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        std::hash::Hash::hash(&self.id, state);
    }
}

/// 0.2-compatible name for unit-output commands.
pub type Action<T = ()> = Command<T, ()>;

#[derive(Clone, Debug)]
pub struct CommandMetadata {
    pub title: String,
    pub description: String,
    pub category: String,
    pub icon: Option<String>,
    pub when: ContextExpr,
    pub visible_when: ContextExpr,
    pub dangerous: bool,
}

impl CommandMetadata {
    #[must_use]
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            description: String::new(),
            category: String::new(),
            icon: None,
            when: ContextExpr::Always,
            visible_when: ContextExpr::Always,
            dangerous: false,
        }
    }

    #[must_use]
    pub fn description(mut self, value: impl Into<String>) -> Self {
        self.description = value.into();
        self
    }
    #[must_use]
    pub fn category(mut self, value: impl Into<String>) -> Self {
        self.category = value.into();
        self
    }
    #[must_use]
    pub fn icon(mut self, value: impl Into<String>) -> Self {
        self.icon = Some(value.into());
        self
    }
    #[must_use]
    pub fn when(mut self, expr: ContextExpr) -> Self {
        self.when = expr;
        self
    }
    #[must_use]
    pub fn visible_when(mut self, expr: ContextExpr) -> Self {
        self.visible_when = expr;
        self
    }
    #[must_use]
    pub fn dangerous(mut self, value: bool) -> Self {
        self.dangerous = value;
        self
    }
}

pub type ActionMetadata = CommandMetadata;

#[derive(Clone, Debug)]
pub struct CommandDescriptor {
    pub id: ActionId,
    pub metadata: CommandMetadata,
    pub takes_arguments: bool,
    pub argument_type: &'static str,
    pub output_type: &'static str,
}

pub type ActionDescriptor = CommandDescriptor;

fn new_execution_id() -> CommandExecutionId {
    CommandExecutionId::new(Uuid::new_v4().to_string())
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CommandInvocation {
    #[serde(default = "new_execution_id")]
    pub execution_id: CommandExecutionId,
    pub id: ActionId,
    pub arguments: Value,
    pub source: CommandSource,
}

impl CommandInvocation {
    /// Errors when `arguments` cannot be serialized; the invocation is never dispatched
    /// with substituted `null` arguments.
    ///
    /// # Errors
    /// Returns `serde_json::Error` when `args` cannot be serialized to JSON.
    pub fn new<Args: Serialize, Output>(
        command: Command<Args, Output>,
        arguments: Args,
    ) -> serde_json::Result<Self> {
        Ok(Self {
            execution_id: new_execution_id(),
            id: ActionId::from(command.id()),
            arguments: serde_json::to_value(arguments)?,
            source: CommandSource::Programmatic,
        })
    }

    /// Creates a unit-argument invocation.
    ///
    /// # Errors
    /// Returns `serde_json::Error` if serializing `()` fails (cannot happen in practice).
    pub fn unit<Output>(command: Command<(), Output>) -> serde_json::Result<Self> {
        Self::new(command, ())
    }

    /// Build an invocation from an erased command id and JSON arguments. This is
    /// used by menus, notifications, agents and persisted invocations that no
    /// longer have the typed `Command<Args, Output>` token in hand.
    #[must_use]
    pub fn raw(id: impl Into<ActionId>, arguments: Value) -> Self {
        Self {
            execution_id: new_execution_id(),
            id: id.into(),
            arguments,
            source: CommandSource::Programmatic,
        }
    }

    #[must_use]
    pub fn from_source(mut self, source: CommandSource) -> Self {
        self.source = source;
        self
    }
}

pub type ActionInvocation = CommandInvocation;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CommandSource {
    #[default]
    Programmatic,
    Button,
    Menu,
    ContextMenu,
    Shortcut,
    CommandPalette,
    Agent,
    Event,
    Recovery,
}

pub type ActionSource = CommandSource;

#[derive(Default)]
pub struct CommandContext {
    pub services: ServiceRegistry,
    pub source: CommandSource,
    pub notifications: Vec<Notification>,
    pub follow_up_commands: Vec<CommandInvocation>,
    pub effects: Vec<WorkbenchEffect>,
}

impl CommandContext {
    #[must_use]
    pub fn with_services(services: ServiceRegistry) -> Self {
        Self {
            services,
            ..Self::default()
        }
    }

    /// Resolve a service from this command's service registry.
    ///
    /// # Errors
    ///
    /// Returns an error when the service is not registered, cannot be
    /// initialized, or has an unexpected concrete type.
    pub fn service<T: std::any::Any + Send + Sync>(&self) -> Result<Arc<T>, crate::ServiceError> {
        self.services.resolve::<T>()
    }

    pub fn navigate(&mut self, request: NavigationRequest) {
        self.effects.push(WorkbenchEffect::Navigate(request));
    }

    pub fn notify(&mut self, notification: Notification) {
        self.notifications.push(notification);
    }
    pub fn dispatch(&mut self, invocation: CommandInvocation) {
        self.follow_up_commands.push(invocation);
    }
    pub fn effect(&mut self, effect: WorkbenchEffect) {
        self.effects.push(effect);
    }
}

pub type ActionContext = CommandContext;

#[derive(Debug, Error)]
pub enum CommandError {
    #[error("unknown command: {0}")]
    Unknown(ActionId),
    #[error("command is disabled in the current context: {0}")]
    Disabled(ActionId),
    #[error("invalid arguments for {command}: {message}")]
    InvalidArguments { command: ActionId, message: String },
    #[error("command {command} failed: {message}")]
    Handler { command: ActionId, message: String },
    #[error("command {command} returned an unserializable output: {message}")]
    OutputSerialization { command: ActionId, message: String },
}

pub type ActionError = CommandError;
pub type ActionResult = Result<(), String>;

#[derive(Debug)]
enum HandlerError {
    InvalidArguments(String),
    Handler(String),
    OutputSerialization(String),
}

type Handler<A> =
    Arc<dyn Fn(&mut A, Value, &mut CommandContext) -> Result<Value, HandlerError> + Send + Sync>;

struct CommandEntry<A> {
    descriptor: CommandDescriptor,
    handler: Handler<A>,
}

impl<A> Clone for CommandEntry<A> {
    fn clone(&self) -> Self {
        Self {
            descriptor: self.descriptor.clone(),
            handler: Arc::clone(&self.handler),
        }
    }
}

pub struct CommandRegistry<A> {
    entries: IndexMap<ActionId, CommandEntry<A>>,
}

impl<A> Clone for CommandRegistry<A> {
    fn clone(&self) -> Self {
        Self {
            entries: self.entries.clone(),
        }
    }
}

impl<A> Default for CommandRegistry<A> {
    fn default() -> Self {
        Self {
            entries: IndexMap::new(),
        }
    }
}

impl<A> CommandRegistry<A> {
    pub fn register<Args, Output, F>(
        &mut self,
        command: Command<Args, Output>,
        metadata: CommandMetadata,
        handler: F,
    ) where
        Args: DeserializeOwned + 'static,
        Output: Serialize + 'static,
        F: Fn(&mut A, Args, &mut CommandContext) -> Result<Output, String> + Send + Sync + 'static,
    {
        let id = ActionId::from(command.id());
        let command_id = id.clone();
        let erased = move |app: &mut A, value: Value, cx: &mut CommandContext| {
            let args = serde_json::from_value::<Args>(value).map_err(|error| {
                HandlerError::InvalidArguments(format!(
                    "failed to decode arguments for {command_id}: {error}"
                ))
            })?;
            let output = handler(app, args, cx).map_err(HandlerError::Handler)?;
            serde_json::to_value(output)
                .map_err(|error| HandlerError::OutputSerialization(error.to_string()))
        };

        self.entries.insert(
            id.clone(),
            CommandEntry {
                descriptor: CommandDescriptor {
                    id,
                    metadata,
                    takes_arguments: TypeId::of::<Args>() != TypeId::of::<()>(),
                    argument_type: type_name::<Args>(),
                    output_type: type_name::<Output>(),
                },
                handler: Arc::new(erased),
            },
        );
    }

    #[must_use]
    pub fn descriptor(&self, id: &ActionId) -> Option<&CommandDescriptor> {
        self.entries.get(id).map(|entry| &entry.descriptor)
    }
    pub fn descriptors(&self) -> impl Iterator<Item = &CommandDescriptor> {
        self.entries.values().map(|entry| &entry.descriptor)
    }
    #[must_use]
    pub fn contains(&self, id: &ActionId) -> bool {
        self.entries.contains_key(id)
    }
    pub fn remove(&mut self, id: &ActionId) -> bool {
        self.entries.shift_remove(id).is_some()
    }
    #[must_use]
    pub fn is_enabled(&self, id: &ActionId, contexts: &ContextStore) -> bool {
        self.descriptor(id)
            .is_some_and(|d| contexts.evaluate(&d.metadata.when))
    }
    #[must_use]
    pub fn is_visible(&self, id: &ActionId, contexts: &ContextStore) -> bool {
        self.descriptor(id)
            .is_some_and(|d| contexts.evaluate(&d.metadata.visible_when))
    }

    /// Invoke a registered command in the supplied context.
    ///
    /// # Errors
    ///
    /// Returns an error when the command is unknown or disabled, its arguments
    /// are invalid, its handler fails, or its output cannot be serialized.
    pub fn invoke(
        &self,
        app: &mut A,
        contexts: &ContextStore,
        invocation: CommandInvocation,
        cx: &mut CommandContext,
    ) -> Result<Value, CommandError> {
        let entry = self
            .entries
            .get(&invocation.id)
            .ok_or_else(|| CommandError::Unknown(invocation.id.clone()))?;
        if !contexts.evaluate(&entry.descriptor.metadata.when) {
            return Err(CommandError::Disabled(invocation.id));
        }
        cx.source = invocation.source;
        (entry.handler)(app, invocation.arguments, cx).map_err(|error| match error {
            HandlerError::InvalidArguments(message) => CommandError::InvalidArguments {
                command: invocation.id.clone(),
                message,
            },
            HandlerError::Handler(message) => CommandError::Handler {
                command: invocation.id.clone(),
                message,
            },
            HandlerError::OutputSerialization(message) => CommandError::OutputSerialization {
                command: invocation.id,
                message,
            },
        })
    }
}

pub type ActionRegistry<A> = CommandRegistry<A>;
