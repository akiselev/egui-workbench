# Documents

## Model

`DocumentManager` is a thread-safe erased document store with typed access at API boundaries. Each `DocumentRecord` tracks:

- `DocumentId`;
- optional `DocumentUri`;
- `DocumentKind`;
- `revision` and `saved_revision`;
- provider resource revision;
- loading/ready/saving/conflict/failed/closed state;
- autosave policy and error state.

Dirty state is derived from revisions.

## Providers and codecs

A `ResourceProvider` owns a URI scheme and loads/stores bytes plus a `ResourceRevision`. Built-ins include memory and file providers.

A `DocumentCodec` owns one `DocumentKind` and decodes/encodes the erased typed model. `JsonDocumentCodec<T>` supplies the common serde path. Extensions can be mapped to codecs for kind inference.

## Open

`open(uri)` creates a loading record immediately, then schedules provider read and codec decode through `TaskRuntime`. Completion installs the model and publishes `DocumentOpened`; failure records a failed state and publishes `DocumentFailed`.

## Editing and history

`edit<T>` verifies the concrete model type, snapshots it through its codec, applies the mutation, increments revision, appends document history, clears redo, and publishes `DocumentChanged`.

`undo` and `redo` restore serialized snapshots into only that document and advance revision. Reload clears stale edit history.

## Save and conflicts

Saving snapshots the current encoded bytes and the provider resource revision. The provider performs optimistic replacement. A mismatch moves the document to `Conflict` and publishes `DocumentConflict`.

Resolution options:

- `Overwrite` — save while bypassing the expected revision;
- `Reload` — replace in-memory state from backing resource;
- `SaveAs(uri)` — choose another resource.

A document edited while its save is in flight remains dirty after that save completes. A close request during save waits for completion and closes only if the saved revision is still current.

## Recovery

`recovery_snapshots()` captures dirty documents including encoded content and backing resource revision. Restoring a snapshot reconstructs dirty state. Keeping the observed backing revision is deliberate: if the resource changed while the application was down, the next save reports a conflict rather than overwriting it.

## Editor panes

A pane that represents a document returns its ID from `Pane::document`. The shell uses this to decorate dirty tabs and to coordinate closing the last view. Closing one of multiple views does not close the document; closing the last dirty view enters the managed close protocol.
