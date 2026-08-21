use crate::{Action, ActionId, ActionInvocation, ActionSource, NotificationId};
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NotificationKind {
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NotificationAction {
    pub title: String,
    pub action_id: ActionId,
    #[serde(default)]
    pub arguments: serde_json::Value,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Notification {
    pub id: NotificationId,
    pub kind: NotificationKind,
    pub title: String,
    pub message: String,
    pub created_at_ms: u64,
    pub persistent: bool,
    pub dismissed: bool,
    pub actions: Vec<NotificationAction>,
}

impl Notification {
    #[must_use]
    pub fn new(
        kind: NotificationKind,
        title: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            id: NotificationId::new(Uuid::new_v4().to_string()),
            kind,
            title: title.into(),
            message: message.into(),
            created_at_ms: now_ms(),
            persistent: false,
            dismissed: false,
            actions: Vec::new(),
        }
    }

    #[must_use]
    pub fn persistent(mut self, value: bool) -> Self {
        self.persistent = value;
        self
    }
    #[must_use]
    pub fn action(mut self, title: impl Into<String>, action_id: impl Into<ActionId>) -> Self {
        self.actions.push(NotificationAction {
            title: title.into(),
            action_id: action_id.into(),
            arguments: serde_json::Value::Null,
        });
        self
    }

    /// Attach a typed semantic action to this notification.
    ///
    /// Errors when `args` cannot be serialized; the action is not attached in that case.
    ///
    /// # Errors
    /// Returns `serde_json::Error` when `args` cannot be serialized to JSON.
    pub fn typed_action<T: Serialize>(
        mut self,
        title: impl Into<String>,
        action: Action<T>,
        args: T,
    ) -> serde_json::Result<Self> {
        let invocation = ActionInvocation::new(action, args)?.from_source(ActionSource::Button);
        self.actions.push(NotificationAction {
            title: title.into(),
            action_id: invocation.id,
            arguments: invocation.arguments,
        });
        Ok(self)
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct NotificationCenter {
    notifications: Vec<Notification>,
}

impl NotificationCenter {
    pub fn push(&mut self, notification: Notification) -> NotificationId {
        let id = notification.id.clone();
        self.notifications.push(notification);
        id
    }
    pub fn dismiss(&mut self, id: &NotificationId) {
        if let Some(item) = self.notifications.iter_mut().find(|n| &n.id == id) {
            item.dismissed = true;
        }
    }
    pub fn clear_dismissed(&mut self) {
        self.notifications.retain(|n| !n.dismissed);
    }
    #[must_use]
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &Notification> {
        self.notifications.iter()
    }
    pub fn active(&self) -> impl Iterator<Item = &Notification> {
        self.notifications.iter().filter(|n| !n.dismissed)
    }
    #[must_use]
    pub fn unread_count(&self) -> usize {
        self.notifications.iter().filter(|n| !n.dismissed).count()
    }
}
