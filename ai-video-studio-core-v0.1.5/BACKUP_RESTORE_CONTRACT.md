# Project Backup and Restore Contract (Draft)

Status: draft contract with a first runtime implementation in progress.
The core currently exposes `Store::backup_to` and `Store::restore_from`,
both returning the canonical destination path. The implementation validates
application ID, schema version/fingerprint, SQLite quick-check, foreign keys,
and project metadata before publication. Restore is limited to a new
non-existing `.avs` destination and uses no-clobber publication.

This contract remains open: the richer backup receipt (project ID, captured
revision, schema version, and byte length), deterministic failure injection,
and full cross-platform verification have not yet been completed. Do not
describe the contract or the backup/restore milestone as fully closed until
those gaps are resolved.

## Goals

- Preserve a recoverable, self-contained SQLite `.avs` project snapshot.
- Never report a backup as successful until the snapshot is fully written,
  closed, validated, and durably published.
- Never overwrite an existing project or backup destination implicitly.
- Keep the source project unchanged if backup or restore fails.
- Make recovery checks deterministic and testable on Windows, macOS, and Linux.

## Backup API behaviour

The future core API should accept an explicit destination path and return a
receipt containing the canonical destination, project ID, source revision,
schema version, and byte length.

1. Require the source `.avs` Store to be open and hold its existing exclusive
   project lock for the entire snapshot operation.
2. Reject a destination equal to the source, an existing destination, a
   directory, an unsupported extension, or a path whose parent cannot be
   safely resolved. Do not silently replace files.
3. Create a unique temporary file in the destination directory using
   create-new semantics. Keeping the temporary file on the destination volume
   allows an atomic final rename.
4. Use SQLite's supported consistent snapshot mechanism. Prefer
   `VACUUM INTO` with a safely bound/escaped destination strategy, or the
   SQLite online backup API if a suitable Rust wrapper is selected. Never
   copy the live database file with ordinary filesystem copy while SQLite may
   be writing it.
5. Close the snapshot connection, sync the temporary file, then validate it
   read-only: application ID, supported schema version, schema fingerprint,
   `PRAGMA quick_check`, and `PRAGMA foreign_key_check`.
6. Publish only after validation. Use a platform-appropriate no-clobber atomic
   publication strategy; if that cannot be guaranteed, fail safely rather
   than overwrite an existing destination.
7. Sync the parent directory where the platform supports it. On any error,
   remove only the temporary file created by this operation and leave the
   source and any pre-existing destination untouched.

A backup is a point-in-time snapshot. Edits made after the captured revision
are not part of that backup. The receipt must report the captured revision,
not a later value read after the snapshot.

## Restore API behaviour

Restore must initially be implemented as **restore to a new destination**,
not in-place replacement of an open project.

1. Require an existing backup file and a new, non-existing destination with
   the `.avs` extension. Reject source and destination resolving to the same
   file.
2. Validate the backup before publication using read-only SQLite checks:
   application ID, supported schema version, schema fingerprint,
   `quick_check`, and `foreign_key_check`.
3. Copy or snapshot the validated backup into a unique temporary file in the
   destination directory. Do not mutate the backup.
4. Re-open the temporary restored project through the normal core validation
   path, including connection PRAGMAs and project metadata checks.
5. Close and sync it, then publish atomically without replacing an existing
   destination. Clean up the temporary file on failure.
6. The restored project retains the project ID, revision, entities, and
   journal from the backup. The normal exclusive lock is acquired only when
   the restored project is opened for use.
7. Do not copy a live `.lock` file from the backup/source. Lock files are
   runtime coordination artifacts, not project data.

## Safety and integrity rules

- Do not use a sidecar JSON file as an authority for project state.
- Do not change the source project's revision, journal, or clean-shutdown
  marker merely to create a backup.
- Never use a timestamp or random filename alone as proof that a backup is
  complete; publication is the completion boundary.
- Never delete or replace the only known-good source or backup on a failed
  operation.
- Avoid following attacker-controlled symlinks when creating temporary or
  destination files. Reuse the project's capability-based filesystem policy
  as it matures; document any platform-specific limitation.
- Treat disk-full, permission, interrupted process, and destination race
  failures as ordinary recoverable errors.
- If WAL is introduced later, snapshot correctness must be verified with
  committed transactions that still reside in the WAL. Do not assume a plain
  file copy is sufficient.

## Required automated tests

- Backup of a valid project preserves project ID, revision, entities, and
  undo/redo journal state.
- Backup remains internally consistent while a second connection attempts
  concurrent reads; writes remain governed by the project lock.
- Backup destination exists, equals source, is a directory, or has invalid
  extension: reject without modifying existing bytes.
- Simulated snapshot, validation, sync, and publication failures leave the
  source unchanged and remove the operation's temporary file when possible.
- A corrupt database, wrong application ID, unsupported schema, failed
  quick-check, or foreign-key violation is never published as a valid backup.
- Restore into a new path preserves project ID, revision, entities, and
  history; the restored project can be opened normally after publication.
- Restore rejects a corrupt backup and a pre-existing destination without
  modifying either.
- Cross-platform tests cover destination races, no-clobber publication, path
  aliases, symlinked parents, and cleanup after interrupted operations.
- If WAL is enabled in a future release, add a test where committed data is
  present in WAL before snapshotting.

## Implementation boundary

This contract does not select a Rust backup crate, add public API types, alter
the SQLite schema, or implement backup/restore. Those choices must be made in
the implementation PR after inspecting the pinned dependency set and testing
the chosen SQLite mechanism on all supported CI platforms.
