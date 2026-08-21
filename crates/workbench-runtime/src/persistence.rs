use parking_lot::RwLock;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::fmt::Write as _;
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};
use thiserror::Error;
use uuid::Uuid;

#[derive(Debug, Error)]
pub enum PersistenceError {
    #[error("persistence I/O failed for {key}: {message}")]
    Io { key: String, message: String },
    #[error("persistence serialization failed: {0}")]
    Serialization(String),
    #[error("no migration from schema {from} while loading {key}; target schema is {target}")]
    MissingMigration { key: String, from: u32, target: u32 },
    #[error("stored schema {stored} for {key} is newer than supported schema {supported}")]
    NewerSchema {
        key: String,
        stored: u32,
        supported: u32,
    },
    #[error("migration {from}->{to} failed for {key}: {message}")]
    Migration {
        key: String,
        from: u32,
        to: u32,
        message: String,
    },
}

/// Durable key/value substrate used for versioned runtime/application state.
///
/// Backends deal only in bytes. Schema/version policy lives in [`VersionedStore`].
pub trait PersistenceBackend: Send + Sync + 'static {
    /// Load bytes stored under `key`.
    ///
    /// # Errors
    ///
    /// Returns an error when the backend cannot read the value.
    fn load(&self, key: &str) -> Result<Option<Vec<u8>>, PersistenceError>;
    /// Atomically store bytes under `key`.
    ///
    /// # Errors
    ///
    /// Returns an error when the backend cannot persist the value.
    fn store_atomic(&self, key: &str, bytes: &[u8]) -> Result<(), PersistenceError>;
    /// Remove the value stored under `key`.
    ///
    /// # Errors
    ///
    /// Returns an error when the backend cannot remove the value.
    fn remove(&self, key: &str) -> Result<(), PersistenceError>;
}

#[derive(Clone, Default)]
pub struct MemoryPersistenceBackend {
    values: Arc<RwLock<HashMap<String, Vec<u8>>>>,
}

impl PersistenceBackend for MemoryPersistenceBackend {
    fn load(&self, key: &str) -> Result<Option<Vec<u8>>, PersistenceError> {
        Ok(self.values.read().get(key).cloned())
    }

    fn store_atomic(&self, key: &str, bytes: &[u8]) -> Result<(), PersistenceError> {
        self.values.write().insert(key.to_owned(), bytes.to_vec());
        Ok(())
    }

    fn remove(&self, key: &str) -> Result<(), PersistenceError> {
        self.values.write().remove(key);
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct FilePersistenceBackend {
    root: PathBuf,
}

impl FilePersistenceBackend {
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    fn path_for(&self, key: &str) -> PathBuf {
        // Preserve logical namespaces without allowing traversal or lossy key
        // collisions. Unsafe UTF-8 bytes are percent-encoded per component.
        let mut path = self.root.clone();
        for component in key.split('/') {
            let encoded = encode_component(component);
            path.push(encoded);
        }
        path
    }
}

fn encode_component(component: &str) -> String {
    if component.is_empty() {
        return "%00".to_owned();
    }
    let mut encoded = String::with_capacity(component.len());
    for byte in component.as_bytes() {
        let safe = byte.is_ascii_alphanumeric() || matches!(*byte, b'-' | b'_');
        if safe {
            encoded.push(char::from(*byte));
        } else {
            write!(&mut encoded, "%{byte:02X}").expect("writing to a String cannot fail");
        }
    }
    encoded
}

impl PersistenceBackend for FilePersistenceBackend {
    fn load(&self, key: &str) -> Result<Option<Vec<u8>>, PersistenceError> {
        let path = self.path_for(key);
        match fs::read(path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(PersistenceError::Io {
                key: key.to_owned(),
                message: error.to_string(),
            }),
        }
    }

    fn store_atomic(&self, key: &str, bytes: &[u8]) -> Result<(), PersistenceError> {
        let path = self.path_for(key);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|error| PersistenceError::Io {
                key: key.to_owned(),
                message: error.to_string(),
            })?;
        }
        let parent = path.parent().unwrap_or_else(|| Path::new("."));
        let tmp = parent.join(format!(".workbench-{}.tmp", Uuid::new_v4()));
        fs::write(&tmp, bytes).map_err(|error| PersistenceError::Io {
            key: key.to_owned(),
            message: error.to_string(),
        })?;
        if let Err(error) = fs::rename(&tmp, &path) {
            let _ = fs::remove_file(&tmp);
            return Err(PersistenceError::Io {
                key: key.to_owned(),
                message: error.to_string(),
            });
        }
        Ok(())
    }

    fn remove(&self, key: &str) -> Result<(), PersistenceError> {
        let path = self.path_for(key);
        match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(PersistenceError::Io {
                key: key.to_owned(),
                message: error.to_string(),
            }),
        }
    }
}

type Migration = Arc<dyn Fn(Value) -> Result<Value, String> + Send + Sync>;

/// Ordered single-step JSON migrations. Register `N -> N + 1`; the store walks
/// every intermediate schema so migrations remain reviewable and testable.
#[derive(Clone, Default)]
pub struct MigrationRegistry {
    steps: Arc<RwLock<BTreeMap<u32, Migration>>>,
}

impl MigrationRegistry {
    pub fn register<F>(&self, from_schema: u32, migration: F)
    where
        F: Fn(Value) -> Result<Value, String> + Send + Sync + 'static,
    {
        self.steps.write().insert(from_schema, Arc::new(migration));
    }

    fn migrate(
        &self,
        key: &str,
        mut schema: u32,
        target: u32,
        mut value: Value,
    ) -> Result<Value, PersistenceError> {
        if schema > target {
            return Err(PersistenceError::NewerSchema {
                key: key.to_owned(),
                stored: schema,
                supported: target,
            });
        }
        while schema < target {
            let step = self.steps.read().get(&schema).cloned().ok_or_else(|| {
                PersistenceError::MissingMigration {
                    key: key.to_owned(),
                    from: schema,
                    target,
                }
            })?;
            let to = schema + 1;
            value = step(value).map_err(|message| PersistenceError::Migration {
                key: key.to_owned(),
                from: schema,
                to,
                message,
            })?;
            schema = to;
        }
        Ok(value)
    }
}

#[derive(Serialize, Deserialize)]
struct VersionedEnvelope {
    schema_version: u32,
    value: Value,
}

/// Schema-aware JSON store over any atomic byte backend.
#[derive(Clone)]
pub struct VersionedStore {
    backend: Arc<dyn PersistenceBackend>,
}

impl VersionedStore {
    #[must_use]
    pub fn new<B: PersistenceBackend>(backend: B) -> Self {
        Self {
            backend: Arc::new(backend),
        }
    }

    #[must_use]
    pub fn from_arc(backend: Arc<dyn PersistenceBackend>) -> Self {
        Self { backend }
    }

    /// Load and migrate a versioned value.
    ///
    /// # Errors
    ///
    /// Returns an error when loading, decoding, migration, or deserialization fails.
    pub fn load<T: DeserializeOwned>(
        &self,
        key: &str,
        target_schema: u32,
        migrations: &MigrationRegistry,
    ) -> Result<Option<T>, PersistenceError> {
        let Some(bytes) = self.backend.load(key)? else {
            return Ok(None);
        };
        let envelope: VersionedEnvelope = serde_json::from_slice(&bytes)
            .map_err(|error| PersistenceError::Serialization(error.to_string()))?;
        let value =
            migrations.migrate(key, envelope.schema_version, target_schema, envelope.value)?;
        serde_json::from_value(value)
            .map(Some)
            .map_err(|error| PersistenceError::Serialization(error.to_string()))
    }

    /// Serialize and atomically save a versioned value.
    ///
    /// # Errors
    ///
    /// Returns an error when serialization or persistence fails.
    pub fn save<T: Serialize>(
        &self,
        key: &str,
        schema_version: u32,
        value: &T,
    ) -> Result<(), PersistenceError> {
        let value = serde_json::to_value(value)
            .map_err(|error| PersistenceError::Serialization(error.to_string()))?;
        let bytes = serde_json::to_vec_pretty(&VersionedEnvelope {
            schema_version,
            value,
        })
        .map_err(|error| PersistenceError::Serialization(error.to_string()))?;
        self.backend.store_atomic(key, &bytes)
    }

    /// Remove a persisted value.
    ///
    /// # Errors
    ///
    /// Returns an error when the backend cannot remove the value.
    pub fn remove(&self, key: &str) -> Result<(), PersistenceError> {
        self.backend.remove(key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Serialize, Deserialize, PartialEq)]
    struct Current {
        name: String,
        count: u64,
    }

    #[test]
    fn versioned_store_runs_ordered_migrations() {
        let store = VersionedStore::new(MemoryPersistenceBackend::default());
        store
            .save("state", 1, &serde_json::json!({ "name": "demo" }))
            .unwrap();
        let migrations = MigrationRegistry::default();
        migrations.register(1, |mut value| {
            value
                .as_object_mut()
                .unwrap()
                .insert("count".into(), Value::from(7));
            Ok(value)
        });
        let restored: Current = store.load("state", 2, &migrations).unwrap().unwrap();
        assert_eq!(
            restored,
            Current {
                name: "demo".into(),
                count: 7
            }
        );
    }
}
