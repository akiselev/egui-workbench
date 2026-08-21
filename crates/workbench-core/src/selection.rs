use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ObjectRef {
    pub kind: String,
    pub id: String,
    pub label: Option<String>,
}

impl ObjectRef {
    #[must_use]
    pub fn new(kind: impl Into<String>, id: impl Into<String>) -> Self {
        Self {
            kind: kind.into(),
            id: id.into(),
            label: None,
        }
    }

    #[must_use]
    pub fn label(mut self, value: impl Into<String>) -> Self {
        self.label = Some(value.into());
        self
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Selection {
    primary: Option<ObjectRef>,
    all: Vec<ObjectRef>,
    revision: u64,
}

impl Selection {
    pub fn set(&mut self, object: ObjectRef) {
        self.primary = Some(object.clone());
        self.all.clear();
        self.all.push(object);
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn set_many(&mut self, objects: Vec<ObjectRef>, primary: Option<ObjectRef>) {
        self.all = objects;
        self.primary = primary
            .filter(|candidate| self.all.contains(candidate))
            .or_else(|| self.all.first().cloned());
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn clear(&mut self) {
        self.primary = None;
        self.all.clear();
        self.revision = self.revision.wrapping_add(1);
    }

    #[must_use]
    pub fn primary(&self) -> Option<&ObjectRef> {
        self.primary.as_ref()
    }
    #[must_use]
    pub fn all(&self) -> &[ObjectRef] {
        &self.all
    }
    #[must_use]
    pub const fn revision(&self) -> u64 {
        self.revision
    }
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }
}
