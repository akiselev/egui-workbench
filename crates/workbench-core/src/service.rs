use crate::DocumentId;
use parking_lot::{ReentrantMutex, RwLock};
use serde::{Deserialize, Serialize};
use std::{
    any::{Any, TypeId, type_name},
    cell::RefCell,
    collections::HashMap,
    fmt,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};
use thiserror::Error;

type ErasedService = Arc<dyn Any + Send + Sync>;
type ErasedFactory =
    Arc<dyn Fn(&ServiceRegistry) -> Result<ErasedService, ServiceError> + Send + Sync + 'static>;

thread_local! {
    static RESOLUTION_STACK: RefCell<Vec<(usize, TypeId, &'static str)>> = const { RefCell::new(Vec::new()) };
}

struct PopResolution;

impl Drop for PopResolution {
    fn drop(&mut self) {
        RESOLUTION_STACK.with(|stack| {
            stack.borrow_mut().pop();
        });
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ServiceScope {
    #[default]
    Application,
    Workspace(String),
    Window(String),
    Document(DocumentId),
    Custom(String),
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum ServiceError {
    #[error("service is not registered: {0}")]
    NotRegistered(&'static str),
    #[error("service factory dependency cycle: {0}")]
    DependencyCycle(String),
    #[error("service factory failed for {service}: {message}")]
    Factory {
        service: &'static str,
        message: String,
    },
    #[error("registered service has an unexpected concrete type: {0}")]
    TypeMismatch(&'static str),
    #[error("service scope is sealed: {0:?}")]
    Sealed(ServiceScope),
}

impl ServiceError {
    pub fn factory<T: Any>(error: impl fmt::Display) -> Self {
        Self::Factory {
            service: type_name::<T>(),
            message: error.to_string(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ServiceDescriptor {
    pub type_name: &'static str,
    pub scope: ServiceScope,
    pub inherited: bool,
    pub factory: bool,
    pub initialized: bool,
    pub error: Option<String>,
}

enum ServiceSource {
    Instance(ErasedService),
    Factory {
        factory: ErasedFactory,
        value: OnceLock<Result<ErasedService, ServiceError>>,
    },
}

struct ServiceSlot {
    type_name: &'static str,
    source: ServiceSource,
}

struct RegistryInner {
    services: RwLock<HashMap<TypeId, Arc<ServiceSlot>>>,
    factory_lock: ReentrantMutex<()>,
    sealed: AtomicBool,
    scope: ServiceScope,
}

/// Thread-safe hierarchical type-indexed service container.
///
/// Resolution checks the local scope first and then walks toward the application
/// scope. Child scopes can shadow parent services. A scope can be sealed after
/// bootstrap so runtime code cannot silently replace initialized dependencies.
#[derive(Clone)]
pub struct ServiceRegistry {
    inner: Arc<RegistryInner>,
    parent: Option<Arc<ServiceRegistry>>,
}

impl Default for ServiceRegistry {
    fn default() -> Self {
        Self::new(ServiceScope::Application)
    }
}

impl fmt::Debug for ServiceRegistry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServiceRegistry")
            .field("scope", &self.scope())
            .field("sealed", &self.is_sealed())
            .field("services", &self.descriptors())
            .finish()
    }
}

impl ServiceRegistry {
    #[must_use]
    pub fn new(scope: ServiceScope) -> Self {
        Self {
            inner: Arc::new(RegistryInner {
                services: RwLock::new(HashMap::new()),
                factory_lock: ReentrantMutex::new(()),
                sealed: AtomicBool::new(false),
                scope,
            }),
            parent: None,
        }
    }

    #[must_use]
    pub fn child(&self, scope: ServiceScope) -> Self {
        Self {
            inner: Arc::new(RegistryInner {
                services: RwLock::new(HashMap::new()),
                factory_lock: ReentrantMutex::new(()),
                sealed: AtomicBool::new(false),
                scope,
            }),
            parent: Some(Arc::new(self.clone())),
        }
    }

    #[must_use]
    pub fn scope(&self) -> ServiceScope {
        self.inner.scope.clone()
    }
    #[must_use]
    pub fn is_sealed(&self) -> bool {
        self.inner.sealed.load(Ordering::Acquire)
    }
    pub fn seal(&self) {
        self.inner.sealed.store(true, Ordering::Release);
    }

    fn ensure_mutable(&self) -> Result<(), ServiceError> {
        if self.is_sealed() {
            Err(ServiceError::Sealed(self.scope()))
        } else {
            Ok(())
        }
    }

    /// Register a concrete service.
    ///
    /// # Errors
    ///
    /// Returns [`ServiceError::Sealed`] if this registry is sealed.
    pub fn try_insert<T: Any + Send + Sync>(&self, service: T) -> Result<Arc<T>, ServiceError> {
        let service = Arc::new(service);
        self.try_insert_arc(Arc::clone(&service))?;
        Ok(service)
    }

    /// Register a concrete service. Panics if this scope was sealed; callers that
    /// mutate scopes dynamically should use [`Self::try_insert`].
    ///
    /// # Panics
    ///
    /// Panics if this registry is sealed.
    pub fn insert<T: Any + Send + Sync>(&self, service: T) -> Arc<T> {
        self.try_insert(service)
            .unwrap_or_else(|error| panic!("{error}"))
    }

    /// Register a shared concrete service.
    ///
    /// # Errors
    ///
    /// Returns [`ServiceError::Sealed`] if this registry is sealed.
    pub fn try_insert_arc<T: Any + Send + Sync>(
        &self,
        service: Arc<T>,
    ) -> Result<(), ServiceError> {
        self.ensure_mutable()?;
        let _factory_guard = self.inner.factory_lock.lock();
        let erased: ErasedService = service;
        self.inner.services.write().insert(
            TypeId::of::<T>(),
            Arc::new(ServiceSlot {
                type_name: type_name::<T>(),
                source: ServiceSource::Instance(erased),
            }),
        );
        Ok(())
    }

    /// Register a shared concrete service.
    ///
    /// # Panics
    ///
    /// Panics if this registry is sealed.
    pub fn insert_arc<T: Any + Send + Sync>(&self, service: Arc<T>) {
        self.try_insert_arc(service)
            .unwrap_or_else(|error| panic!("{error}"));
    }

    /// Register a lazily initialized service factory.
    ///
    /// # Errors
    ///
    /// Returns [`ServiceError::Sealed`] if this registry is sealed.
    pub fn try_insert_factory<T, F>(&self, factory: F) -> Result<(), ServiceError>
    where
        T: Any + Send + Sync,
        F: Fn(&ServiceRegistry) -> Result<T, ServiceError> + Send + Sync + 'static,
    {
        let erased = move |services: &ServiceRegistry| {
            let value = factory(services)?;
            let value: ErasedService = Arc::new(value);
            Ok(value)
        };
        self.try_insert_erased_factory::<T>(Arc::new(erased))
    }

    /// Register a lazily initialized service factory.
    ///
    /// # Panics
    ///
    /// Panics if this registry is sealed.
    pub fn insert_factory<T, F>(&self, factory: F)
    where
        T: Any + Send + Sync,
        F: Fn(&ServiceRegistry) -> Result<T, ServiceError> + Send + Sync + 'static,
    {
        self.try_insert_factory(factory)
            .unwrap_or_else(|error| panic!("{error}"));
    }

    pub fn insert_factory_infallible<T, F>(&self, factory: F)
    where
        T: Any + Send + Sync,
        F: Fn(&ServiceRegistry) -> T + Send + Sync + 'static,
    {
        self.insert_factory(move |services| Ok(factory(services)));
    }

    fn try_insert_erased_factory<T: Any + Send + Sync>(
        &self,
        factory: ErasedFactory,
    ) -> Result<(), ServiceError> {
        self.ensure_mutable()?;
        let _factory_guard = self.inner.factory_lock.lock();
        self.inner.services.write().insert(
            TypeId::of::<T>(),
            Arc::new(ServiceSlot {
                type_name: type_name::<T>(),
                source: ServiceSource::Factory {
                    factory,
                    value: OnceLock::new(),
                },
            }),
        );
        Ok(())
    }

    /// Resolve a service from this registry or one of its parents.
    ///
    /// # Errors
    ///
    /// Returns an error when the service is not registered, a dependency cycle
    /// is detected, its factory fails, or its concrete type is unexpected.
    pub fn resolve<T: Any + Send + Sync>(&self) -> Result<Arc<T>, ServiceError> {
        let id = TypeId::of::<T>();
        let requested_name = type_name::<T>();
        let slot = self.inner.services.read().get(&id).cloned();
        let Some(slot) = slot else {
            return self
                .parent
                .as_ref()
                .map_or(Err(ServiceError::NotRegistered(requested_name)), |parent| {
                    parent.resolve::<T>()
                });
        };

        let registry_id = Arc::as_ptr(&self.inner) as usize;
        let erased = match &slot.source {
            ServiceSource::Instance(service) => Arc::clone(service),
            ServiceSource::Factory { factory, value } => {
                if let Some(cached) = value.get() {
                    cached.clone()?
                } else {
                    let _factory_guard = self.inner.factory_lock.lock();
                    if let Some(cached) = value.get() {
                        cached.clone()?
                    } else {
                        let cycle = RESOLUTION_STACK.with(|stack| {
                            let stack = stack.borrow();
                            stack
                                .iter()
                                .position(|(registry, entry, _)| {
                                    *registry == registry_id && *entry == id
                                })
                                .map(|start| {
                                    let mut names: Vec<_> = stack[start..]
                                        .iter()
                                        .filter(|(registry, _, _)| *registry == registry_id)
                                        .map(|(_, _, name)| *name)
                                        .collect();
                                    names.push(slot.type_name);
                                    names.join(" -> ")
                                })
                        });
                        if let Some(path) = cycle {
                            return Err(ServiceError::DependencyCycle(path));
                        }

                        RESOLUTION_STACK.with(|stack| {
                            stack.borrow_mut().push((registry_id, id, slot.type_name));
                        });
                        let _pop = PopResolution;
                        value.get_or_init(|| factory(self)).clone()?
                    }
                }
            }
        };
        Arc::downcast::<T>(erased).map_err(|_| ServiceError::TypeMismatch(requested_name))
    }

    #[must_use]
    pub fn get<T: Any + Send + Sync>(&self) -> Option<Arc<T>> {
        self.resolve::<T>().ok()
    }

    #[must_use]
    pub fn contains<T: Any + Send + Sync>(&self) -> bool {
        self.inner.services.read().contains_key(&TypeId::of::<T>())
            || self.parent.as_ref().is_some_and(|p| p.contains::<T>())
    }

    #[must_use]
    pub fn contains_type_id(&self, id: TypeId) -> bool {
        self.inner.services.read().contains_key(&id)
            || self
                .parent
                .as_ref()
                .is_some_and(|parent| parent.contains_type_id(id))
    }

    #[must_use]
    pub fn is_initialized<T: Any + Send + Sync>(&self) -> bool {
        if let Some(slot) = self.inner.services.read().get(&TypeId::of::<T>()) {
            return match &slot.source {
                ServiceSource::Instance(_) => true,
                ServiceSource::Factory { value, .. } => value.get().is_some_and(Result::is_ok),
            };
        }
        self.parent
            .as_ref()
            .is_some_and(|p| p.is_initialized::<T>())
    }

    /// Remove a locally registered service.
    ///
    /// # Errors
    ///
    /// Returns [`ServiceError::Sealed`] if this registry is sealed.
    pub fn try_remove<T: Any + Send + Sync>(&self) -> Result<bool, ServiceError> {
        self.ensure_mutable()?;
        let _factory_guard = self.inner.factory_lock.lock();
        Ok(self
            .inner
            .services
            .write()
            .remove(&TypeId::of::<T>())
            .is_some())
    }

    /// Remove a locally registered service, returning whether it was present.
    ///
    /// # Panics
    ///
    /// Panics if this registry is sealed.
    #[must_use]
    pub fn remove<T: Any + Send + Sync>(&self) -> bool {
        self.try_remove::<T>()
            .unwrap_or_else(|error| panic!("{error}"))
    }

    #[must_use]
    pub fn descriptors(&self) -> Vec<ServiceDescriptor> {
        let mut descriptors: Vec<_> = self
            .inner
            .services
            .read()
            .values()
            .map(|slot| {
                let (factory, initialized, error) = match &slot.source {
                    ServiceSource::Instance(_) => (false, true, None),
                    ServiceSource::Factory { value, .. } => match value.get() {
                        None => (true, false, None),
                        Some(Ok(_)) => (true, true, None),
                        Some(Err(error)) => (true, false, Some(error.to_string())),
                    },
                };
                ServiceDescriptor {
                    type_name: slot.type_name,
                    scope: self.scope(),
                    inherited: false,
                    factory,
                    initialized,
                    error,
                }
            })
            .collect();
        if let Some(parent) = &self.parent {
            descriptors.extend(parent.descriptors().into_iter().map(|mut descriptor| {
                descriptor.inherited = true;
                descriptor
            }));
        }
        descriptors.sort_by(|a, b| {
            a.type_name
                .cmp(b.type_name)
                .then_with(|| a.inherited.cmp(&b.inherited))
        });
        descriptors
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[derive(Debug, PartialEq, Eq)]
    struct Config(u32);
    #[derive(Debug, PartialEq, Eq)]
    struct Client(u32);

    #[test]
    fn direct_and_factory_services_resolve() {
        let services = ServiceRegistry::default();
        services.insert(Config(21));
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&calls);
        services.insert_factory::<Client, _>(move |services| {
            counter.fetch_add(1, Ordering::SeqCst);
            Ok(Client(services.resolve::<Config>()?.0 * 2))
        });
        assert_eq!(services.resolve::<Client>().unwrap().0, 42);
        assert_eq!(services.resolve::<Client>().unwrap().0, 42);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn child_scopes_shadow_and_fall_back() {
        let root = ServiceRegistry::default();
        root.insert(Config(1));
        let child = root.child(ServiceScope::Workspace("alpha".into()));
        assert_eq!(child.resolve::<Config>().unwrap().0, 1);
        child.insert(Config(2));
        assert_eq!(child.resolve::<Config>().unwrap().0, 2);
        assert_eq!(root.resolve::<Config>().unwrap().0, 1);
    }

    #[test]
    fn sealed_scope_rejects_mutation() {
        let services = ServiceRegistry::default();
        services.seal();
        assert!(matches!(
            services.try_insert(Config(1)),
            Err(ServiceError::Sealed(_))
        ));
    }

    #[test]
    fn factory_cycles_are_reported() {
        #[derive(Debug)]
        struct A;
        #[derive(Debug)]
        struct B;
        let services = ServiceRegistry::default();
        services.insert_factory::<A, _>(|services| {
            let _ = services.resolve::<B>()?;
            Ok(A)
        });
        services.insert_factory::<B, _>(|services| {
            let _ = services.resolve::<A>()?;
            Ok(B)
        });
        assert!(matches!(
            services.resolve::<A>(),
            Err(ServiceError::DependencyCycle(_))
        ));
    }
}
