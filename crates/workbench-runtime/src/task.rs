use egui_workbench_core::{TaskId, TaskKind, TaskManager, TaskReporter, TaskScope};
use futures_util::FutureExt;
use parking_lot::{Mutex, RwLock};
use std::{
    collections::HashMap,
    future::Future,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use thiserror::Error;
use tokio::{runtime::Runtime, sync::Semaphore};
use tokio_util::{sync::CancellationToken, task::TaskTracker};

pub trait RepaintSignal: Send + Sync + 'static {
    fn request(&self);
}

#[derive(Default)]
pub struct NoopRepaintSignal;
impl RepaintSignal for NoopRepaintSignal {
    fn request(&self) {}
}

#[derive(Debug, Error)]
pub enum TaskRuntimeError {
    #[error("failed to create Tokio runtime: {0}")]
    Runtime(#[from] std::io::Error),
}

#[derive(Clone, Debug)]
pub struct TaskSpec {
    pub title: String,
    pub cancelable: bool,
    pub scope: TaskScope,
    pub kind: TaskKind,
}

impl TaskSpec {
    #[must_use]
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            cancelable: true,
            scope: TaskScope::Application,
            kind: TaskKind::Async,
        }
    }
    #[must_use]
    pub fn cancelable(mut self, value: bool) -> Self {
        self.cancelable = value;
        self
    }
    #[must_use]
    pub fn scope(mut self, value: TaskScope) -> Self {
        self.scope = value;
        self
    }
    #[must_use]
    pub fn kind(mut self, value: TaskKind) -> Self {
        self.kind = value;
        self
    }
}

#[derive(Clone)]
pub struct TaskContext {
    reporter: TaskReporter,
    cancellation: CancellationToken,
}

impl TaskContext {
    #[must_use]
    pub fn reporter(&self) -> &TaskReporter {
        &self.reporter
    }
    pub fn detail(&self, value: impl Into<String>) {
        self.reporter.detail(value);
    }
    pub fn progress(&self, value: f32) {
        self.reporter.progress(value);
    }
    pub fn indeterminate(&self) {
        self.reporter.indeterminate();
    }
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.cancellation.is_cancelled() || self.reporter.is_cancelled()
    }
    pub async fn cancelled(&self) {
        self.cancellation.cancelled().await;
    }
    #[must_use]
    pub fn cancellation_token(&self) -> CancellationToken {
        self.cancellation.clone()
    }
}

pub struct TaskHandle<T> {
    id: TaskId,
    cancellation: CancellationToken,
    result: Arc<Mutex<Option<Result<T, String>>>>,
    finished: Arc<AtomicBool>,
}

impl<T> Clone for TaskHandle<T> {
    fn clone(&self) -> Self {
        Self {
            id: self.id.clone(),
            cancellation: self.cancellation.clone(),
            result: Arc::clone(&self.result),
            finished: Arc::clone(&self.finished),
        }
    }
}

impl<T> TaskHandle<T> {
    #[must_use]
    pub fn id(&self) -> &TaskId {
        &self.id
    }
    pub fn cancel(&self) {
        self.cancellation.cancel();
    }
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.cancellation.is_cancelled()
    }
    #[must_use]
    pub fn is_finished(&self) -> bool {
        self.finished.load(Ordering::Acquire)
    }
    #[must_use]
    pub fn take_result(&self) -> Option<Result<T, String>> {
        self.result.lock().take()
    }
}

#[derive(Clone, Debug, Default)]
pub enum RestartPolicy {
    #[default]
    Never,
    OnFailure {
        max_retries: usize,
        backoff: Duration,
    },
}

#[derive(Clone)]
pub struct WorkerContext {
    task: TaskContext,
}
impl WorkerContext {
    #[must_use]
    pub fn task(&self) -> &TaskContext {
        &self.task
    }
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.task.is_cancelled()
    }
    pub async fn cancelled(&self) {
        self.task.cancelled().await;
    }
}

/// Which reset-generation of a [`TaskScope`] a task or cancellation belongs to.
///
/// Cancelling a stale generation is a no-op: a scope that was reset (for example a document
/// closed and reopened) must not let old handles cancel the new generation's tasks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ScopeGeneration(pub u64);

#[derive(Clone, Debug)]
struct ScopeEntry {
    token: CancellationToken,
    generation: ScopeGeneration,
}

struct TaskRuntimeInner {
    runtime: Runtime,
    tracker: TaskTracker,
    root: RwLock<ScopeEntry>,
    scopes: RwLock<HashMap<TaskScope, ScopeEntry>>,
    task_tokens: RwLock<HashMap<TaskId, CancellationToken>>,
    cpu_slots: Arc<Semaphore>,
    repaint: Arc<dyn RepaintSignal>,
    manager: TaskManager,
}

/// Structured background execution shared by GUI and headless hosts.
#[derive(Clone)]
pub struct TaskRuntime {
    inner: Arc<TaskRuntimeInner>,
}

impl std::fmt::Debug for TaskRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TaskRuntime")
            .field("tracked", &self.inner.tracker.len())
            .field("running", &self.inner.manager.running_count())
            .finish()
    }
}

impl Default for TaskRuntime {
    fn default() -> Self {
        Self::new(Arc::new(NoopRepaintSignal), default_cpu_limit())
            .expect("Tokio runtime creation failed")
    }
}

impl TaskRuntime {
    /// Create a task runtime with the requested CPU concurrency limit.
    ///
    /// # Errors
    ///
    /// Returns an error when the Tokio runtime cannot be created.
    pub fn new(
        repaint: Arc<dyn RepaintSignal>,
        cpu_limit: usize,
    ) -> Result<Self, TaskRuntimeError> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .thread_name("egui-workbench")
            .build()?;
        Ok(Self {
            inner: Arc::new(TaskRuntimeInner {
                runtime,
                tracker: TaskTracker::new(),
                root: RwLock::new(ScopeEntry {
                    token: CancellationToken::new(),
                    generation: ScopeGeneration::default(),
                }),
                scopes: RwLock::new(HashMap::new()),
                task_tokens: RwLock::new(HashMap::new()),
                cpu_slots: Arc::new(Semaphore::new(cpu_limit.max(1))),
                repaint,
                manager: TaskManager::default(),
            }),
        })
    }

    #[must_use]
    pub fn manager(&self) -> TaskManager {
        self.inner.manager.clone()
    }
    #[must_use]
    pub fn root_token(&self) -> CancellationToken {
        self.inner.root.read().token.clone()
    }
    #[must_use]
    pub fn tracked_count(&self) -> usize {
        self.inner.tracker.len()
    }

    fn entry_for_scope(&self, scope: &TaskScope) -> ScopeEntry {
        if matches!(scope, TaskScope::Application) {
            return self.inner.root.read().clone();
        }
        // Hold the root read lock until the scope lookup/insert is complete so an
        // application reset cannot install a child of the retired root afterward.
        let root = self.inner.root.read();
        if let Some(entry) = self.inner.scopes.read().get(scope) {
            return entry.clone();
        }
        let mut scopes = self.inner.scopes.write();
        scopes
            .entry(scope.clone())
            .or_insert_with(|| ScopeEntry {
                token: root.token.child_token(),
                generation: ScopeGeneration::default(),
            })
            .clone()
    }

    fn token_for_scope(&self, scope: &TaskScope) -> CancellationToken {
        self.entry_for_scope(scope).token
    }

    /// Current reset-generation of `scope`. Tasks spawned now belong to this generation.
    #[must_use]
    pub fn scope_generation(&self, scope: &TaskScope) -> ScopeGeneration {
        self.entry_for_scope(scope).generation
    }

    /// Cancels the current generation of `scope` and starts a new one.
    ///
    /// Returns the generation tasks should use from now on. Cancellation tokens handed out
    /// before the reset stay bound to the retired generation and cannot reach new tasks.
    #[must_use]
    pub fn reset_scope(&self, scope: &TaskScope) -> ScopeGeneration {
        if matches!(scope, TaskScope::Application) {
            let mut root = self.inner.root.write();
            root.token.cancel();
            root.generation.0 = root.generation.0.saturating_add(1);
            root.token = CancellationToken::new();
            let mut scopes = self.inner.scopes.write();
            for entry in scopes.values_mut() {
                entry.token.cancel();
                entry.generation.0 = entry.generation.0.saturating_add(1);
                entry.token = root.token.child_token();
            }
            return root.generation;
        }
        let root = self.inner.root.read();
        let mut scopes = self.inner.scopes.write();
        let entry = scopes.entry(scope.clone()).or_insert_with(|| ScopeEntry {
            token: root.token.child_token(),
            generation: ScopeGeneration::default(),
        });
        entry.token.cancel();
        entry.generation.0 = entry.generation.0.saturating_add(1);
        entry.token = root.token.child_token();
        entry.generation
    }

    /// Cancels `scope`'s tasks only if they still belong to `generation`.
    ///
    /// Returns `false` for a stale generation: the scope was reset since, and its current
    /// tasks must not be cancelled through an outdated handle.
    #[must_use]
    pub fn cancel_scoped(&self, scope: &TaskScope, generation: ScopeGeneration) -> bool {
        let entry = self.entry_for_scope(scope);
        if entry.generation != generation {
            return false;
        }
        entry.token.cancel();
        true
    }

    #[must_use]
    pub fn cancel(&self, id: &TaskId) -> bool {
        let marked = self.inner.manager.cancel(id);
        if let Some(token) = self.inner.task_tokens.read().get(id) {
            token.cancel();
        }
        marked
    }

    /// Cancels the current generation of `scope`. See [`TaskRuntime::reset_scope`] when the
    /// scope should also start a fresh generation.
    pub fn cancel_scope(&self, scope: &TaskScope) {
        if matches!(scope, TaskScope::Application) {
            self.inner.root.read().token.cancel();
            return;
        }
        if let Some(entry) = self.inner.scopes.read().get(scope) {
            entry.token.cancel();
        }
    }

    pub fn spawn_async<T, F, Fut>(&self, spec: TaskSpec, job: F) -> TaskHandle<T>
    where
        T: Send + 'static,
        F: FnOnce(TaskContext) -> Fut + Send + 'static,
        Fut: Future<Output = Result<T, String>> + Send + 'static,
    {
        let reporter = self.inner.manager.create_scoped(
            spec.title,
            spec.cancelable,
            spec.scope.clone(),
            spec.kind,
        );
        let id = reporter.snapshot().id;
        let cancellation = self.token_for_scope(&spec.scope).child_token();
        self.inner
            .task_tokens
            .write()
            .insert(id.clone(), cancellation.clone());
        let result = Arc::new(Mutex::new(None));
        let result_out = Arc::clone(&result);
        let finished = Arc::new(AtomicBool::new(false));
        let finished_out = Arc::clone(&finished);
        let repaint = Arc::clone(&self.inner.repaint);
        let tokens = Arc::clone(&self.inner);
        let task_id = id.clone();
        let task_cancel = cancellation.clone();
        let context = TaskContext {
            reporter: reporter.clone(),
            cancellation: cancellation.clone(),
        };
        self.inner.tracker.spawn_on(
            async move {
                reporter.start();
                let output = tokio::select! {
                    () = task_cancel.cancelled() => Err("cancelled".to_owned()),
                    value = AssertUnwindSafe(job(context)).catch_unwind() => {
                        value.map_err(|payload| panic_message(&*payload)).and_then(|value| value)
                    },
                };
                if task_cancel.is_cancelled() || reporter.is_cancelled() {
                    reporter.cancel();
                } else {
                    match &output {
                        Ok(_) => reporter.succeed(),
                        Err(error) => reporter.fail(error.clone()),
                    }
                }
                *result_out.lock() = Some(output);
                tokens.task_tokens.write().remove(&task_id);
                finished_out.store(true, Ordering::Release);
                repaint.request();
            },
            self.inner.runtime.handle(),
        );
        TaskHandle {
            id,
            cancellation,
            result,
            finished,
        }
    }

    pub fn spawn_blocking<T, F>(&self, mut spec: TaskSpec, job: F) -> TaskHandle<T>
    where
        T: Send + 'static,
        F: FnOnce(TaskContext) -> Result<T, String> + Send + 'static,
    {
        spec.kind = TaskKind::Blocking;
        let reporter = self.inner.manager.create_scoped(
            spec.title,
            spec.cancelable,
            spec.scope.clone(),
            TaskKind::Blocking,
        );
        let id = reporter.snapshot().id;
        let cancellation = self.token_for_scope(&spec.scope).child_token();
        self.inner
            .task_tokens
            .write()
            .insert(id.clone(), cancellation.clone());
        let result = Arc::new(Mutex::new(None));
        let result_out = Arc::clone(&result);
        let finished = Arc::new(AtomicBool::new(false));
        let finished_out = Arc::clone(&finished);
        let repaint = Arc::clone(&self.inner.repaint);
        let inner = Arc::clone(&self.inner);
        let task_id = id.clone();
        let task_cancel = cancellation.clone();
        let context = TaskContext {
            reporter: reporter.clone(),
            cancellation: cancellation.clone(),
        };
        self.inner.tracker.spawn_blocking_on(
            move || {
                reporter.start();
                let output = catch_unwind(AssertUnwindSafe(|| job(context)))
                    .map_err(|payload| panic_message(&*payload))
                    .and_then(|value| value);
                if task_cancel.is_cancelled() || reporter.is_cancelled() {
                    reporter.cancel();
                } else {
                    match &output {
                        Ok(_) => reporter.succeed(),
                        Err(error) => reporter.fail(error.clone()),
                    }
                }
                *result_out.lock() = Some(output);
                inner.task_tokens.write().remove(&task_id);
                finished_out.store(true, Ordering::Release);
                repaint.request();
            },
            self.inner.runtime.handle(),
        );
        TaskHandle {
            id,
            cancellation,
            result,
            finished,
        }
    }

    pub fn spawn_cpu<T, F>(&self, mut spec: TaskSpec, job: F) -> TaskHandle<T>
    where
        T: Send + 'static,
        F: FnOnce(TaskContext) -> Result<T, String> + Send + 'static,
    {
        spec.kind = TaskKind::Cpu;
        let reporter = self.inner.manager.create_scoped(
            spec.title,
            spec.cancelable,
            spec.scope.clone(),
            TaskKind::Cpu,
        );
        let id = reporter.snapshot().id;
        let cancellation = self.token_for_scope(&spec.scope).child_token();
        self.inner
            .task_tokens
            .write()
            .insert(id.clone(), cancellation.clone());
        let result = Arc::new(Mutex::new(None));
        let result_out = Arc::clone(&result);
        let finished = Arc::new(AtomicBool::new(false));
        let finished_out = Arc::clone(&finished);
        let repaint = Arc::clone(&self.inner.repaint);
        let inner = Arc::clone(&self.inner);
        let task_id = id.clone();
        let task_cancel = cancellation.clone();
        let context = TaskContext {
            reporter: reporter.clone(),
            cancellation: cancellation.clone(),
        };
        let semaphore = Arc::clone(&self.inner.cpu_slots);
        self.inner.tracker.spawn_on(
            async move {
                reporter.start();
                let permit = tokio::select! {
                    () = task_cancel.cancelled() => None,
                    permit = semaphore.acquire_owned() => permit.ok(),
                };
                let output = if let Some(_permit) = permit {
                    let join = tokio::task::spawn_blocking(move || {
                        catch_unwind(AssertUnwindSafe(|| job(context)))
                            .map_err(|payload| panic_message(&*payload))
                            .and_then(|value| value)
                    });
                    match join.await {
                        Ok(value) => value,
                        Err(error) => Err(format!("CPU task join failed: {error}")),
                    }
                } else {
                    Err("cancelled".to_owned())
                };
                if task_cancel.is_cancelled() || reporter.is_cancelled() {
                    reporter.cancel();
                } else {
                    match &output {
                        Ok(_) => reporter.succeed(),
                        Err(error) => reporter.fail(error.clone()),
                    }
                }
                *result_out.lock() = Some(output);
                inner.task_tokens.write().remove(&task_id);
                finished_out.store(true, Ordering::Release);
                repaint.request();
            },
            self.inner.runtime.handle(),
        );
        TaskHandle {
            id,
            cancellation,
            result,
            finished,
        }
    }

    /// 0.2 compatibility helper for synchronous jobs.
    pub fn spawn<F>(&self, title: impl Into<String>, cancelable: bool, job: F) -> TaskId
    where
        F: FnOnce(TaskReporter) -> Result<(), String> + Send + 'static,
    {
        let handle = self.spawn_blocking(TaskSpec::new(title).cancelable(cancelable), move |cx| {
            job(cx.reporter().clone())
        });
        handle.id().clone()
    }

    pub fn spawn_worker<F, Fut>(
        &self,
        title: impl Into<String>,
        scope: TaskScope,
        policy: RestartPolicy,
        worker: F,
    ) -> TaskHandle<()>
    where
        F: Fn(WorkerContext) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<(), String>> + Send + 'static,
    {
        let worker = Arc::new(worker);
        self.spawn_async(
            TaskSpec::new(title).scope(scope).kind(TaskKind::Worker),
            move |task| async move {
                let mut retries = 0usize;
                loop {
                    if task.is_cancelled() {
                        return Ok(());
                    }
                    let result = worker(WorkerContext { task: task.clone() }).await;
                    match (result, &policy) {
                        (Ok(()), _) => return Ok(()),
                        (Err(error), RestartPolicy::Never) => return Err(error),
                        (
                            Err(error),
                            RestartPolicy::OnFailure {
                                max_retries,
                                backoff,
                            },
                        ) => {
                            if retries >= *max_retries {
                                return Err(error);
                            }
                            retries += 1;
                            task.detail(format!("restart {retries}/{max_retries}: {error}"));
                            tokio::select! {
                                () = task.cancelled() => return Ok(()),
                                () = tokio::time::sleep(*backoff) => {}
                            }
                        }
                    }
                }
            },
        )
    }

    pub fn block_on<F: Future>(&self, future: F) -> F::Output {
        self.inner.runtime.block_on(future)
    }

    /// Spawns a future onto the runtime without task-tracker bookkeeping.
    ///
    /// Used for short-lived lifecycle hooks whose completion is polled by the caller
    /// instead of being awaited through [`TaskTracker`](tokio_util::task::TaskTracker).
    #[must_use]
    pub fn spawn_detached<F>(&self, future: F) -> tokio::task::JoinHandle<F::Output>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        self.inner.runtime.handle().spawn(future)
    }

    #[must_use]
    pub fn shutdown(&self, timeout: Duration) -> bool {
        self.inner.root.read().token.cancel();
        self.inner.tracker.close();
        self.inner.runtime.block_on(async {
            tokio::time::timeout(timeout, self.inner.tracker.wait())
                .await
                .is_ok()
        })
    }
}

fn default_cpu_limit() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get().saturating_sub(1).max(1))
}

fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(message) = payload.downcast_ref::<&str>() {
        format!("background task panicked: {message}")
    } else if let Some(message) = payload.downcast_ref::<String>() {
        format!("background task panicked: {message}")
    } else {
        "background task panicked".to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    #[test]
    fn async_tasks_return_typed_results() {
        let runtime = TaskRuntime::default();
        let handle = runtime.spawn_async(TaskSpec::new("answer"), |_| async {
            Ok::<_, String>(42u32)
        });
        for _ in 0..100 {
            if let Some(result) = handle.take_result() {
                assert_eq!(result.unwrap(), 42);
                return;
            }
            thread::sleep(Duration::from_millis(5));
        }
        panic!("task did not complete");
    }

    #[test]
    fn panics_and_cancellation_are_terminal() {
        let runtime = TaskRuntime::default();
        let panic_handle = runtime.spawn_async(TaskSpec::new("panic"), |_| async {
            panic!("boom");
            #[allow(unreachable_code)]
            Ok::<(), String>(())
        });
        for _ in 0..100 {
            if panic_handle.is_finished() {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        assert!(
            panic_handle
                .take_result()
                .is_some_and(|result| result.is_err())
        );

        let cancel_handle = runtime.spawn_async(TaskSpec::new("cancel"), |cx| async move {
            cx.cancelled().await;
            Ok::<(), String>(())
        });
        cancel_handle.cancel();
        for _ in 0..100 {
            if cancel_handle.is_finished() {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        assert!(cancel_handle.is_finished());
    }

    #[test]
    fn stale_scope_generation_cannot_cancel_new_tasks() {
        let runtime = TaskRuntime::default();
        let scope = TaskScope::Custom("doc-scope".into());

        // Generation 0: spawn a task that waits for cancellation.
        let gen0 = runtime.scope_generation(&scope);
        let stale_task =
            runtime.spawn_async(TaskSpec::new("old").scope(scope.clone()), |cx| async move {
                cx.cancelled().await;
                Ok::<(), String>(())
            });

        // Reset the scope: the old generation's tasks are cancelled and a new
        // generation begins.
        let gen1 = runtime.reset_scope(&scope);
        assert_eq!(gen0, ScopeGeneration(0));
        assert_eq!(gen1, ScopeGeneration(1));
        for _ in 0..100 {
            if stale_task.is_finished() {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        assert!(stale_task.is_finished(), "reset must retire old tasks");

        // A task spawned after the reset belongs to the new generation.
        let fresh_task =
            runtime.spawn_async(TaskSpec::new("new").scope(scope.clone()), |cx| async move {
                cx.cancelled().await;
                Ok::<(), String>(())
            });
        thread::sleep(Duration::from_millis(20));
        assert!(!fresh_task.is_finished());

        // A stale handle cannot cancel the new generation's tasks...
        assert!(!runtime.cancel_scoped(&scope, gen0));
        thread::sleep(Duration::from_millis(20));
        assert!(!fresh_task.is_finished());

        // ...while cancelling the concrete current generation does.
        assert!(runtime.cancel_scoped(&scope, gen1));
        for _ in 0..100 {
            if fresh_task.is_finished() {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        assert!(fresh_task.is_finished());
    }

    #[test]
    fn application_scope_reset_starts_a_fresh_root_generation() {
        let runtime = TaskRuntime::default();
        let app = TaskScope::Application;
        let document = TaskScope::Custom("document".into());
        let app_gen0 = runtime.scope_generation(&app);
        let document_gen0 = runtime.scope_generation(&document);
        let old_task = runtime.spawn_async(
            TaskSpec::new("old").scope(document.clone()),
            |cx| async move {
                cx.cancelled().await;
                Ok::<(), String>(())
            },
        );

        let app_gen1 = runtime.reset_scope(&app);
        assert_eq!(app_gen1, ScopeGeneration(app_gen0.0 + 1));
        for _ in 0..100 {
            if old_task.is_finished() {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        assert!(old_task.is_finished());

        let document_gen1 = runtime.scope_generation(&document);
        assert_ne!(document_gen1, document_gen0);
        let fresh_task = runtime.spawn_async(
            TaskSpec::new("fresh").scope(document.clone()),
            |cx| async move {
                cx.cancelled().await;
                Ok::<(), String>(())
            },
        );
        thread::sleep(Duration::from_millis(20));
        assert!(!fresh_task.is_finished());
        assert!(!runtime.cancel_scoped(&document, document_gen0));
        assert!(runtime.cancel_scoped(&document, document_gen1));
    }
}
