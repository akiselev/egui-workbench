use crate::{EventHub, TaskRuntime};
use egui_workbench_core::ServiceRegistry;
use parking_lot::RwLock;
use serde::Serialize;
use std::{
    any::{TypeId, type_name},
    collections::{HashMap, HashSet},
    future::Future,
    marker::PhantomData,
    pin::Pin,
    sync::Arc,
    time::Duration,
};
use thiserror::Error;
use tokio_util::sync::CancellationToken;

type LifecycleFuture = Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'static>>;
type LifecycleHook = Arc<dyn Fn(LifecycleContext) -> LifecycleFuture + Send + Sync>;
type HealthHook = Arc<dyn Fn() -> Result<(), String> + Send + Sync>;

#[derive(Clone)]
pub struct LifecycleContext {
    pub services: ServiceRegistry,
    pub tasks: TaskRuntime,
    pub events: EventHub,
    pub cancellation: CancellationToken,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum ServiceLifecycleState {
    Registered,
    Starting,
    Ready,
    Stopping,
    Stopped,
    Failed,
}

#[derive(Clone, Debug, Serialize)]
pub struct ManagedServiceSnapshot {
    pub type_name: &'static str,
    pub dependencies: Vec<&'static str>,
    pub state: ServiceLifecycleState,
    pub error: Option<String>,
    pub eager: bool,
}

struct ManagedServiceEntry {
    type_id: TypeId,
    type_name: &'static str,
    dependencies: Vec<(TypeId, &'static str)>,
    eager: bool,
    start: Option<LifecycleHook>,
    stop: Option<LifecycleHook>,
    health: Option<HealthHook>,
}

#[derive(Debug, Error)]
pub enum LifecycleError {
    #[error("managed-service dependency cycle: {0}")]
    DependencyGraph(String),
    #[error("managed service {service} depends on unregistered service {dependency}")]
    MissingDependency {
        service: &'static str,
        dependency: &'static str,
    },
    #[error("managed service {service} failed during {phase}: {message}")]
    Hook {
        service: &'static str,
        phase: &'static str,
        message: String,
    },
}

#[derive(Default)]
pub struct ManagedServiceCatalog {
    entries: Vec<ManagedServiceEntry>,
}

impl ManagedServiceCatalog {
    pub fn register<T: Send + Sync + 'static>(
        &mut self,
        service: Arc<T>,
    ) -> ManagedServiceRegistration<'_, T> {
        let type_id = TypeId::of::<T>();
        self.entries.retain(|entry| entry.type_id != type_id);
        self.entries.push(ManagedServiceEntry {
            type_id,
            type_name: type_name::<T>(),
            dependencies: Vec::new(),
            eager: true,
            start: None,
            stop: None,
            health: None,
        });
        let index = self.entries.len() - 1;
        ManagedServiceRegistration {
            catalog: self,
            index,
            service,
            marker: PhantomData,
        }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

pub struct ManagedServiceRegistration<'a, T> {
    catalog: &'a mut ManagedServiceCatalog,
    index: usize,
    service: Arc<T>,
    marker: PhantomData<T>,
}

impl<T: Send + Sync + 'static> ManagedServiceRegistration<'_, T> {
    #[must_use]
    pub fn depends_on<U: Send + Sync + 'static>(self) -> Self {
        let dep = (TypeId::of::<U>(), type_name::<U>());
        if !self.catalog.entries[self.index]
            .dependencies
            .iter()
            .any(|(id, _)| *id == dep.0)
        {
            self.catalog.entries[self.index].dependencies.push(dep);
        }
        self
    }

    #[must_use]
    pub fn eager(self) -> Self {
        self.catalog.entries[self.index].eager = true;
        self
    }

    #[must_use]
    pub fn start<F, Fut>(self, hook: F) -> Self
    where
        F: Fn(Arc<T>, LifecycleContext) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<(), String>> + Send + 'static,
    {
        let service = Arc::clone(&self.service);
        self.catalog.entries[self.index].start =
            Some(Arc::new(move |cx| Box::pin(hook(Arc::clone(&service), cx))));
        self
    }

    #[must_use]
    pub fn stop<F, Fut>(self, hook: F) -> Self
    where
        F: Fn(Arc<T>, LifecycleContext) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<(), String>> + Send + 'static,
    {
        let service = Arc::clone(&self.service);
        self.catalog.entries[self.index].stop =
            Some(Arc::new(move |cx| Box::pin(hook(Arc::clone(&service), cx))));
        self
    }

    #[must_use]
    pub fn health<F>(self, hook: F) -> Self
    where
        F: Fn(Arc<T>) -> Result<(), String> + Send + Sync + 'static,
    {
        let service = Arc::clone(&self.service);
        self.catalog.entries[self.index].health =
            Some(Arc::new(move || hook(Arc::clone(&service))));
        self
    }
}

pub struct ManagedServiceHost {
    catalog: ManagedServiceCatalog,
    states: Arc<RwLock<HashMap<TypeId, ManagedServiceSnapshot>>>,
    started_order: Vec<usize>,
}

impl ManagedServiceHost {
    #[must_use]
    pub fn new(catalog: ManagedServiceCatalog) -> Self {
        let states = catalog
            .entries
            .iter()
            .map(|entry| {
                (
                    entry.type_id,
                    ManagedServiceSnapshot {
                        type_name: entry.type_name,
                        dependencies: entry.dependencies.iter().map(|(_, name)| *name).collect(),
                        state: ServiceLifecycleState::Registered,
                        error: None,
                        eager: entry.eager,
                    },
                )
            })
            .collect();
        Self {
            catalog,
            states: Arc::new(RwLock::new(states)),
            started_order: Vec::new(),
        }
    }

    #[must_use]
    pub fn snapshots(&self) -> Vec<ManagedServiceSnapshot> {
        let mut values: Vec<_> = self.states.read().values().cloned().collect();
        values.sort_by_key(|value| value.type_name);
        values
    }

    /// Start all managed services in dependency order.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid dependency graphs, missing dependencies, or failed hooks.
    pub fn start_all(&mut self, cx: LifecycleContext) -> Result<(), LifecycleError> {
        let order = topo_order(&self.catalog.entries)?;
        for index in order {
            let (type_id, service_name, dependencies, start, health) = {
                let entry = &self.catalog.entries[index];
                (
                    entry.type_id,
                    entry.type_name,
                    entry.dependencies.clone(),
                    entry.start.clone(),
                    entry.health.clone(),
                )
            };
            for (dependency, dependency_name) in dependencies {
                if !cx.services.contains_type_id(dependency) {
                    self.set_state(
                        type_id,
                        ServiceLifecycleState::Failed,
                        Some(format!("missing dependency {dependency_name}")),
                    );
                    self.rollback(&cx);
                    return Err(LifecycleError::MissingDependency {
                        service: service_name,
                        dependency: dependency_name,
                    });
                }
            }
            self.set_state(type_id, ServiceLifecycleState::Starting, None);
            if let Some(start) = start
                && let Err(message) = cx.tasks.block_on(start(cx.clone()))
            {
                self.set_state(
                    type_id,
                    ServiceLifecycleState::Failed,
                    Some(message.clone()),
                );
                self.rollback(&cx);
                return Err(LifecycleError::Hook {
                    service: service_name,
                    phase: "start",
                    message,
                });
            }
            if let Some(health) = health
                && let Err(message) = health()
            {
                self.set_state(
                    type_id,
                    ServiceLifecycleState::Failed,
                    Some(message.clone()),
                );
                self.rollback(&cx);
                return Err(LifecycleError::Hook {
                    service: service_name,
                    phase: "health",
                    message,
                });
            }
            self.set_state(type_id, ServiceLifecycleState::Ready, None);
            self.started_order.push(index);
        }
        Ok(())
    }

    pub fn stop_all(&mut self, cx: LifecycleContext) -> Vec<LifecycleError> {
        let mut errors = Vec::new();
        while let Some(index) = self.started_order.pop() {
            let entry = &self.catalog.entries[index];
            self.set_state(entry.type_id, ServiceLifecycleState::Stopping, None);
            if let Some(stop) = &entry.stop
                && let Err(message) = cx.tasks.block_on(stop(cx.clone()))
            {
                self.set_state(
                    entry.type_id,
                    ServiceLifecycleState::Failed,
                    Some(message.clone()),
                );
                errors.push(LifecycleError::Hook {
                    service: entry.type_name,
                    phase: "stop",
                    message,
                });
                continue;
            }
            self.set_state(entry.type_id, ServiceLifecycleState::Stopped, None);
        }
        errors
    }

    #[must_use]
    pub fn health_check(&self) -> Vec<LifecycleError> {
        let mut errors = Vec::new();
        for entry in &self.catalog.entries {
            if let Some(health) = &entry.health
                && let Err(message) = health()
            {
                errors.push(LifecycleError::Hook {
                    service: entry.type_name,
                    phase: "health",
                    message,
                });
            }
        }
        errors
    }

    fn rollback(&mut self, cx: &LifecycleContext) {
        let _ = self.stop_all(cx.clone());
    }

    fn set_state(&self, id: TypeId, state: ServiceLifecycleState, error: Option<String>) {
        if let Some(snapshot) = self.states.write().get_mut(&id) {
            snapshot.state = state;
            snapshot.error = error;
        }
    }
}

fn topo_order(entries: &[ManagedServiceEntry]) -> Result<Vec<usize>, LifecycleError> {
    fn visit(
        index: usize,
        entries: &[ManagedServiceEntry],
        managed: &HashMap<TypeId, usize>,
        permanent: &mut HashSet<usize>,
        temporary: &mut HashSet<usize>,
        output: &mut Vec<usize>,
    ) -> Result<(), LifecycleError> {
        if permanent.contains(&index) {
            return Ok(());
        }
        if !temporary.insert(index) {
            return Err(LifecycleError::DependencyGraph(format!(
                "cycle includes {}",
                entries[index].type_name
            )));
        }
        for (dependency, _) in &entries[index].dependencies {
            if let Some(dep_index) = managed.get(dependency).copied() {
                visit(dep_index, entries, managed, permanent, temporary, output)?;
            }
            // Ordinary (unmanaged) dependencies do not participate in ordering;
            // `start_all` validates their registration before invoking hooks.
        }
        temporary.remove(&index);
        permanent.insert(index);
        output.push(index);
        Ok(())
    }

    let managed: HashMap<_, _> = entries
        .iter()
        .enumerate()
        .map(|(index, entry)| (entry.type_id, index))
        .collect();
    let mut permanent = HashSet::new();
    let mut temporary = HashSet::new();
    let mut output = Vec::new();

    for index in 0..entries.len() {
        visit(
            index,
            entries,
            &managed,
            &mut permanent,
            &mut temporary,
            &mut output,
        )?;
    }
    Ok(output)
}

pub const DEFAULT_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NoopRepaintSignal;
    use std::sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    };

    #[derive(Default)]
    struct Database;
    #[derive(Default)]
    struct Index;
    struct Missing;

    fn context(services: ServiceRegistry) -> LifecycleContext {
        let tasks = TaskRuntime::new(Arc::new(NoopRepaintSignal), 1).unwrap();
        LifecycleContext {
            services,
            events: EventHub::default(),
            cancellation: tasks.root_token(),
            tasks,
        }
    }

    #[test]
    fn starts_in_dependency_order_and_stops_in_reverse() {
        let services = ServiceRegistry::default();
        let database = services.insert(Database);
        let index = services.insert(Index);
        let order = Arc::new(Mutex::new(Vec::<&'static str>::new()));
        let mut catalog = ManagedServiceCatalog::default();
        let started = Arc::clone(&order);
        let _registration = catalog
            .register(database)
            .start(move |_, _| {
                let started = Arc::clone(&started);
                async move {
                    started.lock().unwrap().push("db:start");
                    Ok(())
                }
            })
            .stop({
                let order = Arc::clone(&order);
                move |_, _| {
                    let order = Arc::clone(&order);
                    async move {
                        order.lock().unwrap().push("db:stop");
                        Ok(())
                    }
                }
            });
        let started = Arc::clone(&order);
        let _registration = catalog
            .register(index)
            .depends_on::<Database>()
            .start(move |_, _| {
                let started = Arc::clone(&started);
                async move {
                    started.lock().unwrap().push("index:start");
                    Ok(())
                }
            })
            .stop({
                let order = Arc::clone(&order);
                move |_, _| {
                    let order = Arc::clone(&order);
                    async move {
                        order.lock().unwrap().push("index:stop");
                        Ok(())
                    }
                }
            });
        let cx = context(services);
        let mut host = ManagedServiceHost::new(catalog);
        host.start_all(cx.clone()).unwrap();
        assert_eq!(&*order.lock().unwrap(), &["db:start", "index:start"]);
        assert!(host.stop_all(cx).is_empty());
        assert_eq!(
            &*order.lock().unwrap(),
            &["db:start", "index:start", "index:stop", "db:stop"]
        );
    }

    #[test]
    fn missing_dependencies_fail_before_start_hook() {
        let services = ServiceRegistry::default();
        let service = services.insert(Database);
        let called = Arc::new(AtomicBool::new(false));
        let marker = Arc::clone(&called);
        let mut catalog = ManagedServiceCatalog::default();
        let _registration = catalog
            .register(service)
            .depends_on::<Missing>()
            .start(move |_, _| {
                marker.store(true, Ordering::SeqCst);
                async { Ok(()) }
            });
        let mut host = ManagedServiceHost::new(catalog);
        assert!(matches!(
            host.start_all(context(services)),
            Err(LifecycleError::MissingDependency { .. })
        ));
        assert!(!called.load(Ordering::SeqCst));
    }
}
