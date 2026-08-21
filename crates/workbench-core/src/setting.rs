use crate::SettingId;
use indexmap::IndexMap;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::marker::PhantomData;

#[derive(Clone, Copy, Debug)]
pub struct Setting<T> {
    key: &'static str,
    marker: PhantomData<fn() -> T>,
}

impl<T> Setting<T> {
    #[must_use]
    pub const fn new(key: &'static str) -> Self {
        Self {
            key,
            marker: PhantomData,
        }
    }

    #[must_use]
    pub const fn key(self) -> &'static str {
        self.key
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SettingScope {
    User,
    Workspace,
    #[default]
    Session,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SettingDescriptor {
    pub id: SettingId,
    pub title: String,
    pub description: String,
    pub category: String,
    pub scope: SettingScope,
    pub default: Value,
}

impl SettingDescriptor {
    #[must_use]
    pub fn typed<T: Serialize>(setting: Setting<T>, title: impl Into<String>, default: T) -> Self {
        Self {
            id: SettingId::from(setting.key()),
            title: title.into(),
            description: String::new(),
            category: String::new(),
            scope: SettingScope::User,
            default: serde_json::to_value(default).unwrap_or(Value::Null),
        }
    }

    #[must_use]
    pub fn description(mut self, value: impl Into<String>) -> Self {
        self.description = value.into();
        self
    }
    #[must_use]
    pub fn category(mut self, value: impl Into<String>) -> Self {
        self.category = value.into();
        self
    }
    #[must_use]
    pub fn scope(mut self, value: SettingScope) -> Self {
        self.scope = value;
        self
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SettingStore {
    values: IndexMap<SettingId, Value>,
}

impl SettingStore {
    pub fn set<T: Serialize>(&mut self, setting: Setting<T>, value: T) {
        if let Ok(value) = serde_json::to_value(value) {
            self.values.insert(SettingId::from(setting.key()), value);
        }
    }

    #[must_use]
    pub fn get<T: DeserializeOwned>(&self, setting: Setting<T>) -> Option<T> {
        self.values
            .get(&SettingId::from(setting.key()))
            .cloned()
            .and_then(|value| serde_json::from_value(value).ok())
    }

    pub fn get_or<T: DeserializeOwned>(
        &self,
        setting: Setting<T>,
        fallback: impl FnOnce() -> T,
    ) -> T {
        self.get(setting).unwrap_or_else(fallback)
    }

    pub fn set_value(&mut self, id: impl Into<SettingId>, value: Value) {
        self.values.insert(id.into(), value);
    }
    #[must_use]
    pub fn value(&self, id: &SettingId) -> Option<&Value> {
        self.values.get(id)
    }
    pub fn iter(&self) -> impl Iterator<Item = (&SettingId, &Value)> {
        self.values.iter()
    }
    pub fn retain(&mut self, mut predicate: impl FnMut(&SettingId, &Value) -> bool) {
        self.values.retain(|id, value| predicate(id, value));
    }
}
