use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::{
    collections::HashMap,
    marker::PhantomData,
    ops::{BitAnd, BitOr, Not},
};

#[derive(Clone, Copy, Debug)]
pub struct ContextKey<T> {
    name: &'static str,
    marker: PhantomData<fn() -> T>,
}

impl<T> ContextKey<T> {
    #[must_use]
    pub const fn new(name: &'static str) -> Self {
        Self {
            name,
            marker: PhantomData,
        }
    }

    #[must_use]
    pub const fn name(self) -> &'static str {
        self.name
    }

    #[must_use]
    pub fn exists(self) -> ContextExpr {
        ContextExpr::Exists(self.name.to_owned())
    }

    #[must_use]
    pub fn missing(self) -> ContextExpr {
        !self.exists()
    }
}

impl<T: Serialize> ContextKey<T> {
    #[must_use]
    pub fn eq(self, value: T) -> ContextExpr {
        ContextExpr::Equals(
            self.name.to_owned(),
            serde_json::to_value(value).unwrap_or(Value::Null),
        )
    }

    #[must_use]
    pub fn ne(self, value: T) -> ContextExpr {
        !self.eq(value)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ContextExpr {
    Always,
    Never,
    Exists(String),
    Equals(String, Value),
    Not(Box<ContextExpr>),
    And(Vec<ContextExpr>),
    Or(Vec<ContextExpr>),
}

impl Default for ContextExpr {
    fn default() -> Self {
        Self::Always
    }
}

impl ContextExpr {
    #[must_use]
    pub fn all(items: impl IntoIterator<Item = Self>) -> Self {
        Self::And(items.into_iter().collect())
    }

    #[must_use]
    pub fn any(items: impl IntoIterator<Item = Self>) -> Self {
        Self::Or(items.into_iter().collect())
    }
}

impl BitAnd for ContextExpr {
    type Output = ContextExpr;

    fn bitand(self, rhs: Self) -> Self::Output {
        match (self, rhs) {
            (Self::And(mut a), Self::And(b)) => {
                a.extend(b);
                Self::And(a)
            }
            (Self::And(mut a), b) => {
                a.push(b);
                Self::And(a)
            }
            (a, Self::And(mut b)) => {
                b.insert(0, a);
                Self::And(b)
            }
            (a, b) => Self::And(vec![a, b]),
        }
    }
}

impl BitOr for ContextExpr {
    type Output = ContextExpr;

    fn bitor(self, rhs: Self) -> Self::Output {
        match (self, rhs) {
            (Self::Or(mut a), Self::Or(b)) => {
                a.extend(b);
                Self::Or(a)
            }
            (Self::Or(mut a), b) => {
                a.push(b);
                Self::Or(a)
            }
            (a, Self::Or(mut b)) => {
                b.insert(0, a);
                Self::Or(b)
            }
            (a, b) => Self::Or(vec![a, b]),
        }
    }
}

impl Not for ContextExpr {
    type Output = ContextExpr;

    fn not(self) -> Self::Output {
        Self::Not(Box::new(self))
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ContextStore {
    values: HashMap<String, Value>,
}

impl ContextStore {
    pub fn set<T: Serialize>(&mut self, key: ContextKey<T>, value: T) {
        if let Ok(value) = serde_json::to_value(value) {
            self.values.insert(key.name().to_owned(), value);
        }
    }

    pub fn set_value(&mut self, key: impl Into<String>, value: Value) {
        self.values.insert(key.into(), value);
    }

    pub fn remove<T>(&mut self, key: ContextKey<T>) {
        self.values.remove(key.name());
    }

    #[must_use]
    pub fn contains<T>(&self, key: ContextKey<T>) -> bool {
        self.values.contains_key(key.name())
    }

    pub fn get<T: DeserializeOwned>(&self, key: ContextKey<T>) -> Option<T> {
        self.values
            .get(key.name())
            .cloned()
            .and_then(|v| serde_json::from_value(v).ok())
    }

    #[must_use]
    pub fn value(&self, key: &str) -> Option<&Value> {
        self.values.get(key)
    }

    #[must_use]
    pub fn evaluate(&self, expr: &ContextExpr) -> bool {
        match expr {
            ContextExpr::Always => true,
            ContextExpr::Never => false,
            ContextExpr::Exists(key) => self.values.get(key).is_some_and(|v| !v.is_null()),
            ContextExpr::Equals(key, expected) => self.values.get(key) == Some(expected),
            ContextExpr::Not(inner) => !self.evaluate(inner),
            ContextExpr::And(items) => items.iter().all(|item| self.evaluate(item)),
            ContextExpr::Or(items) => items.iter().any(|item| self.evaluate(item)),
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &Value)> {
        self.values.iter().map(|(k, v)| (k.as_str(), v))
    }
}

pub mod builtin {
    use super::ContextKey;

    pub const ACTIVE_PANE: ContextKey<String> = ContextKey::new("workbench.activePane");
    pub const ACTIVE_ACTIVITY: ContextKey<String> = ContextKey::new("workbench.activeActivity");
    pub const HAS_SELECTION: ContextKey<bool> = ContextKey::new("workbench.hasSelection");
    pub const SELECTION_KIND: ContextKey<String> = ContextKey::new("workbench.selectionKind");
    pub const SAFE_MODE: ContextKey<bool> = ContextKey::new("workbench.safeMode");
    pub const COMMAND_PALETTE_OPEN: ContextKey<bool> =
        ContextKey::new("workbench.commandPaletteOpen");
    pub const TEXT_INPUT_FOCUSED: ContextKey<bool> = ContextKey::new("workbench.textInputFocused");
    pub const BACKGROUND_TASKS: ContextKey<u64> = ContextKey::new("workbench.backgroundTasks");
    pub const DIRTY_DOCUMENTS: ContextKey<u64> = ContextKey::new("workbench.dirtyDocuments");
}
