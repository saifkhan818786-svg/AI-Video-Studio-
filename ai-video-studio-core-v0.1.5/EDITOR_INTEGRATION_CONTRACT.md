# Editor Integration Contract (Core v0.1.5)

Status: implementation-facing contract for the first Tauri 2/UI adapter. This
document describes the Rust API and the desktop command bridge implemented in
Part 2. Later preview, render, and AI services remain outside this contract.

## Authority and ownership

- The `.avs` SQLite database is the only authoritative project state.
- Rust `Store` owns project reads, mutations, revision checks, history, backup,
  restore, and media-path validation.
- React/UI code must not open SQLite, write project files, or calculate timeline
  ticks independently.
- The UI may keep temporary interaction state (selection, drag preview, panel
  visibility), but committed project state must come from Rust snapshots.
- Do not introduce a parallel authoritative JSON project file.

## Project lifecycle

The Tauri command adapter exposes these Rust-owned operations:

- `Store::create(path, name, ProjectConfig)` creates a new `.avs` project.
- `Store::open(path)` opens an existing project and acquires its exclusive
  project lock. A second writer must receive the project-in-use error.
- `Store::info()` returns project identity, name, revision, ID allocator state,
  and clean-shutdown state.
- `Store::config()` returns the authoritative sequence frame rate and audio
  sample rate from the SQLite project.
- `Store::save()` flushes the committed project file and its parent directory
  before the UI reports an explicit Save success.
- `Store::close(self)` marks clean shutdown and releases the project lock.
- `Store::backup_to(destination)` creates a validated new-destination backup.
- `Store::restore_from(backup, destination)` restores to a new destination;
  it must not overwrite an existing project.

The UI must not keep a long-lived writable project connection outside the Rust
application state. Tauri setup/teardown must own the Store lifecycle.

## Read APIs

- `get_entity(&EntityId)` returns one optional immutable entity snapshot.
- `list_entities(Option<EntityKind>)` returns a stable ordered snapshot; use
  `Track`, `Clip`, or `Asset` filters when populating timeline/media-bin views.
- `media_availability(&EntityId)` reports `Online`, `Missing`,
  `Inaccessible`, or `Unresolved` without changing the project revision.
- `open_asset_media(&EntityId)` returns a retained, read-only capability file
  handle; keep it in Rust and never reopen a raw media path from the UI.
- `next_undo_revision()` returns the exact next editable journal revision for
  Undo, or `None`.
- `next_redo_revision()` returns the exact next editable journal revision for
  Redo, or `None`. 
- `config()` and `save()` expose sequence configuration and explicit durable
  save without allowing the UI to access SQLite or the filesystem.

The history target queries are read-only. Pair the returned target revision with
`Store::info().revision` when calling Undo/Redo. A stale target or revision
must be handled as a history/revision conflict; refresh state instead of
guessing another target.

## Mutation protocol

All committed timeline/entity edits go through `Store::execute(&CommandBatch)`.

A command batch contains:

- a unique transaction ID (maximum 64 ASCII alphanumeric or `._:-` characters);
- `expected_revision`, copied from the latest `ProjectInfo.revision`;
- `origin` (`Ui`, `Ai`, or `System`);
- a short label;
- one or more typed commands.

The core validates the expected revision, applies the batch in an immediate
SQLite transaction, records the journal entry, and advances the project
revision. Use a new transaction ID for a new user action. Retry an uncertain
request only with the identical transaction ID and identical request data;
reusing an ID with different data is an idempotency conflict.

Supported command families include:

- create/rename track;
- create asset;
- create clip from an asset;
- move, trim, and split clip;
- set or clear an asset media locator;
- delete an entity.

Use `dry_run` for a non-committing preview. A dry run rolls back and must not
advance the revision or write history.

## Timeline time contract

- Timebase: `141,120,000` integer ticks per second.
- Persisted timeline positions and durations are integer `i64` ticks.
- Rational conversions use checked integer arithmetic and `i128` intermediates.
- Supported sequence rates are the exact eight rates defined in
  `src/time.rs`; unsupported rates must be rejected.
- Never use JavaScript floating-point seconds as authoritative timeline values.
- The Part 2 UI sends integer frame positions to narrow Tauri commands. Rust
  reads the project's validated frame rate and performs all frame/tick
  conversion and rounding.
- Rust owns all frame/tick conversion and rounding rules.

## Serialization boundary for Tauri

The current public model is not a ready-made Tauri wire schema:

- `Command` and `CommandBatch` implement Serde serialization.
- `ProjectConfig`, `ProjectInfo`, `EntitySnapshot`, `CommandReceipt`,
  `Preview`, and `MediaAvailability` are Rust domain types, not all of which
  derive Serde traits.
- `EntitySnapshot.data_json` is canonical JSON text and must be treated as
  opaque project data by the UI.

The Tauri layer must define explicit request/response DTOs and map them to/from
these core types. Do not add Serde derives to domain types merely to make the
frontend compile without reviewing the public contract. Keep filesystem paths
and Store handles inside Rust; expose only the minimum necessary result fields.

## Error handling

The adapter must preserve distinguishable core failures, at minimum:

- invalid command/configuration or unsupported rate;
- project not found, already in use, wrong application ID, unsupported schema,
  or corrupt project;
- revision conflict and history conflict;
- idempotency conflict and uncertain transaction outcome;
- media missing/inaccessible/unresolved;
- backup/restore publication and durability errors.

Do not turn every error into a generic success-shaped response. For
`PublishedButNotDurable`, the destination file already exists; the UI must
show its path and must not blindly retry as though nothing was published.

## Media file-handle protocol

- Use `Store::open_asset_media(asset_id)` to obtain a read-only media
  file handle after checking the asset's locator and availability.
- Keep the returned handle in the Rust media/preview layer. Do not send a
  filesystem path to the frontend and then reopen it from JavaScript.
- Project-relative opens are rooted at the directory containing the `.avs`
  project and reject traversal or symlink escape.
- External absolute paths are opened relative to the selected parent directory
  capability. The final path component cannot redirect access outside that
  selected parent through a symlink.
- A file handle is a snapshot of the opened file object: if the user relinks the
  asset later, consumers must request a new handle rather than assume an old
  handle tracks the new locator.
- This API is read-only. Managed-media copy/move/write operations are not part
  of the current core contract.

## Undo/Redo UI protocol

1. Read `ProjectInfo.revision`, `next_undo_revision`, and
   `next_redo_revision`.
2. Enable Undo only when the undo target is `Some(revision)`; enable Redo only
   when the redo target is `Some(revision)`.
3. Send the selected target and the same observed current revision to
   `undo` or `redo`, with a fresh transaction ID.
4. After success, refresh project info, entities, and both history targets.
5. On revision/history conflict, refresh state and explain that the project
   changed; do not retry with a guessed revision.

## System-origin mutation policy

All project-content mutations submitted through `Store::execute` are recorded
as ordinary editable journal entries and participate in Undo/Redo, regardless
of whether the origin is `Ui`, `Ai`, or `System`. There is no supported
non-undoable system-origin project-content mutation path in this core. Startup
metadata and clean-shutdown bookkeeping are internal lifecycle metadata, not
user-content edits. Any future non-undoable maintenance operation must use a
separate explicit API and add a reviewed journal/recovery policy before it is
introduced; do not bypass the command engine or mutate entity rows directly.

## Explicit non-goals of this contract

This core does not yet provide media probing, thumbnail/waveform generation,
proxy generation, playback/preview, rendering/export, colour grading,
transitions, or a Tauri bridge. Those must be implemented and verified as
separate work; the UI must not imply they are available before then.
