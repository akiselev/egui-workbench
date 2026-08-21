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
    /// The single stop hook currently running. Hooks are intentionally serialized so a
    /// dependent finishes stopping before its dependencies are touched.
    stop_in_flight: Option<InFlightStop>,
    stop_context: Option<LifecycleContext>,
    stop_errors: Vec<LifecycleError>,
    stop_begun: bool,
}

struct InFlightStop {
    type_id: TypeId,
    service: &'static str,
    handle: tokio::task::JoinHandle<Result<(), String>>,
}

/// Polls a tokio `JoinHandle` once with a no-op waker; returns its result when finished.
fn try_join<T>(
    handle: &mut tokio::task::JoinHandle<T>,
) -> Option<std::result::Result<T, tokio::task::JoinError>> {
    use std::task::Poll;
    let waker = std::task::Waker::noop();
    let mut cx = std::task::Context::from_waker(waker);
    match std::pin::Pin::new(handle).poll(&mut cx) {
        Poll::Ready(result) => Some(result),
        Poll::Pending => None,
    }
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
            stop_in_flight: None,
            stop_context: None,
            stop_errors: Vec::new(),
            stop_begun: false,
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
    pub fn start_all(&mut self, cx: &LifecycleContext) -> Result<(), LifecycleError> {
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
                    self.rollback(cx);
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
                self.rollback(cx);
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
                self.rollback(cx);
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

    pub fn stop_all(&mut self, cx: &LifecycleContext) -> Vec<LifecycleError> {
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

    /// Whether [`ManagedServiceHost::begin_stop`] has been called for this shutdown.
    #[must_use]
    pub fn stop_begun(&self) -> bool {
        self.stop_begun
    }

    /// Begins stopping all managed services without blocking the caller.
    ///
    /// Each stop hook is spawned onto the runtime; completion is observed through
    /// [`ManagedServiceHost::poll_stop`] so the frame thread never blocks on hook futures.
    /// The stop order is reverse start order.
    pub fn begin_stop(&mut self, cx: &LifecycleContext) {
        if self.stop_begun {
            return;
        }
        self.stop_begun = true;
        self.stop_context = Some(cx.clone());
        self.begin_next_stop();
    }

    fn begin_next_stop(&mut self) {
        let cx = self
            .stop_context
            .as_ref()
            .expect("stop context missing after begin_stop")
            .clone();
        while let Some(index) = self.started_order.pop() {
            let entry = &self.catalog.entries[index];
            let type_id = entry.type_id;
            let service = entry.type_name;
            self.set_state(type_id, ServiceLifecycleState::Stopping, None);
            match &entry.stop {
                Some(stop) => {
                    let future = stop(cx.clone());
                    self.stop_in_flight = Some(InFlightStop {
                        type_id,
                        service,
                        handle: cx.tasks.spawn_detached(future),
                    });
                    return;
                }
                None => self.set_state(type_id, ServiceLifecycleState::Stopped, None),
            }
        }
    }

    /// Returns `Some(errors)` once every in-flight stop hook has settled.
    #[must_use]
    pub fn poll_stop(&mut self) -> Option<Vec<LifecycleError>> {
        if !self.stop_begun {
            return None;
        }
        if let Some(stop) = self.stop_in_flight.as_mut() {
            let result = try_join(&mut stop.handle)?;
            let stop = self.stop_in_flight.take()?;
            match result {
                Ok(Ok(())) => {
                    self.set_state(stop.type_id, ServiceLifecycleState::Stopped, None);
                }
                Ok(Err(message)) => {
                    self.set_state(
                        stop.type_id,
                        ServiceLifecycleState::Failed,
                        Some(message.clone()),
                    );
                    self.stop_errors.push(LifecycleError::Hook {
                        service: stop.service,
                        phase: "stop",
                        message,
                    });
                }
                Err(join_error) => {
                    let message = join_error.to_string();
                    self.set_state(
                        stop.type_id,
                        ServiceLifecycleState::Failed,
                        Some(message.clone()),
                    );
                    self.stop_errors.push(LifecycleError::Hook {
                        service: stop.service,
                        phase: "stop",
                        message,
                    });
                }
            }
            self.begin_next_stop();
        }
        if self.stop_in_flight.is_none() && self.started_order.is_empty() {
            self.stop_context = None;
            Some(std::mem::take(&mut self.stop_errors))
        } else {
            None
        }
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
        let _ = self.stop_all(cx);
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
        host.start_all(&cx).unwrap();
        assert_eq!(&*order.lock().unwrap(), &["db:start", "index:start"]);
        host.begin_stop(&cx);
        // Stop hooks run detached; poll until both settle without blocking.
        let errors = loop {
            if let Some(errors) = host.poll_stop() {
                break errors;
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        assert!(errors.is_empty());
        assert_eq!(
            &*order.lock().unwrap(),
            &["db:start", "index:start", "index:stop", "db:stop"]
        );
    }

    #[test]
    fn stop_polling_never_blocks_the_frame_thread() {
        let services = ServiceRegistry::default();
        let database = services.insert(Database);
        let mut catalog = ManagedServiceCatalog::default();
        let gate = Arc::new(Mutex::new(false));
        let hook_gate = Arc::clone(&gate);
        let _registration = catalog.register(database).stop(move |_, _| {
            let gate = Arc::clone(&hook_gate);
            async move {
                // Hold the hook open until the polling thread releases it.
                loop {
                    if *gate.lock().unwrap() {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
                Ok(())
            }
        });
        let cx = context(services);
        let mut host = ManagedServiceHost::new(catalog);
        host.start_all(&cx).unwrap();
        host.begin_stop(&cx);

        // The first poll observes the still-running hook and returns immediately.
        assert!(host.poll_stop().is_none());

        *gate.lock().unwrap() = true;
        let errors = loop {
            if let Some(errors) = host.poll_stop() {
                break errors;
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        assert!(errors.is_empty());
    }

    #[test]
    fn stop_errors_survive_until_later_hooks_finish() {
        let services = ServiceRegistry::default();
        let database = services.insert(Database);
        let index = services.insert(Index);
        let gate = Arc::new(AtomicBool::new(false));
        let mut catalog = ManagedServiceCatalog::default();
        let wait_gate = Arc::clone(&gate);
        let _registration = catalog.register(database).stop(move |_, _| {
            let gate = Arc::clone(&wait_gate);
            async move {
                while !gate.load(Ordering::Acquire) {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
                Ok(())
            }
        });
        let _registration = catalog
            .register(index)
            .depends_on::<Database>()
            .stop(|_, _| async { Err("index stop failed".into()) });
        let cx = context(services);
        let mut host = ManagedServiceHost::new(catalog);
        host.start_all(&cx).unwrap();
        host.begin_stop(&cx);

        for _ in 0..100 {
            assert!(host.poll_stop().is_none());
            if host.snapshots().iter().any(|snapshot| {
                snapshot.type_name == type_name::<Index>()
                    && snapshot.state == ServiceLifecycleState::Failed
            }) {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        gate.store(true, Ordering::Release);
        let errors = loop {
            if let Some(errors) = host.poll_stop() {
                break errors;
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(errors.len(), 1);
        assert!(errors[0].to_string().contains("index stop failed"));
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
            host.start_all(&context(services)),
            Err(LifecycleError::MissingDependency { .. })
        ));
        assert!(!called.load(Ordering::SeqCst));
    }
}
