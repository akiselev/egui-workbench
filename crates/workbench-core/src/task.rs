use crate::{DocumentId, TaskId};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TaskScope {
    #[default]
    Application,
    Workspace(String),
    Document(DocumentId),
    Service(String),
    Custom(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TaskKind {
    #[default]
    Async,
    Blocking,
    Cpu,
    Worker,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TaskState {
    Pending,
    Running,
    Succeeded,
    Failed,
    Cancelled,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TaskSnapshot {
    pub id: TaskId,
    pub title: String,
    pub detail: String,
    pub progress: Option<f32>,
    pub state: TaskState,
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
    pub error: Option<String>,
    pub cancelable: bool,
    #[serde(default)]
    pub scope: TaskScope,
    #[serde(default)]
    pub kind: TaskKind,
}

struct TaskShared {
    snapshot: RwLock<TaskSnapshot>,
    cancelled: AtomicBool,
}

#[derive(Clone)]
pub struct TaskReporter {
    shared: Arc<TaskShared>,
}

impl TaskReporter {
    pub fn start(&self) {
        self.modify_if_active(|s| s.state = TaskState::Running);
    }
    pub fn detail(&self, detail: impl Into<String>) {
        let detail = detail.into();
        self.modify_if_active(|s| s.detail = detail);
    }
    pub fn progress(&self, value: f32) {
        self.modify_if_active(|s| s.progress = Some(value.clamp(0.0, 1.0)));
    }
    pub fn indeterminate(&self) {
        self.modify_if_active(|s| s.progress = None);
    }
    pub fn succeed(&self) {
        self.modify_if_active(|s| {
            s.state = TaskState::Succeeded;
            s.progress = Some(1.0);
        });
    }
    pub fn fail(&self, error: impl Into<String>) {
        let error = error.into();
        self.modify_if_active(|s| {
            s.state = TaskState::Failed;
            s.error = Some(error);
        });
    }
    pub fn cancel(&self) {
        let mut snapshot = self.shared.snapshot.write();
        if matches!(
            snapshot.state,
            TaskState::Succeeded | TaskState::Failed | TaskState::Cancelled
        ) {
            return;
        }
        self.shared.cancelled.store(true, Ordering::Release);
        snapshot.state = TaskState::Cancelled;
        snapshot.updated_at_ms = now_ms();
    }
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.shared.cancelled.load(Ordering::Acquire)
    }
    #[must_use]
    pub fn snapshot(&self) -> TaskSnapshot {
        self.shared.snapshot.read().clone()
    }

    fn modify_if_active(&self, f: impl FnOnce(&mut TaskSnapshot)) {
        let mut snapshot = self.shared.snapshot.write();
        if matches!(
            snapshot.state,
            TaskState::Succeeded | TaskState::Failed | TaskState::Cancelled
        ) {
            return;
        }
        f(&mut snapshot);
        snapshot.updated_at_ms = now_ms();
    }
}

#[derive(Clone, Default)]
pub struct TaskManager {
    tasks: Arc<RwLock<HashMap<TaskId, Arc<TaskShared>>>>,
}

impl TaskManager {
    pub fn create(&self, title: impl Into<String>, cancelable: bool) -> TaskReporter {
        self.create_scoped(title, cancelable, TaskScope::Application, TaskKind::Async)
    }

    pub fn create_scoped(
        &self,
        title: impl Into<String>,
        cancelable: bool,
        scope: TaskScope,
        kind: TaskKind,
    ) -> TaskReporter {
        let now = now_ms();
        let id = TaskId::new(Uuid::new_v4().to_string());
        let shared = Arc::new(TaskShared {
            snapshot: RwLock::new(TaskSnapshot {
                id: id.clone(),
                title: title.into(),
                detail: String::new(),
                progress: None,
                state: TaskState::Pending,
                created_at_ms: now,
                updated_at_ms: now,
                error: None,
                cancelable,
                scope,
                kind,
            }),
            cancelled: AtomicBool::new(false),
        });
        self.tasks.write().insert(id, Arc::clone(&shared));
        TaskReporter { shared }
    }

    #[must_use]
    pub fn snapshots(&self) -> Vec<TaskSnapshot> {
        let mut items: Vec<_> = self
            .tasks
            .read()
            .values()
            .map(|t| t.snapshot.read().clone())
            .collect();
        items.sort_by_key(|task| std::cmp::Reverse(task.updated_at_ms));
        items
    }

    #[must_use]
    pub fn running_count(&self) -> usize {
        self.tasks
            .read()
            .values()
            .filter(|task| {
                matches!(
                    task.snapshot.read().state,
                    TaskState::Pending | TaskState::Running
                )
            })
            .count()
    }

    #[must_use]
    pub fn cancel(&self, id: &TaskId) -> bool {
        let task = self.tasks.read().get(id).cloned();
        if let Some(task) = task {
            let mut snapshot = task.snapshot.write();
            if snapshot.cancelable
                && matches!(snapshot.state, TaskState::Pending | TaskState::Running)
            {
                task.cancelled.store(true, Ordering::Release);
                snapshot.state = TaskState::Cancelled;
                snapshot.updated_at_ms = now_ms();
                return true;
            }
        }
        false
    }

    pub fn prune_finished(&self, keep: usize) {
        let mut tasks = self.tasks.write();
        let mut finished: Vec<_> = tasks
            .iter()
            .filter(|(_, task)| {
                !matches!(
                    task.snapshot.read().state,
                    TaskState::Pending | TaskState::Running
                )
            })
            .map(|(id, task)| (id.clone(), task.snapshot.read().updated_at_ms))
            .collect();
        finished.sort_by_key(|(_, updated)| std::cmp::Reverse(*updated));
        for (id, _) in finished.into_iter().skip(keep) {
            tasks.remove(&id);
        }
    }
}
