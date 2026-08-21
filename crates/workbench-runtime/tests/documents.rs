//! W0 repairs: explicit Save As collision policy and the separation between a document's
//! semantic version/save-point identity and its backing resource revision.

use egui_workbench_runtime::{
    DocumentError, DocumentManager, DocumentState, DocumentUri, EventHub, JsonDocumentCodec,
    MemoryResourceProvider, ReloadDirtyPolicy, ResourceFuture, ResourceProvider, ResourceRevision,
    ResourceSnapshot, SaveAsCollision, TaskRuntime,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Note {
    text: String,
}

const KIND: &str = "note";
const TARGET: &str = "memory://notes/target";

#[derive(Clone, Default)]
struct RacingResourceProvider {
    inner: MemoryResourceProvider,
}

impl ResourceProvider for RacingResourceProvider {
    fn scheme(&self) -> &'static str {
        "racing"
    }

    fn read(&self, uri: DocumentUri) -> ResourceFuture<ResourceSnapshot> {
        self.inner.seed(uri.clone(), b"racing writer".to_vec());
        Box::pin(async move { Err(egui_workbench_runtime::ResourceError::NotFound(uri)) })
    }

    fn write(
        &self,
        uri: DocumentUri,
        bytes: Vec<u8>,
        expected: Option<ResourceRevision>,
    ) -> ResourceFuture<ResourceRevision> {
        self.inner.write(uri, bytes, expected)
    }

    fn create(&self, uri: DocumentUri, bytes: Vec<u8>) -> ResourceFuture<ResourceRevision> {
        self.inner.create(uri, bytes)
    }
}

fn setup() -> (
    DocumentManager,
    MemoryResourceProvider,
    Arc<TaskRuntime>,
    EventHub,
) {
    let manager = DocumentManager::default();
    let provider = MemoryResourceProvider::default();
    manager.register_provider(provider.clone());
    manager.register_codec(JsonDocumentCodec::<Note>::new(KIND), [KIND]);
    let tasks = Arc::new(TaskRuntime::default());
    (manager, provider, tasks, EventHub::default())
}

fn wait_until(ready: impl Fn() -> bool) {
    for _ in 0..500 {
        if ready() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("condition not reached");
}

fn stored_bytes(
    provider: &MemoryResourceProvider,
    tasks: &TaskRuntime,
    uri: &str,
) -> Option<String> {
    tasks
        .block_on(provider.read(DocumentUri::new(uri)))
        .ok()
        .map(|snapshot| String::from_utf8(snapshot.bytes).unwrap())
}

#[test]
fn save_as_refuses_existing_target_unless_overwrite_is_explicit() {
    let (manager, provider, tasks, events) = setup();
    provider.seed(DocumentUri::new(TARGET), b"old contents".to_vec());

    let id = manager.create(
        KIND,
        Note {
            text: "draft".to_owned(),
        },
        None,
    );

    // Refuse is the default: an existing target must be reported, not silently replaced.
    let error = manager
        .save_as(
            &id,
            &DocumentUri::new(TARGET),
            SaveAsCollision::Refuse,
            &tasks,
            &events,
        )
        .unwrap_err();
    assert!(matches!(error, DocumentError::AlreadyExists(uri) if uri.as_str() == TARGET));
    assert_eq!(
        stored_bytes(&provider, &tasks, TARGET).as_deref(),
        Some("old contents")
    );
    // The refused save must not mark the document saved.
    let record = manager.record(&id).unwrap();
    assert!(record.dirty());
}

#[test]
fn save_as_overwrite_replaces_target() {
    let (manager, provider, tasks, events) = setup();
    provider.seed(DocumentUri::new(TARGET), b"old contents".to_vec());

    let id = manager.create(
        KIND,
        Note {
            text: "draft".to_owned(),
        },
        None,
    );
    manager
        .save_as(
            &id,
            &DocumentUri::new(TARGET),
            SaveAsCollision::Overwrite,
            &tasks,
            &events,
        )
        .unwrap();

    wait_until(|| {
        manager
            .record(&id)
            .is_some_and(|record| record.saved_revision == record.revision)
    });
    assert_eq!(
        manager
            .record(&id)
            .unwrap()
            .uri
            .as_ref()
            .map(egui_workbench_runtime::DocumentUri::as_str),
        Some(TARGET)
    );
    let stored = stored_bytes(&provider, &tasks, TARGET).unwrap();
    assert!(stored.contains("draft"), "target not replaced: {stored}");
}

#[test]
fn save_as_refuse_does_not_overwrite_a_target_created_after_preflight() {
    let manager = DocumentManager::default();
    let provider = RacingResourceProvider::default();
    manager.register_provider(provider.clone());
    manager.register_codec(JsonDocumentCodec::<Note>::new(KIND), [KIND]);
    let tasks = TaskRuntime::default();
    let events = EventHub::default();
    let id = manager.create(
        KIND,
        Note {
            text: "draft".into(),
        },
        None,
    );
    let target = DocumentUri::new("racing://notes/target");

    manager
        .save_as(&id, &target, SaveAsCollision::Refuse, &tasks, &events)
        .unwrap();
    wait_until(|| {
        manager
            .record(&id)
            .is_some_and(|record| record.state == DocumentState::Conflict)
    });
    let stored = tasks.block_on(provider.inner.read(target)).unwrap();
    assert_eq!(stored.bytes, b"racing writer");
}

#[test]
fn semantic_revision_survives_external_resource_change_and_reload() {
    let (manager, provider, tasks, events) = setup();
    let uri = "memory://notes/doc";
    provider.seed(
        DocumentUri::new(uri),
        serde_json::to_vec(&Note {
            text: "v1".to_owned(),
        })
        .unwrap(),
    );

    let id = manager
        .open(DocumentUri::new(uri), Some(KIND.into()), &tasks, &events)
        .unwrap();
    wait_until(|| {
        manager
            .record(&id)
            .is_some_and(|record| record.state == DocumentState::Ready)
    });
    let opened = manager.record(&id).unwrap();
    assert_eq!(opened.revision, 1);
    assert_eq!(opened.saved_revision, 1);
    assert_eq!(opened.resource_revision, Some(ResourceRevision("1".into())));

    // A local edit advances only the semantic revision.
    manager
        .edit::<Note, _>(&id, |note| note.text = "v2".to_owned(), None)
        .unwrap();
    let edited = manager.record(&id).unwrap();
    assert_eq!(edited.revision, 2);
    assert!(edited.dirty());

    // The backing resource changes externally under a different revision identity.
    provider.seed(
        DocumentUri::new(uri),
        serde_json::to_vec(&Note {
            text: "external".into(),
        })
        .unwrap(),
    );

    // A dirty document refuses an ambiguous reload...
    let error = manager
        .reload(&id, ReloadDirtyPolicy::Refuse, &tasks, &events)
        .unwrap_err();
    assert!(matches!(error, DocumentError::Dirty(ref d) if d == &id));
    // ...and an explicit discard reloads the external state.
    manager
        .reload(&id, ReloadDirtyPolicy::Discard, &tasks, &events)
        .unwrap();
    wait_until(|| {
        manager
            .record(&id)
            .is_some_and(|record| record.resource_revision == Some(ResourceRevision("2".into())))
    });
    let reloaded = manager.record(&id).unwrap();
    // The semantic version keeps its own monotonic identity; it is never reset to or derived
    // from the backing resource revision.
    assert_eq!(reloaded.revision, 3);
    assert_eq!(reloaded.saved_revision, reloaded.revision);
    assert!(!reloaded.dirty());
    assert_eq!(
        reloaded.resource_revision,
        Some(ResourceRevision("2".into()))
    );
    let text = manager
        .read::<Note, _>(&id, |note| note.text.clone())
        .unwrap();
    assert_eq!(text, "external");
}
