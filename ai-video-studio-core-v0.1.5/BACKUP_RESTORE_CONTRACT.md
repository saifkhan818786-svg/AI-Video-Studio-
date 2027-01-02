# Project Backup and Restore Contract

Status: **partially implemented; not yet closed**. This document distinguishes
verified runtime behaviour from remaining requirements. The core exposes
`Store::backup_to`, returning `BackupReceipt`, and
`Store::restore_from`, returning the canonical restored path.

## Implemented runtime behaviour

### Backup

- `Store::backup_to` requires an open `Store`; the Store retains its exclusive
  project lock for the call.
- The destination must use the `.avs` extension, its parent must resolve, and
  it must not resolve to the source project or an existing destination.
- A unique same-directory temporary file is reserved with create-new semantics.
- SQLite `VACUUM INTO` creates a consistent snapshot; the destination is bound
  as a SQL parameter rather than interpolated into SQL.
- The temporary database is validated read-only for application ID, schema
  version, schema fingerprint, `quick_check`, foreign-key violations, and
  readable project metadata.
- The file is synced, then published with a same-volume hard link. Hard-link
  publication is no-clobber: it fails rather than replacing a destination that
  appears concurrently. The temporary name is removed. On Unix, the parent
  directory is opened and synced before success is reported. If this
  post-publication sync fails, the API returns
  `CoreError::PublishedButNotDurable` with the already-published destination
  path. Callers must treat this as a published file with uncertain crash
  durability, not as an operation that left no destination.
- The API returns `BackupReceipt` with canonical path, project ID, captured
  revision, schema version, and byte length.

The receipt's project metadata is sampled immediately before `VACUUM INTO`.
This relies on the core's exclusive project-lock discipline: cooperating core
writers cannot modify the project during the backup call. A process that
bypasses the project lock and writes directly to SQLite is outside this
coordination guarantee.

### Restore

- The backup source must exist, use `.avs`, be a regular file, and pass the
  same read-only SQLite integrity/schema/project-metadata checks.
- Restore copies the source to a unique same-directory temporary file, validates
  that copy, syncs it, and publishes it with no-clobber hard-link semantics.
- Before publication, the copied temporary project is opened through the normal
  writable Store-open path using the project's exclusive lock. This verifies
  connection PRAGMAs, schema, and project metadata; it is closed and its
  temporary lock sidecar is removed before the copied database is synced.
- The source backup is not intentionally modified. Existing destinations are
  rejected and are not overwritten.
- Integration coverage proves restored project identity, revision, entities,
  and undo history survive; a restored project is opened through `Store::open`
  after publication in the test.

## Remaining requirements (not complete)

1. Deterministic stage hooks cover snapshot/copy, validation, normal-open
   validation, sync, and publication boundaries. A real filesystem regression
   now covers a non-directory parent for both backup and restore and verifies
   source/backup preservation plus temporary-file cleanup. Disk-full and
   platform-specific permission-denial conditions remain unverified because
   hosted runners do not provide a deterministic portable way to induce them.
2. Destination races, path aliases, and Unix symlinked-parent checks have
   regression coverage. Project-relative symlink containment is tested on Unix
   and Windows. External absolute final-symlink containment is tested on Unix
   and Windows. These platform-specific tests still require successful CI on
   all three operating systems and review of the actual results. Process-kill
   interruption recovery is not yet simulated.
4. Add broader backup-specific tests for concurrent readers and any future WAL
   mode. WAL is currently disabled; if enabled, test committed data still
   residing in WAL at snapshot time.
5. Exercise and document filesystem-specific durability behaviour. Hard-link
   publication is intentionally selected for no-clobber semantics; if a target
   filesystem does not support it, the operation must fail safely. The
   post-publication Unix directory-sync failure is represented by
   `PublishedButNotDurable`; the destination already exists and must not be
   blindly retried or treated as absent.

## Safety and integrity rules

- SQLite `.avs` remains the sole authority; no sidecar JSON state is introduced.
- Backup must not intentionally change source revision, journal, or shutdown state.
- Never replace an existing project or backup destination implicitly.
- Temporary files are created in the destination directory and cleanup targets
  only the temporary path reserved by the operation.
- A successful publication is the completion boundary; a generated temporary
  file is never by itself evidence of a completed backup.
- Do not copy runtime lock files into a restored project.
- Treat disk-full, permission, interrupted-process, and destination-race errors
  as recoverable failures; do not delete a known-good source or backup.

## Required automated tests before closing this contract

- Preserve project ID, revision, entities, and undo/redo history.
- Reject existing/source-equal destinations and invalid extensions without
  changing existing bytes.
- Reject corrupt databases and wrong application IDs without publication.
- Prove no-clobber behaviour when the destination exists or races into existence.
- Inject failures at backup snapshot, restore copy, validation, normal-open
  validation, file sync, publication, and post-publication directory sync.
  Pre-publication failures must leave no destination; a post-publication sync
  failure must return `PublishedButNotDurable` and leave a valid destination.
  Assert source/backup integrity and temporary-file cleanup in both cases.
- Validate the temporary restore through the normal Store-open path before
  publication and verify temporary lock-sidecar cleanup.
- Run and inspect Windows, macOS, and Linux CI evidence for the supported
  filesystem operations; do not close this contract on Linux-only evidence.
- If WAL is enabled later, verify committed WAL-resident data is included.

Do not mark this contract complete until all remaining requirements above have
automated evidence or an explicitly accepted, documented limitation.
