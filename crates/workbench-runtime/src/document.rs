use crate::{EventHub, TaskRuntime, TaskSpec};
use egui_workbench_core::{DocumentId, TaskScope};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    any::Any,
    collections::HashMap,
    future::Future,
    marker::PhantomData,
    path::{Path, PathBuf},
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};
use thiserror::Error;
use uuid::Uuid;

pub type ResourceFuture<T> =
    Pin<Box<dyn Future<Output = Result<T, ResourceError>> + Send + 'static>>;
pub type ErasedDocument = Arc<dyn Any + Send + Sync>;
type MemoryResources = HashMap<DocumentUri, (Vec<u8>, u64)>;

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct DocumentUri(pub String);

impl DocumentUri {
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
    #[must_use]
    pub fn scheme(&self) -> &str {
        self.0
            .split_once("://")
            .map_or("file", |(scheme, _)| scheme)
    }
    #[must_use]
    pub fn file(path: impl AsRef<Path>) -> Self {
        Self(format!("file://{}", path.as_ref().to_string_lossy()))
    }
    #[must_use]
    pub fn file_path(&self) -> Option<PathBuf> {
        self.0.strip_prefix("file://").map(PathBuf::from)
    }
}

impl std::fmt::Display for DocumentUri {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct DocumentKind(pub String);
impl DocumentKind {
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
impl From<&str> for DocumentKind {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}
impl From<String> for DocumentKind {
    fn from(value: String) -> Self {
        Self(value)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceRevision(pub String);

#[derive(Clone, Debug)]
pub struct ResourceSnapshot {
    pub bytes: Vec<u8>,
    pub revision: Option<ResourceRevision>,
}

#[derive(Debug, Error)]
pub enum ResourceError {
    #[error("resource not found: {0}")]
    NotFound(DocumentUri),
    #[error("resource conflict at {uri}; current revision is {current:?}")]
    Conflict {
        uri: DocumentUri,
        current: Option<ResourceRevision>,
    },
    #[error("resource I/O failed for {uri}: {message}")]
    Io { uri: DocumentUri, message: String },
    #[error("unsupported URI: {0}")]
    Unsupported(DocumentUri),
}

pub trait ResourceProvider: Send + Sync + 'static {
    fn scheme(&self) -> &'static str;
    fn read(&self, uri: DocumentUri) -> ResourceFuture<ResourceSnapshot>;
    fn write(
        &self,
        uri: DocumentUri,
        bytes: Vec<u8>,
        expected: Option<ResourceRevision>,
    ) -> ResourceFuture<ResourceRevision>;

    /// Creates a resource only if it does not already exist.
    ///
    /// Providers that cannot offer an atomic create-if-absent operation must keep the
    /// safe default and reject the request rather than emulate it with a racy read/write.
    fn create(&self, uri: DocumentUri, _bytes: Vec<u8>) -> ResourceFuture<ResourceRevision> {
        Box::pin(async move { Err(ResourceError::Unsupported(uri)) })
    }
}

#[derive(Clone, Default)]
pub struct MemoryResourceProvider {
    inner: Arc<RwLock<MemoryResources>>,
    revision: Arc<AtomicU64>,
}

impl MemoryResourceProvider {
    pub fn seed(&self, uri: DocumentUri, bytes: Vec<u8>) {
        let revision = self.revision.fetch_add(1, Ordering::Relaxed) + 1;
        self.inner.write().insert(uri, (bytes, revision));
    }
}

impl ResourceProvider for MemoryResourceProvider {
    fn scheme(&self) -> &'static str {
        "memory"
    }

    fn read(&self, uri: DocumentUri) -> ResourceFuture<ResourceSnapshot> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let guard = inner.read();
            let Some((bytes, revision)) = guard.get(&uri) else {
                return Err(ResourceError::NotFound(uri));
            };
            Ok(ResourceSnapshot {
                bytes: bytes.clone(),
                revision: Some(ResourceRevision(revision.to_string())),
            })
        })
    }

    fn write(
        &self,
        uri: DocumentUri,
        bytes: Vec<u8>,
        expected: Option<ResourceRevision>,
    ) -> ResourceFuture<ResourceRevision> {
        let inner = Arc::clone(&self.inner);
        let revision = Arc::clone(&self.revision);
        Box::pin(async move {
            let mut guard = inner.write();
            if let Some(expected) = expected {
                let current = guard
                    .get(&uri)
                    .map(|(_, rev)| ResourceRevision(rev.to_string()));
                if current.as_ref() != Some(&expected) {
                    return Err(ResourceError::Conflict { uri, current });
                }
            }
            let next = revision.fetch_add(1, Ordering::Relaxed) + 1;
            guard.insert(uri, (bytes, next));
            Ok(ResourceRevision(next.to_string()))
        })
    }

    fn create(&self, uri: DocumentUri, bytes: Vec<u8>) -> ResourceFuture<ResourceRevision> {
        let inner = Arc::clone(&self.inner);
        let revision = Arc::clone(&self.revision);
        Box::pin(async move {
            let mut guard = inner.write();
            if guard.contains_key(&uri) {
                let current = guard
                    .get(&uri)
                    .map(|(_, revision)| ResourceRevision(revision.to_string()));
                return Err(ResourceError::Conflict { uri, current });
            }
            let next = revision.fetch_add(1, Ordering::Relaxed) + 1;
            guard.insert(uri, (bytes, next));
            Ok(ResourceRevision(next.to_string()))
        })
    }
}

#[derive(Clone, Default)]
pub struct FileResourceProvider;

impl ResourceProvider for FileResourceProvider {
    fn scheme(&self) -> &'static str {
        "file"
    }

    fn read(&self, uri: DocumentUri) -> ResourceFuture<ResourceSnapshot> {
        Box::pin(async move {
            let path = uri
                .file_path()
                .ok_or_else(|| ResourceError::Unsupported(uri.clone()))?;
            let bytes = tokio::fs::read(&path).await.map_err(|error| {
                if error.kind() == std::io::ErrorKind::NotFound {
                    ResourceError::NotFound(uri.clone())
                } else {
                    ResourceError::Io {
                        uri: uri.clone(),
                        message: error.to_string(),
                    }
                }
            })?;
            let revision = file_revision(&path)
                .await
                .map_err(|message| ResourceError::Io {
                    uri: uri.clone(),
                    message,
                })?;
            Ok(ResourceSnapshot {
                bytes,
                revision: Some(revision),
            })
        })
    }

    fn write(
        &self,
        uri: DocumentUri,
        bytes: Vec<u8>,
        expected: Option<ResourceRevision>,
    ) -> ResourceFuture<ResourceRevision> {
        Box::pin(async move {
            let path = uri
                .file_path()
                .ok_or_else(|| ResourceError::Unsupported(uri.clone()))?;
            if let Some(expected) = expected {
                let current = if tokio::fs::try_exists(&path).await.unwrap_or(false) {
                    Some(
                        file_revision(&path)
                            .await
                            .map_err(|message| ResourceError::Io {
                                uri: uri.clone(),
                                message,
                            })?,
                    )
                } else {
                    None
                };
                if current.as_ref() != Some(&expected) {
                    return Err(ResourceError::Conflict { uri, current });
                }
            }
            if let Some(parent) = path.parent() {
                tokio::fs::create_dir_all(parent)
                    .await
                    .map_err(|error| ResourceError::Io {
                        uri: uri.clone(),
                        message: error.to_string(),
                    })?;
            }
            let tmp = path.with_extension(format!("{}.workbench-tmp", Uuid::new_v4()));
            tokio::fs::write(&tmp, bytes)
                .await
                .map_err(|error| ResourceError::Io {
                    uri: uri.clone(),
                    message: error.to_string(),
                })?;
            tokio::fs::rename(&tmp, &path)
                .await
                .map_err(|error| ResourceError::Io {
                    uri: uri.clone(),
                    message: error.to_string(),
                })?;
            file_revision(&path)
                .await
                .map_err(|message| ResourceError::Io { uri, message })
        })
    }

    fn create(&self, uri: DocumentUri, bytes: Vec<u8>) -> ResourceFuture<ResourceRevision> {
        Box::pin(async move {
            let path = uri
                .file_path()
                .ok_or_else(|| ResourceError::Unsupported(uri.clone()))?;
            if let Some(parent) = path.parent() {
                tokio::fs::create_dir_all(parent)
                    .await
                    .map_err(|error| ResourceError::Io {
                        uri: uri.clone(),
                        message: error.to_string(),
                    })?;
            }
            let tmp = path.with_extension(format!("{}.workbench-tmp", Uuid::new_v4()));
            tokio::fs::write(&tmp, bytes)
                .await
                .map_err(|error| ResourceError::Io {
                    uri: uri.clone(),
                    message: error.to_string(),
                })?;
            match tokio::fs::hard_link(&tmp, &path).await {
                Ok(()) => {
                    let _ = tokio::fs::remove_file(&tmp).await;
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                    let _ = tokio::fs::remove_file(&tmp).await;
                    let current = file_revision(&path).await.ok();
                    return Err(ResourceError::Conflict { uri, current });
                }
                Err(error) => {
                    let _ = tokio::fs::remove_file(&tmp).await;
                    return Err(ResourceError::Io {
                        uri,
                        message: error.to_string(),
                    });
                }
            }
            file_revision(&path)
                .await
                .map_err(|message| ResourceError::Io { uri, message })
        })
    }
}

async fn file_revision(path: &Path) -> Result<ResourceRevision, String> {
    let metadata = tokio::fs::metadata(path)
        .await
        .map_err(|error| error.to_string())?;
    let modified = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    Ok(ResourceRevision(format!("{}:{modified}", metadata.len())))
}

#[derive(Debug, Error)]
pub enum DocumentError {
    #[error("document not found: {0}")]
    NotFound(DocumentId),
    #[error("document kind is not registered: {0}")]
    UnknownKind(String),
    #[error("resource provider is not registered for scheme: {0}")]
    UnknownScheme(String),
    #[error("document type mismatch; expected {0}")]
    TypeMismatch(&'static str),
    #[error("document codec failed: {0}")]
    Codec(String),
    #[error(transparent)]
    Resource(#[from] ResourceError),
    #[error("document is not ready: {0}")]
    NotReady(DocumentId),
    #[error("document already has an operation in progress: {0}")]
    Busy(DocumentId),
    #[error("save-as target already exists: {0}")]
    AlreadyExists(DocumentUri),
    #[error("document has unsaved edits: {0}")]
    Dirty(DocumentId),
}

pub trait DocumentCodec: Send + Sync + 'static {
    fn kind(&self) -> DocumentKind;
    /// Decode persisted bytes into a type-erased document.
    ///
    /// # Errors
    ///
    /// Returns an error when the bytes are invalid for this codec.
    fn decode(&self, bytes: &[u8]) -> Result<ErasedDocument, DocumentError>;
    /// Encode a type-erased document for persistence.
    ///
    /// # Errors
    ///
    /// Returns an error when the document has the wrong type or serialization fails.
    fn encode(&self, document: &ErasedDocument) -> Result<Vec<u8>, DocumentError>;
    fn rust_type_name(&self) -> &'static str;
}

pub struct JsonDocumentCodec<T> {
    kind: DocumentKind,
    marker: PhantomData<T>,
}
impl<T> JsonDocumentCodec<T> {
    #[must_use]
    pub fn new(kind: impl Into<DocumentKind>) -> Self {
        Self {
            kind: kind.into(),
            marker: PhantomData,
        }
    }
}
impl<T> DocumentCodec for JsonDocumentCodec<T>
where
    T: Serialize + DeserializeOwned + Send + Sync + 'static,
{
    fn kind(&self) -> DocumentKind {
        self.kind.clone()
    }
    fn decode(&self, bytes: &[u8]) -> Result<ErasedDocument, DocumentError> {
        let value: T = serde_json::from_slice(bytes)
            .map_err(|error| DocumentError::Codec(error.to_string()))?;
        Ok(Arc::new(RwLock::new(value)))
    }
    fn encode(&self, document: &ErasedDocument) -> Result<Vec<u8>, DocumentError> {
        let value = Arc::clone(document)
            .downcast::<RwLock<T>>()
            .map_err(|_| DocumentError::TypeMismatch(std::any::type_name::<T>()))?;
        serde_json::to_vec_pretty(&*value.read())
            .map_err(|error| DocumentError::Codec(error.to_string()))
    }
    fn rust_type_name(&self) -> &'static str {
        std::any::type_name::<T>()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum DocumentState {
    #[default]
    Loading,
    Ready,
    Saving,
    Conflict,
    Failed,
    Closed,
}

/// What `save_as` does when the target URI already holds a resource.
///
/// The default is explicit refusal: silently overwriting another document's storage is a bug,
/// not a convenience.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SaveAsCollision {
    /// Refuse with [`DocumentError::AlreadyExists`] when the target exists.
    #[default]
    Refuse,
    /// Replace the existing target unconditionally.
    Overwrite,
}

/// What `reload` does when the document holds unsaved edits.
///
/// The default is explicit refusal: silently discarding a user's work on reload is a bug,
/// not a convenience.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReloadDirtyPolicy {
    /// Refuse with [`DocumentError::Dirty`] when the document has unsaved edits.
    #[default]
    Refuse,
    /// Discard unsaved edits and load the backing resource as-is.
    Discard,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub enum AutosavePolicy {
    #[default]
    Disabled,
    AfterIdle {
        millis: u64,
    },
    Interval {
        millis: u64,
    },
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DocumentRecord {
    pub id: DocumentId,
    pub uri: Option<DocumentUri>,
    pub kind: DocumentKind,
    pub revision: u64,
    pub saved_revision: u64,
    pub resource_revision: Option<ResourceRevision>,
    pub state: DocumentState,
    pub error: Option<String>,
    pub last_edited_ms: u64,
    pub last_saved_ms: u64,
    pub autosave: AutosavePolicy,
    pub pending_close: bool,
}

impl DocumentRecord {
    #[must_use]
    pub fn dirty(&self) -> bool {
        self.revision != self.saved_revision
    }
}

struct DocumentEntry {
    record: DocumentRecord,
    value: Option<ErasedDocument>,
    undo: Vec<Vec<u8>>,
    redo: Vec<Vec<u8>>,
}

#[derive(Clone, Debug)]
pub struct DocumentOpened {
    pub document: DocumentId,
}
#[derive(Clone, Debug)]
pub struct DocumentSaved {
    pub document: DocumentId,
    pub revision: u64,
}
#[derive(Clone, Debug)]
pub struct DocumentFailed {
    pub document: DocumentId,
    pub message: String,
}
#[derive(Clone, Debug)]
pub struct DocumentConflict {
    pub document: DocumentId,
    pub current: Option<ResourceRevision>,
}
#[derive(Clone, Debug)]
pub struct DocumentClosed {
    pub document: DocumentId,
}
#[derive(Clone, Debug)]
pub struct DocumentChanged {
    pub document: DocumentId,
    pub revision: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RecoverySnapshot {
    pub document: DocumentId,
    pub uri: Option<DocumentUri>,
    pub kind: DocumentKind,
    pub revision: u64,
    #[serde(default)]
    pub resource_revision: Option<ResourceRevision>,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseDecision {
    Save,
    Discard,
    Cancel,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CloseDisposition {
    Closed,
    NeedsDecision(DocumentId),
    Saving(DocumentId),
    Cancelled,
}
#[derive(Clone, Debug)]
pub enum ConflictResolution {
    Overwrite,
    Reload,
    SaveAs(DocumentUri),
}

#[derive(Clone, Default)]
pub struct DocumentManager {
    inner: Arc<DocumentManagerInner>,
}

#[derive(Default)]
struct DocumentManagerInner {
    documents: RwLock<HashMap<DocumentId, DocumentEntry>>,
    codecs: RwLock<HashMap<DocumentKind, Arc<dyn DocumentCodec>>>,
    providers: RwLock<HashMap<String, Arc<dyn ResourceProvider>>>,
    extensions: RwLock<HashMap<String, DocumentKind>>,
}

impl DocumentManager {
    pub fn register_provider<P: ResourceProvider>(&self, provider: P) {
        self.inner
            .providers
            .write()
            .insert(provider.scheme().to_owned(), Arc::new(provider));
    }

    pub fn register_codec<C, I, S>(&self, codec: C, extensions: I)
    where
        C: DocumentCodec,
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let kind = codec.kind();
        self.inner
            .codecs
            .write()
            .insert(kind.clone(), Arc::new(codec));
        let mut map = self.inner.extensions.write();
        for extension in extensions {
            map.insert(
                extension
                    .into()
                    .trim_start_matches('.')
                    .to_ascii_lowercase(),
                kind.clone(),
            );
        }
    }

    #[must_use]
    pub fn infer_kind(&self, uri: &DocumentUri) -> Option<DocumentKind> {
        let extension = uri
            .as_str()
            .rsplit_once('.')
            .map(|(_, extension)| extension.to_ascii_lowercase())?;
        self.inner.extensions.read().get(&extension).cloned()
    }

    #[must_use]
    pub fn records(&self) -> Vec<DocumentRecord> {
        let mut values: Vec<_> = self
            .inner
            .documents
            .read()
            .values()
            .map(|entry| entry.record.clone())
            .collect();
        values.sort_by_key(|record| record.id.clone());
        values
    }

    #[must_use]
    pub fn record(&self, id: &DocumentId) -> Option<DocumentRecord> {
        self.inner
            .documents
            .read()
            .get(id)
            .map(|entry| entry.record.clone())
    }
    #[must_use]
    pub fn has_dirty(&self) -> bool {
        self.inner
            .documents
            .read()
            .values()
            .any(|entry| entry.record.dirty() && entry.record.state != DocumentState::Closed)
    }

    pub fn create<T: Send + Sync + 'static>(
        &self,
        kind: impl Into<DocumentKind>,
        value: T,
        uri: Option<DocumentUri>,
    ) -> DocumentId {
        let id = DocumentId::new(Uuid::new_v4().to_string());
        let now = now_ms();
        self.inner.documents.write().insert(
            id.clone(),
            DocumentEntry {
                record: DocumentRecord {
                    id: id.clone(),
                    uri,
                    kind: kind.into(),
                    revision: 1,
                    saved_revision: 0,
                    resource_revision: None,
                    state: DocumentState::Ready,
                    error: None,
                    last_edited_ms: now,
                    last_saved_ms: 0,
                    autosave: AutosavePolicy::Disabled,
                    pending_close: false,
                },
                value: Some(Arc::new(RwLock::new(value))),
                undo: Vec::new(),
                redo: Vec::new(),
            },
        );
        id
    }

    /// Begin opening a document through its registered provider and codec.
    ///
    /// # Errors
    ///
    /// Returns an error when the document kind or resource scheme is not registered.
    pub fn open(
        &self,
        uri: DocumentUri,
        kind: Option<DocumentKind>,
        tasks: &TaskRuntime,
        events: &EventHub,
    ) -> Result<DocumentId, DocumentError> {
        let kind = kind
            .or_else(|| self.infer_kind(&uri))
            .ok_or_else(|| DocumentError::UnknownKind(uri.as_str().to_owned()))?;
        let codec = self
            .inner
            .codecs
            .read()
            .get(&kind)
            .cloned()
            .ok_or_else(|| DocumentError::UnknownKind(kind.0.clone()))?;
        let provider = self
            .inner
            .providers
            .read()
            .get(uri.scheme())
            .cloned()
            .ok_or_else(|| DocumentError::UnknownScheme(uri.scheme().to_owned()))?;
        let id = DocumentId::new(Uuid::new_v4().to_string());
        self.inner.documents.write().insert(
            id.clone(),
            DocumentEntry {
                record: DocumentRecord {
                    id: id.clone(),
                    uri: Some(uri.clone()),
                    kind: kind.clone(),
                    revision: 0,
                    saved_revision: 0,
                    resource_revision: None,
                    state: DocumentState::Loading,
                    error: None,
                    last_edited_ms: now_ms(),
                    last_saved_ms: 0,
                    autosave: AutosavePolicy::Disabled,
                    pending_close: false,
                },
                value: None,
                undo: Vec::new(),
                redo: Vec::new(),
            },
        );
        let manager = self.clone();
        let events = events.clone();
        let task_id = id.clone();
        tasks.spawn_async(
            TaskSpec::new(format!("Open {}", uri.as_str())).scope(TaskScope::Document(id.clone())),
            move |_| async move {
                match provider.read(uri).await {
                    Ok(snapshot) => match codec.decode(&snapshot.bytes) {
                        Ok(value) => {
                            if let Some(entry) = manager.inner.documents.write().get_mut(&task_id) {
                                entry.value = Some(value);
                                entry.record.state = DocumentState::Ready;
                                entry.record.revision = 1;
                                entry.record.saved_revision = 1;
                                entry.record.resource_revision = snapshot.revision;
                                entry.record.last_saved_ms = now_ms();
                            }
                            events.publish(DocumentOpened { document: task_id });
                            Ok(())
                        }
                        Err(error) => {
                            manager.fail(&task_id, &error.to_string());
                            events.publish(DocumentFailed {
                                document: task_id,
                                message: error.to_string(),
                            });
                            Err(error.to_string())
                        }
                    },
                    Err(error) => {
                        manager.fail(&task_id, &error.to_string());
                        events.publish(DocumentFailed {
                            document: task_id,
                            message: error.to_string(),
                        });
                        Err(error.to_string())
                    }
                }
            },
        );
        Ok(id)
    }

    /// Read a typed document value.
    ///
    /// # Errors
    ///
    /// Returns an error when the document is not ready or has a different type.
    pub fn read<T: Send + Sync + 'static, R>(
        &self,
        id: &DocumentId,
        read: impl FnOnce(&T) -> R,
    ) -> Result<R, DocumentError> {
        let value = self.value::<T>(id)?;
        Ok(read(&*value.read()))
    }

    /// Edit a typed document value and record the change in its history.
    ///
    /// # Errors
    ///
    /// Returns an error when the document is unavailable, has a different type,
    /// or its current state cannot be encoded for undo.
    pub fn edit<T: Send + Sync + 'static, R>(
        &self,
        id: &DocumentId,
        edit: impl FnOnce(&mut T) -> R,
        events: Option<&EventHub>,
    ) -> Result<R, DocumentError> {
        let value = self.value::<T>(id)?;
        let before = {
            let documents = self.inner.documents.read();
            let entry = documents
                .get(id)
                .ok_or_else(|| DocumentError::NotFound(id.clone()))?;
            self.inner
                .codecs
                .read()
                .get(&entry.record.kind)
                .cloned()
                .and_then(|codec| codec.encode(&entry.value.clone()?).ok())
        };
        let result = edit(&mut *value.write());
        let revision = {
            let mut documents = self.inner.documents.write();
            let entry = documents
                .get_mut(id)
                .ok_or_else(|| DocumentError::NotFound(id.clone()))?;
            if let Some(before) = before {
                entry.undo.push(before);
                if entry.undo.len() > 128 {
                    entry.undo.remove(0);
                }
                entry.redo.clear();
            }
            entry.record.revision = entry.record.revision.saturating_add(1);
            entry.record.last_edited_ms = now_ms();
            if entry.record.state != DocumentState::Saving {
                entry.record.state = DocumentState::Ready;
            }
            entry.record.revision
        };
        if let Some(events) = events {
            events.publish(DocumentChanged {
                document: id.clone(),
                revision,
            });
        }
        Ok(result)
    }

    #[must_use]
    pub fn can_undo(&self, id: &DocumentId) -> bool {
        self.inner
            .documents
            .read()
            .get(id)
            .is_some_and(|entry| !entry.undo.is_empty())
    }
    #[must_use]
    pub fn can_redo(&self, id: &DocumentId) -> bool {
        self.inner
            .documents
            .read()
            .get(id)
            .is_some_and(|entry| !entry.redo.is_empty())
    }

    /// Undo the most recent model edit for one document. Document histories are
    /// isolated from application/workspace histories in `UndoManager`.
    ///
    /// # Errors
    ///
    /// Returns an error when the document or codec is unavailable or restoration fails.
    pub fn undo_document(
        &self,
        id: &DocumentId,
        events: Option<&EventHub>,
    ) -> Result<bool, DocumentError> {
        self.restore_history(id, true, events)
    }

    /// Redo the most recently undone edit for one document.
    ///
    /// # Errors
    ///
    /// Returns an error when the document or codec is unavailable or restoration fails.
    pub fn redo_document(
        &self,
        id: &DocumentId,
        events: Option<&EventHub>,
    ) -> Result<bool, DocumentError> {
        self.restore_history(id, false, events)
    }

    fn restore_history(
        &self,
        id: &DocumentId,
        undo: bool,
        events: Option<&EventHub>,
    ) -> Result<bool, DocumentError> {
        let revision = {
            let mut documents = self.inner.documents.write();
            let entry = documents
                .get_mut(id)
                .ok_or_else(|| DocumentError::NotFound(id.clone()))?;
            let target = if undo {
                entry.undo.last().cloned()
            } else {
                entry.redo.last().cloned()
            };
            let Some(target) = target else {
                return Ok(false);
            };
            let codec = self
                .inner
                .codecs
                .read()
                .get(&entry.record.kind)
                .cloned()
                .ok_or_else(|| DocumentError::UnknownKind(entry.record.kind.0.clone()))?;
            let current = entry
                .value
                .clone()
                .ok_or_else(|| DocumentError::NotReady(id.clone()))?;
            let current_bytes = codec.encode(&current)?;
            let restored = codec.decode(&target)?;
            if undo {
                entry.undo.pop();
                entry.redo.push(current_bytes);
            } else {
                entry.redo.pop();
                entry.undo.push(current_bytes);
            }
            entry.value = Some(restored);
            entry.record.revision = entry.record.revision.saturating_add(1);
            entry.record.last_edited_ms = now_ms();
            entry.record.state = DocumentState::Ready;
            entry.record.revision
        };
        if let Some(events) = events {
            events.publish(DocumentChanged {
                document: id.clone(),
                revision,
            });
        }
        Ok(true)
    }

    fn value<T: Send + Sync + 'static>(
        &self,
        id: &DocumentId,
    ) -> Result<Arc<RwLock<T>>, DocumentError> {
        let erased = self
            .inner
            .documents
            .read()
            .get(id)
            .and_then(|entry| entry.value.clone())
            .ok_or_else(|| DocumentError::NotReady(id.clone()))?;
        Arc::downcast::<RwLock<T>>(erased)
            .map_err(|_| DocumentError::TypeMismatch(std::any::type_name::<T>()))
    }

    /// Set the autosave policy for a document.
    ///
    /// # Errors
    ///
    /// Returns an error when the document is not registered.
    pub fn set_autosave(
        &self,
        id: &DocumentId,
        policy: AutosavePolicy,
    ) -> Result<(), DocumentError> {
        let mut documents = self.inner.documents.write();
        let entry = documents
            .get_mut(id)
            .ok_or_else(|| DocumentError::NotFound(id.clone()))?;
        entry.record.autosave = policy;
        Ok(())
    }

    /// Begin saving a document to its current URI.
    ///
    /// # Errors
    ///
    /// Returns an error when the document cannot be prepared for saving.
    pub fn save(
        &self,
        id: &DocumentId,
        tasks: &TaskRuntime,
        events: &EventHub,
    ) -> Result<(), DocumentError> {
        self.save_internal(id, None, false, false, tasks, events)
    }

    /// Begin saving a document to a new URI.
    ///
    /// # Errors
    ///
    /// Returns an error when the document cannot be prepared for saving.
    ///
    /// # Errors
    ///
    /// Returns an error when the document cannot be prepared for saving, or immediately
    /// returns `DocumentError::AlreadyExists` under [`SaveAsCollision::Refuse`] when the
    /// target resource already exists.
    pub fn save_as(
        &self,
        id: &DocumentId,
        uri: &DocumentUri,
        collision: SaveAsCollision,
        tasks: &TaskRuntime,
        events: &EventHub,
    ) -> Result<(), DocumentError> {
        if collision == SaveAsCollision::Refuse {
            // Preflight the target so refusal is observable at the call site instead of
            // surfacing as a failed save task after the fact.
            let provider = {
                let documents = self.inner.documents.read();
                let entry = documents
                    .get(id)
                    .ok_or_else(|| DocumentError::NotFound(id.clone()))?;
                if matches!(
                    entry.record.state,
                    DocumentState::Saving | DocumentState::Loading
                ) {
                    return Err(DocumentError::Busy(id.clone()));
                }
                self.inner
                    .providers
                    .read()
                    .get(uri.scheme())
                    .cloned()
                    .ok_or_else(|| DocumentError::UnknownScheme(uri.scheme().to_owned()))?
            };
            match tasks.block_on(provider.read(uri.clone())) {
                // The eventual create remains atomic; this preflight only provides the
                // convenient immediate AlreadyExists error for a confirmed target.
                Err(ResourceError::NotFound(_)) => {}
                Ok(_) => return Err(DocumentError::AlreadyExists(uri.clone())),
                Err(error) => return Err(DocumentError::Resource(error)),
            }
        }
        self.save_internal(
            id,
            Some(uri),
            collision == SaveAsCollision::Overwrite,
            collision == SaveAsCollision::Refuse,
            tasks,
            events,
        )
    }

    fn save_internal(
        &self,
        id: &DocumentId,
        new_uri: Option<&DocumentUri>,
        overwrite: bool,
        create_only: bool,
        tasks: &TaskRuntime,
        events: &EventHub,
    ) -> Result<(), DocumentError> {
        let (uri, provider, bytes, revision, expected) = {
            let documents = self.inner.documents.read();
            let entry = documents
                .get(id)
                .ok_or_else(|| DocumentError::NotFound(id.clone()))?;
            if entry.record.state == DocumentState::Saving {
                return Err(DocumentError::Busy(id.clone()));
            }
            if entry.record.state == DocumentState::Loading {
                return Err(DocumentError::NotReady(id.clone()));
            }
            let uri = new_uri
                .cloned()
                .or_else(|| entry.record.uri.clone())
                .ok_or_else(|| {
                    DocumentError::Resource(ResourceError::Unsupported(DocumentUri::new(
                        "<untitled>",
                    )))
                })?;
            let codec = self
                .inner
                .codecs
                .read()
                .get(&entry.record.kind)
                .cloned()
                .ok_or_else(|| DocumentError::UnknownKind(entry.record.kind.0.clone()))?;
            let provider = self
                .inner
                .providers
                .read()
                .get(uri.scheme())
                .cloned()
                .ok_or_else(|| DocumentError::UnknownScheme(uri.scheme().to_owned()))?;
            let value = entry
                .value
                .clone()
                .ok_or_else(|| DocumentError::NotReady(id.clone()))?;
            let bytes = codec.encode(&value)?;
            (
                uri,
                provider,
                bytes,
                entry.record.revision,
                if overwrite || new_uri.is_some() {
                    None
                } else {
                    entry.record.resource_revision.clone()
                },
            )
        };
        if let Some(entry) = self.inner.documents.write().get_mut(id) {
            entry.record.state = DocumentState::Saving;
            entry.record.error = None;
        }
        let manager = self.clone();
        let events = events.clone();
        let task_id = id.clone();
        tasks.spawn_async(
            TaskSpec::new(format!("Save {}", uri.as_str())).scope(TaskScope::Document(id.clone())),
            move |_| async move {
                let write_result = if create_only {
                    provider.create(uri.clone(), bytes).await
                } else {
                    provider.write(uri.clone(), bytes, expected).await
                };
                match write_result {
                    Ok(resource_revision) => {
                        let should_close = if let Some(entry) =
                            manager.inner.documents.write().get_mut(&task_id)
                        {
                            entry.record.uri = Some(uri);
                            entry.record.resource_revision = Some(resource_revision);
                            entry.record.saved_revision = revision;
                            entry.record.state = DocumentState::Ready;
                            entry.record.last_saved_ms = now_ms();
                            let should_close =
                                entry.record.pending_close && entry.record.revision == revision;
                            if entry.record.pending_close && !should_close {
                                entry.record.pending_close = false;
                            }
                            should_close
                        } else {
                            false
                        };
                        events.publish(DocumentSaved {
                            document: task_id.clone(),
                            revision,
                        });
                        if should_close {
                            manager.force_close(&task_id, &events);
                        }
                        Ok(())
                    }
                    Err(ResourceError::Conflict { current, .. }) => {
                        if let Some(entry) = manager.inner.documents.write().get_mut(&task_id) {
                            entry.record.state = DocumentState::Conflict;
                            entry.record.error = Some("resource changed externally".into());
                            entry.record.pending_close = false;
                        }
                        events.publish(DocumentConflict {
                            document: task_id,
                            current,
                        });
                        Err("resource conflict".into())
                    }
                    Err(error) => {
                        manager.fail(&task_id, &error.to_string());
                        events.publish(DocumentFailed {
                            document: task_id,
                            message: error.to_string(),
                        });
                        Err(error.to_string())
                    }
                }
            },
        );
        Ok(())
    }

    /// Apply a resolution to a document conflict.
    ///
    /// # Errors
    ///
    /// Returns an error when the selected save or reload operation cannot start.
    pub fn resolve_conflict(
        &self,
        id: &DocumentId,
        resolution: ConflictResolution,
        tasks: &TaskRuntime,
        events: &EventHub,
    ) -> Result<(), DocumentError> {
        match resolution {
            ConflictResolution::Overwrite => {
                self.save_internal(id, None, true, false, tasks, events)
            }
            // The user explicitly picked this URI to resolve a conflict; overwrite applies.
            ConflictResolution::SaveAs(uri) => {
                self.save_as(id, &uri, SaveAsCollision::Overwrite, tasks, events)
            }
            // Choosing Reload during conflict resolution explicitly discards local edits.
            ConflictResolution::Reload => {
                self.reload(id, ReloadDirtyPolicy::Discard, tasks, events)
            }
        }
    }

    /// Begin reloading a document from its current URI.
    ///
    /// # Errors
    ///
    /// Returns an error when the document, provider, or codec is unavailable.
    pub fn reload(
        &self,
        id: &DocumentId,
        policy: ReloadDirtyPolicy,
        tasks: &TaskRuntime,
        events: &EventHub,
    ) -> Result<(), DocumentError> {
        let (uri, kind) = {
            let documents = self.inner.documents.read();
            let entry = documents
                .get(id)
                .ok_or_else(|| DocumentError::NotFound(id.clone()))?;
            if policy == ReloadDirtyPolicy::Refuse && entry.record.dirty() {
                return Err(DocumentError::Dirty(id.clone()));
            }
            (
                entry
                    .record
                    .uri
                    .clone()
                    .ok_or_else(|| DocumentError::NotReady(id.clone()))?,
                entry.record.kind.clone(),
            )
        };
        let codec = self
            .inner
            .codecs
            .read()
            .get(&kind)
            .cloned()
            .ok_or_else(|| DocumentError::UnknownKind(kind.0.clone()))?;
        let provider = self
            .inner
            .providers
            .read()
            .get(uri.scheme())
            .cloned()
            .ok_or_else(|| DocumentError::UnknownScheme(uri.scheme().to_owned()))?;
        if let Some(entry) = self.inner.documents.write().get_mut(id) {
            entry.record.state = DocumentState::Loading;
            entry.record.error = None;
        }
        let manager = self.clone();
        let events = events.clone();
        let task_id = id.clone();
        tasks.spawn_async(
            TaskSpec::new(format!("Reload {}", uri.as_str()))
                .scope(TaskScope::Document(id.clone())),
            move |_| async move {
                match provider.read(uri).await {
                    Ok(snapshot) => match codec.decode(&snapshot.bytes) {
                        Ok(value) => {
                            if let Some(entry) = manager.inner.documents.write().get_mut(&task_id) {
                                entry.value = Some(value);
                                entry.record.resource_revision = snapshot.revision;
                                entry.record.revision = entry.record.revision.saturating_add(1);
                                entry.record.saved_revision = entry.record.revision;
                                entry.record.state = DocumentState::Ready;
                                entry.record.last_saved_ms = now_ms();
                                entry.undo.clear();
                                entry.redo.clear();
                            }
                            events.publish(DocumentOpened { document: task_id });
                            Ok(())
                        }
                        Err(error) => {
                            let message = error.to_string();
                            manager.fail(&task_id, &message);
                            events.publish(DocumentFailed {
                                document: task_id,
                                message: message.clone(),
                            });
                            Err(message)
                        }
                    },
                    Err(error) => {
                        let message = error.to_string();
                        manager.fail(&task_id, &message);
                        events.publish(DocumentFailed {
                            document: task_id,
                            message: message.clone(),
                        });
                        Err(message)
                    }
                }
            },
        );
        Ok(())
    }

    /// Request that a document be closed, optionally resolving unsaved changes.
    ///
    /// # Errors
    ///
    /// Returns an error when the document is unknown or a requested save cannot start.
    pub fn request_close(
        &self,
        id: &DocumentId,
        decision: Option<CloseDecision>,
        tasks: &TaskRuntime,
        events: &EventHub,
    ) -> Result<CloseDisposition, DocumentError> {
        let record = self
            .record(id)
            .ok_or_else(|| DocumentError::NotFound(id.clone()))?;
        if record.state == DocumentState::Saving {
            if matches!(decision, Some(CloseDecision::Cancel)) {
                if let Some(entry) = self.inner.documents.write().get_mut(id) {
                    entry.record.pending_close = false;
                }
                return Ok(CloseDisposition::Cancelled);
            }
            // A write is already in flight and cannot be forcibly interrupted in
            // a portable way. Keep the document alive, then close only if that
            // write still represents the latest document revision.
            if let Some(entry) = self.inner.documents.write().get_mut(id) {
                entry.record.pending_close = true;
            }
            return Ok(CloseDisposition::Saving(id.clone()));
        }
        if !record.dirty() {
            self.force_close(id, events);
            return Ok(CloseDisposition::Closed);
        }
        match decision {
            None => Ok(CloseDisposition::NeedsDecision(id.clone())),
            Some(CloseDecision::Cancel) => {
                if let Some(entry) = self.inner.documents.write().get_mut(id) {
                    entry.record.pending_close = false;
                }
                Ok(CloseDisposition::Cancelled)
            }
            Some(CloseDecision::Discard) => {
                self.force_close(id, events);
                Ok(CloseDisposition::Closed)
            }
            Some(CloseDecision::Save) => {
                if let Some(entry) = self.inner.documents.write().get_mut(id) {
                    entry.record.pending_close = true;
                }
                if let Err(error) = self.save(id, tasks, events) {
                    if let Some(entry) = self.inner.documents.write().get_mut(id) {
                        entry.record.pending_close = false;
                    }
                    return Err(error);
                }
                Ok(CloseDisposition::Saving(id.clone()))
            }
        }
    }

    fn force_close(&self, id: &DocumentId, events: &EventHub) {
        if let Some(mut entry) = self.inner.documents.write().remove(id) {
            entry.record.state = DocumentState::Closed;
            events.publish(DocumentClosed {
                document: id.clone(),
            });
        }
    }

    fn fail(&self, id: &DocumentId, message: &str) {
        if let Some(entry) = self.inner.documents.write().get_mut(id) {
            entry.record.state = DocumentState::Failed;
            entry.record.error = Some(message.to_owned());
            entry.record.pending_close = false;
        }
    }

    /// Capture a serialized recovery snapshot for a document.
    ///
    /// # Errors
    ///
    /// Returns an error when the document or codec is unavailable or encoding fails.
    pub fn recovery_snapshot(&self, id: &DocumentId) -> Result<RecoverySnapshot, DocumentError> {
        let documents = self.inner.documents.read();
        let entry = documents
            .get(id)
            .ok_or_else(|| DocumentError::NotFound(id.clone()))?;
        let codec = self
            .inner
            .codecs
            .read()
            .get(&entry.record.kind)
            .cloned()
            .ok_or_else(|| DocumentError::UnknownKind(entry.record.kind.0.clone()))?;
        let value = entry
            .value
            .clone()
            .ok_or_else(|| DocumentError::NotReady(id.clone()))?;
        Ok(RecoverySnapshot {
            document: id.clone(),
            uri: entry.record.uri.clone(),
            kind: entry.record.kind.clone(),
            revision: entry.record.revision,
            resource_revision: entry.record.resource_revision.clone(),
            bytes: codec.encode(&value)?,
        })
    }

    #[must_use]
    pub fn recovery_snapshots(&self) -> Vec<RecoverySnapshot> {
        self.records()
            .into_iter()
            .filter(DocumentRecord::dirty)
            .filter_map(|record| self.recovery_snapshot(&record.id).ok())
            .collect()
    }

    /// Restore a document from a recovery snapshot.
    ///
    /// # Errors
    ///
    /// Returns an error when its codec is unavailable or decoding fails.
    pub fn restore_recovery(
        &self,
        snapshot: RecoverySnapshot,
        events: Option<&EventHub>,
    ) -> Result<DocumentId, DocumentError> {
        let codec = self
            .inner
            .codecs
            .read()
            .get(&snapshot.kind)
            .cloned()
            .ok_or_else(|| DocumentError::UnknownKind(snapshot.kind.0.clone()))?;
        let value = codec.decode(&snapshot.bytes)?;
        let id = snapshot.document;
        let now = now_ms();
        self.inner.documents.write().insert(
            id.clone(),
            DocumentEntry {
                record: DocumentRecord {
                    id: id.clone(),
                    uri: snapshot.uri,
                    kind: snapshot.kind,
                    revision: snapshot.revision.max(1),
                    saved_revision: 0,
                    resource_revision: snapshot.resource_revision,
                    state: DocumentState::Ready,
                    error: None,
                    last_edited_ms: now,
                    last_saved_ms: 0,
                    autosave: AutosavePolicy::Disabled,
                    pending_close: false,
                },
                value: Some(value),
                undo: Vec::new(),
                redo: Vec::new(),
            },
        );
        if let Some(events) = events {
            events.publish(DocumentOpened {
                document: id.clone(),
            });
        }
        Ok(id)
    }

    pub fn autosave_due(&self, tasks: &TaskRuntime, events: &EventHub) {
        let now = now_ms();
        let due: Vec<_> = self
            .records()
            .into_iter()
            .filter(|record| {
                if !record.dirty() || record.uri.is_none() || record.state != DocumentState::Ready {
                    return false;
                }
                match record.autosave {
                    AutosavePolicy::Disabled => false,
                    AutosavePolicy::AfterIdle { millis } => {
                        now.saturating_sub(record.last_edited_ms) >= millis
                    }
                    AutosavePolicy::Interval { millis } => {
                        now.saturating_sub(record.last_saved_ms) >= millis
                    }
                }
            })
            .map(|record| record.id)
            .collect();
        for id in due {
            let _ = self.save(&id, tasks, events);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{thread, time::Duration};

    #[derive(Debug, Serialize, Deserialize, PartialEq)]
    struct Note {
        text: String,
    }

    #[test]
    fn memory_documents_load_edit_save_and_detect_conflicts() {
        let documents = DocumentManager::default();
        let provider = MemoryResourceProvider::default();
        let uri = DocumentUri::new("memory://note.json");
        provider.seed(uri.clone(), br#"{"text":"old"}"#.to_vec());
        documents.register_provider(provider.clone());
        documents.register_codec(JsonDocumentCodec::<Note>::new("note"), ["json"]);
        let tasks = TaskRuntime::default();
        let events = EventHub::default();
        let id = documents
            .open(
                uri.clone(),
                Some(DocumentKind::from("note")),
                &tasks,
                &events,
            )
            .unwrap();
        wait_until(|| {
            documents
                .record(&id)
                .is_some_and(|record| record.state == DocumentState::Ready)
        });
        documents
            .edit::<Note, _>(&id, |note| note.text = "local".into(), Some(&events))
            .unwrap();
        provider.seed(uri, br#"{"text":"external"}"#.to_vec());
        documents.save(&id, &tasks, &events).unwrap();
        wait_until(|| {
            documents
                .record(&id)
                .is_some_and(|record| record.state == DocumentState::Conflict)
        });
    }

    #[test]
    fn document_history_is_isolated_and_recovery_preserves_conflict_revision() {
        let documents = DocumentManager::default();
        let provider = MemoryResourceProvider::default();
        let uri = DocumentUri::new("memory://history.json");
        provider.seed(uri.clone(), br#"{"text":"one"}"#.to_vec());
        documents.register_provider(provider.clone());
        documents.register_codec(JsonDocumentCodec::<Note>::new("note"), ["json"]);
        let tasks = TaskRuntime::default();
        let events = EventHub::default();
        let id = documents
            .open(
                uri.clone(),
                Some(DocumentKind::from("note")),
                &tasks,
                &events,
            )
            .unwrap();
        wait_until(|| {
            documents
                .record(&id)
                .is_some_and(|record| record.state == DocumentState::Ready)
        });

        documents
            .edit::<Note, _>(&id, |note| note.text = "two".into(), Some(&events))
            .unwrap();
        assert!(documents.can_undo(&id));
        assert!(documents.undo_document(&id, Some(&events)).unwrap());
        assert_eq!(
            documents
                .read::<Note, _>(&id, |note| note.text.clone())
                .unwrap(),
            "one"
        );
        assert!(documents.redo_document(&id, Some(&events)).unwrap());
        assert_eq!(
            documents
                .read::<Note, _>(&id, |note| note.text.clone())
                .unwrap(),
            "two"
        );

        let snapshot = documents.recovery_snapshot(&id).unwrap();
        let recovered = DocumentManager::default();
        recovered.register_provider(provider.clone());
        recovered.register_codec(JsonDocumentCodec::<Note>::new("note"), ["json"]);
        let recovered_id = recovered.restore_recovery(snapshot, Some(&events)).unwrap();
        provider.seed(uri, br#"{"text":"external"}"#.to_vec());
        recovered.save(&recovered_id, &tasks, &events).unwrap();
        wait_until(|| {
            recovered
                .record(&recovered_id)
                .is_some_and(|record| record.state == DocumentState::Conflict)
        });
    }

    fn wait_until(predicate: impl Fn() -> bool) {
        for _ in 0..200 {
            if predicate() {
                return;
            }
            thread::sleep(Duration::from_millis(5));
        }
        panic!("condition not reached");
    }
}
