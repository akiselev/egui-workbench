use egui_workbench_core::{CommandInvocation, Notification, ServiceRegistry, WorkbenchEffect};
use parking_lot::{Mutex, RwLock};
use std::{
    any::{Any, TypeId, type_name},
    collections::{HashMap, VecDeque},
    fmt,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};
use tokio::sync::broadcast;

struct EventEnvelope {
    sequence: u64,
    type_id: TypeId,
    type_name: &'static str,
    payload: Arc<dyn Any + Send + Sync>,
}

impl Clone for EventEnvelope {
    fn clone(&self) -> Self {
        Self {
            sequence: self.sequence,
            type_id: self.type_id,
            type_name: self.type_name,
            payload: Arc::clone(&self.payload),
        }
    }
}

/// Type-indexed event hub with two delivery paths:
///
/// * a deterministic queued path drained by [`EventRegistry`] on the runtime
///   logic thread;
/// * Tokio broadcast receivers for background services and workers.
///
/// `publish` never calls application callbacks synchronously, preventing
/// re-entrant command/event recursion.
#[derive(Clone)]
pub struct EventHub {
    inner: Arc<EventHubInner>,
}

struct EventHubInner {
    sequence: AtomicU64,
    queue: Mutex<VecDeque<EventEnvelope>>,
    topics: RwLock<HashMap<TypeId, Arc<dyn Any + Send + Sync>>>,
    capacity: usize,
}

impl Default for EventHub {
    fn default() -> Self {
        Self::new(256)
    }
}

impl fmt::Debug for EventHub {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EventHub")
            .field("queued", &self.queued_len())
            .field("topics", &self.inner.topics.read().len())
            .finish()
    }
}

impl EventHub {
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            inner: Arc::new(EventHubInner {
                sequence: AtomicU64::new(0),
                queue: Mutex::new(VecDeque::new()),
                topics: RwLock::new(HashMap::new()),
                capacity: capacity.max(1),
            }),
        }
    }

    pub fn publish<E>(&self, event: E) -> u64
    where
        E: Clone + Send + Sync + 'static,
    {
        let sequence = self.inner.sequence.fetch_add(1, Ordering::Relaxed) + 1;
        let type_id = TypeId::of::<E>();
        let payload: Arc<dyn Any + Send + Sync> = Arc::new(event.clone());
        self.inner.queue.lock().push_back(EventEnvelope {
            sequence,
            type_id,
            type_name: type_name::<E>(),
            payload,
        });
        if let Some(sender) = self.topic_sender::<E>(false) {
            let _ = sender.send(event);
        }
        sequence
    }

    /// Subscribe to typed publications of `E`.
    ///
    /// # Panics
    ///
    /// Panics only if the internally created topic cannot be retrieved.
    #[must_use]
    pub fn subscribe<E>(&self) -> broadcast::Receiver<E>
    where
        E: Clone + Send + Sync + 'static,
    {
        self.topic_sender::<E>(true)
            .expect("topic must exist")
            .subscribe()
    }

    #[must_use]
    pub fn queued_len(&self) -> usize {
        self.inner.queue.lock().len()
    }

    pub fn clear_queued(&self) {
        self.inner.queue.lock().clear();
    }

    fn pop(&self) -> Option<EventEnvelope> {
        self.inner.queue.lock().pop_front()
    }

    fn topic_sender<E>(&self, create: bool) -> Option<Arc<broadcast::Sender<E>>>
    where
        E: Clone + Send + Sync + 'static,
    {
        let type_id = TypeId::of::<E>();
        if let Some(topic) = self.inner.topics.read().get(&type_id).cloned() {
            return Arc::downcast::<broadcast::Sender<E>>(topic).ok();
        }
        if !create {
            return None;
        }
        let mut topics = self.inner.topics.write();
        if let Some(topic) = topics.get(&type_id).cloned() {
            return Arc::downcast::<broadcast::Sender<E>>(topic).ok();
        }
        let (sender, _) = broadcast::channel(self.inner.capacity);
        let sender = Arc::new(sender);
        let erased: Arc<dyn Any + Send + Sync> = sender.clone();
        topics.insert(type_id, erased);
        Some(sender)
    }
}

pub struct EventContext {
    pub services: ServiceRegistry,
    pub follow_up_commands: Vec<CommandInvocation>,
    pub effects: Vec<WorkbenchEffect>,
    pub notifications: Vec<Notification>,
}

impl EventContext {
    #[must_use]
    pub fn new(services: ServiceRegistry) -> Self {
        Self {
            services,
            follow_up_commands: Vec::new(),
            effects: Vec::new(),
            notifications: Vec::new(),
        }
    }

    pub fn dispatch(&mut self, command: CommandInvocation) {
        self.follow_up_commands.push(command);
    }
    pub fn effect(&mut self, effect: WorkbenchEffect) {
        self.effects.push(effect);
    }
    pub fn notify(&mut self, notification: Notification) {
        self.notifications.push(notification);
    }
}

type ErasedEventHandler<A> = Arc<dyn Fn(&mut A, &EventEnvelope, &mut EventContext) + Send + Sync>;

pub struct EventRegistry<A> {
    handlers: HashMap<TypeId, Vec<ErasedEventHandler<A>>>,
    descriptors: HashMap<TypeId, &'static str>,
}

impl<A> Default for EventRegistry<A> {
    fn default() -> Self {
        Self {
            handlers: HashMap::new(),
            descriptors: HashMap::new(),
        }
    }
}

impl<A> EventRegistry<A> {
    pub fn register<E, F>(&mut self, handler: F)
    where
        E: Clone + Send + Sync + 'static,
        F: Fn(&mut A, &E, &mut EventContext) + Send + Sync + 'static,
    {
        let type_id = TypeId::of::<E>();
        self.descriptors.insert(type_id, type_name::<E>());
        self.handlers
            .entry(type_id)
            .or_default()
            .push(Arc::new(move |app, envelope, cx| {
                if let Some(event) = envelope.payload.downcast_ref::<E>() {
                    handler(app, event, cx);
                }
            }));
    }

    #[must_use]
    pub fn event_types(&self) -> Vec<&'static str> {
        let mut values: Vec<_> = self.descriptors.values().copied().collect();
        values.sort_unstable();
        values
    }

    /// Deliver at most `budget` queued events. Returns the number delivered.
    pub fn drain(
        &self,
        hub: &EventHub,
        app: &mut A,
        services: &ServiceRegistry,
        budget: usize,
        mut consume_context: impl FnMut(EventContext),
    ) -> usize {
        let mut delivered = 0;
        while delivered < budget {
            let Some(envelope) = hub.pop() else { break };
            delivered += 1;
            if let Some(handlers) = self.handlers.get(&envelope.type_id) {
                for handler in handlers {
                    let mut cx = EventContext::new(services.clone());
                    handler(app, &envelope, &mut cx);
                    consume_context(cx);
                }
            }
        }
        delivered
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Debug)]
    struct Changed(u32);

    #[test]
    fn publication_is_queued_not_reentrant() {
        let hub = EventHub::default();
        let mut registry = EventRegistry::<u32>::default();
        registry.register::<Changed, _>(|state, event, _| *state += event.0);
        hub.publish(Changed(4));
        let mut state = 1;
        assert_eq!(state, 1);
        assert_eq!(
            registry.drain(&hub, &mut state, &ServiceRegistry::default(), 10, |_| {}),
            1
        );
        assert_eq!(state, 5);
    }
}
