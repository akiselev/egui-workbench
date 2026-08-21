use parking_lot::RwLock;
use std::{
    fmt,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

struct PropertyInner<T> {
    value: RwLock<T>,
    revision: AtomicU64,
}

pub struct Property<T> {
    inner: Arc<PropertyInner<T>>,
}

impl<T> Clone for Property<T> {
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
        }
    }
}

impl<T: fmt::Debug> fmt::Debug for Property<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Property")
            .field("value", &*self.inner.value.read())
            .field("revision", &self.revision())
            .finish()
    }
}

impl<T> Property<T> {
    #[must_use]
    pub fn new(value: T) -> Self {
        Self {
            inner: Arc::new(PropertyInner {
                value: RwLock::new(value),
                revision: AtomicU64::new(0),
            }),
        }
    }

    #[must_use]
    pub fn revision(&self) -> u64 {
        self.inner.revision.load(Ordering::Relaxed)
    }

    pub fn set(&self, value: T) {
        *self.inner.value.write() = value;
        self.inner.revision.fetch_add(1, Ordering::Relaxed);
    }

    pub fn update<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        let mut value = self.inner.value.write();
        let result = f(&mut value);
        self.inner.revision.fetch_add(1, Ordering::Relaxed);
        result
    }
}

impl<T: Clone> Property<T> {
    #[must_use]
    pub fn get(&self) -> T {
        self.inner.value.read().clone()
    }
}

pub struct Computed<T> {
    compute: Arc<dyn Fn() -> T + Send + Sync>,
}

impl<T> Clone for Computed<T> {
    fn clone(&self) -> Self {
        Self {
            compute: Arc::clone(&self.compute),
        }
    }
}

impl<T> Computed<T> {
    #[must_use]
    pub fn new(f: impl Fn() -> T + Send + Sync + 'static) -> Self {
        Self {
            compute: Arc::new(f),
        }
    }
    #[must_use]
    pub fn get(&self) -> T {
        (self.compute)()
    }
}

#[derive(Clone, Debug)]
pub struct Transition<S> {
    pub from: S,
    pub to: S,
    pub reason: Option<String>,
}

#[derive(Clone, Debug)]
pub struct StateMachine<S> {
    current: S,
    history: Vec<Transition<S>>,
    max_history: usize,
}

impl<S: Clone> StateMachine<S> {
    #[must_use]
    pub fn new(initial: S) -> Self {
        Self {
            current: initial,
            history: Vec::new(),
            max_history: 128,
        }
    }
    #[must_use]
    pub fn current(&self) -> &S {
        &self.current
    }
    pub fn transition(&mut self, next: S, reason: impl Into<Option<String>>) {
        let transition = Transition {
            from: self.current.clone(),
            to: next.clone(),
            reason: reason.into(),
        };
        self.current = next;
        self.history.push(transition);
        if self.history.len() > self.max_history {
            self.history.remove(0);
        }
    }
    pub fn history(&self) -> impl DoubleEndedIterator<Item = &Transition<S>> {
        self.history.iter()
    }
}

/// Borrow-oriented projection into a field of a larger state value.
///
/// `Lens` is intentionally tiny: it gives reusable components a conventional way
/// to read and mutate nested application state without introducing a reactive runtime.
pub struct Lens<S, T> {
    get: fn(&S) -> &T,
    get_mut: fn(&mut S) -> &mut T,
}

impl<S, T> Copy for Lens<S, T> {}
impl<S, T> Clone for Lens<S, T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<S, T> Lens<S, T> {
    #[must_use]
    pub const fn new(get: fn(&S) -> &T, get_mut: fn(&mut S) -> &mut T) -> Self {
        Self { get, get_mut }
    }

    #[must_use]
    pub fn get<'a>(&self, source: &'a S) -> &'a T {
        (self.get)(source)
    }

    pub fn get_mut<'a>(&self, source: &'a mut S) -> &'a mut T {
        (self.get_mut)(source)
    }

    pub fn update<R>(&self, source: &mut S, f: impl FnOnce(&mut T) -> R) -> R {
        f((self.get_mut)(source))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DataState<T, E = String> {
    Idle,
    Loading { previous: Option<T> },
    Ready(T),
    Error { error: E, previous: Option<T> },
}

impl<T, E> DataState<T, E> {
    #[must_use]
    pub fn value(&self) -> Option<&T> {
        match self {
            Self::Loading { previous } | Self::Error { previous, .. } => previous.as_ref(),
            Self::Ready(value) => Some(value),
            Self::Idle => None,
        }
    }

    #[must_use]
    pub const fn is_loading(&self) -> bool {
        matches!(self, Self::Loading { .. })
    }
}

/// Domain-neutral freshness metadata for data whose age/provenance matters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fresh<T> {
    pub value: T,
    pub observed_at_ms: u64,
    pub source: Option<String>,
}

impl<T> Fresh<T> {
    #[must_use]
    pub fn new(value: T, observed_at_ms: u64) -> Self {
        Self {
            value,
            observed_at_ms,
            source: None,
        }
    }

    #[must_use]
    pub fn source(mut self, source: impl Into<String>) -> Self {
        self.source = Some(source.into());
        self
    }

    #[must_use]
    pub fn age_ms(&self, now_ms: u64) -> u64 {
        now_ms.saturating_sub(self.observed_at_ms)
    }

    #[must_use]
    pub fn is_stale(&self, now_ms: u64, max_age_ms: u64) -> bool {
        self.age_ms(now_ms) > max_age_ms
    }
}
