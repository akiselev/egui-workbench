use crate::{PaneInstanceId, PaneKind};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PaneRef {
    pub kind: PaneKind,
    pub instance: PaneInstanceId,
}

impl PaneRef {
    #[must_use]
    pub fn singleton(kind: impl Into<PaneKind>) -> Self {
        let kind = kind.into();
        Self {
            instance: PaneInstanceId::new(kind.as_str()),
            kind,
        }
    }

    #[must_use]
    pub fn new(kind: impl Into<PaneKind>, instance: impl Into<PaneInstanceId>) -> Self {
        Self {
            kind: kind.into(),
            instance: instance.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NavigationRequest {
    Open(PaneRef),
    Focus(PaneRef),
    Close(PaneRef),
    Back,
    Forward,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct NavigationHistory {
    back: Vec<PaneRef>,
    current: Option<PaneRef>,
    forward: Vec<PaneRef>,
}

impl NavigationHistory {
    pub fn visit(&mut self, pane: PaneRef) {
        if self.current.as_ref() == Some(&pane) {
            return;
        }
        if let Some(current) = self.current.replace(pane) {
            self.back.push(current);
        }
        self.forward.clear();
    }

    pub fn back(&mut self) -> Option<PaneRef> {
        let previous = self.back.pop()?;
        if let Some(current) = self.current.replace(previous.clone()) {
            self.forward.push(current);
        }
        Some(previous)
    }

    pub fn forward(&mut self) -> Option<PaneRef> {
        let next = self.forward.pop()?;
        if let Some(current) = self.current.replace(next.clone()) {
            self.back.push(current);
        }
        Some(next)
    }

    #[must_use]
    pub fn current(&self) -> Option<&PaneRef> {
        self.current.as_ref()
    }
    #[must_use]
    pub fn can_back(&self) -> bool {
        !self.back.is_empty()
    }
    #[must_use]
    pub fn can_forward(&self) -> bool {
        !self.forward.is_empty()
    }
}
