# AI Video Studio — Storage + Command Engine Contract (Core V1)

Status: implementation contract / review draft. This document does **not** claim a compiled Rust implementation. It is designed to guide the first `avs-core` implementation without touching the user's laptop.

## 1. Non-negotiable invariants

1. The `.avs` SQLite database is the sole authority for project state. No parallel authoritative JSON project file.
2. `avs-core` is a pure Rust library. It has no Tauri, React, FFmpeg, network, AI-provider, or UI dependency.
3. All writes go through one command engine and one serialized writer. UI code never writes SQL or calculates timeline ticks.
4. A complete user action or AI plan is one SQLite transaction and one undo step, regardless of how many individual commands it contains.
5. Every committed journal action advances `project.revision` exactly once. The current candidate SQL trigger performs this during journal insertion.
6. An error before COMMIT leaves entities, journal, undo state, and revision unchanged.
7. All persisted timeline values are signed SQLite INTEGER values in ticks. Timebase remains provisionally 141,120,000 ticks/second; `time.rs` is not frozen until compiled and tested.
8. The engine does not read/write arbitrary filesystem paths in Core V1. Media path handling is a later, separately reviewed boundary.

## 2. Module boundaries

Suggested crate layout:

```text
avs-core/
  Cargo.toml
  src/
    lib.rs          # public API; exports only stable domain types
    error.rs        # typed errors; no stringly-typed control flow
    time.rs         # rational/tick math; signed source PTS, checked arithmetic
    model.rs        # Project, Entity, Clip, Track, Asset, IDs
    command.rs      # command DTOs and canonical serialization
    rules.rs        # pure validation; no database or filesystem access
    store/
      mod.rs        # Store and connection ownership
      open.rs       # open/create, pragmas, identity checks
      migrate.rs    # versioned migrations and atomic migration transaction
      journal.rs    # journal lookup/append, undo/redo frontier
      entities.rs   # entity read/write helpers
    engine.rs       # validate -> transact -> mutate -> journal -> commit
```

`rules.rs` must be deterministic and side-effect free. `store/` is the only module allowed to issue SQL. `engine.rs` coordinates them. Do not expose a generic `execute_sql`, generic file-write, or arbitrary path API.

## 3. Connection/open contract

For **every** SQLite connection, before beginning any transaction:

1. Open with read/write flags appropriate to the operation; do not silently create a new project when opening an existing path fails.
2. Execute `PRAGMA foreign_keys = ON;` and read it back. If the result is not `1`, fail opening.
3. Set and verify a bounded `busy_timeout` (initial candidate: 5 seconds; make it a named constant, not scattered literals).
4. Verify `PRAGMA application_id == 1096176433` and `PRAGMA user_version` is a supported migration version. Reject unknown/future versions; never overwrite them.
5. Verify the singleton project row exists for an opened project and that stored `ticks_per_second == 141120000` and `max_duration_ticks == 50803200000000`.
6. Verify the complete schema fingerprint for the supported `user_version`: compare all non-`sqlite_%` tables, indexes, views and triggers (type, name and normalized SQL, sorted deterministically) against a fingerprint embedded in the binary. Reject missing, altered **or extra** schema objects; do not attempt an automatic repair of a tampered project.
7. Before reading project-controlled schema objects, set `PRAGMA trusted_schema=OFF` and enable SQLite defensive mode (`SQLITE_DBCONFIG_DEFENSIVE`) through the connection API. Verify the settings where the API permits.
8. Read `clean_shutdown`. If it is `0`, run `PRAGMA quick_check` and reject any result other than exactly `ok`; also run `PRAGMA foreign_key_check` and reject any returned row. SQLite's own WAL/journal recovery remains authoritative; do not replay the app journal as SQLite recovery.
9. For a new project only, create the database at a unique temporary path in the destination directory, create the schema and singleton row in one transaction, close the database, flush the database file and parent directory where supported, then atomically rename into place. Do not expose a partially initialized `.avs` path.
10. WAL and `synchronous=FULL` are candidate durability settings, not yet approved as frozen policy. Apply them only after tests cover WAL sidecars, checkpoint/close, disk-full, and backup behavior.

`foreign_keys` is per connection; setting it in a migration file is insufficient. Every reader and writer connection must enable and verify it. Never run a transaction before connection checks complete. The writer also holds an OS-backed exclusive project lock for the lifetime of the open project; a mere lock-file-exists check is insufficient because stale files must not block forever. Return `ProjectInUse` when another process owns the lock. SQLite `busy_timeout` remains a bounded secondary safeguard, not the single-instance mechanism.

The migration runner executes each migration as one `BEGIN IMMEDIATE` transaction. DDL and data changes are inside the transaction; `application_id` and `user_version` are stamped only at the very end, immediately before `COMMIT`. If any statement fails, explicitly roll back and do not accept the database as migrated. Existing project migrations must be versioned; never rewrite an already-released migration in place.

### 3.1 Schema fingerprint encoding (H1 implementation contract)

The v1 fingerprint input is the complete ordered set returned by:

```sql
SELECT type, name, tbl_name, sql
FROM sqlite_schema
WHERE type IN ('table','index','view','trigger')
  AND name NOT LIKE 'sqlite_%'
ORDER BY type, name, tbl_name;
```

Encode each row as a four-element tuple in that exact order. Encode the ordered
list as UTF-8 JSON with no insignificant whitespace, stable array ordering, and
no Unicode normalization. Compute SHA-256 over those bytes and compare it with
the schema fingerprint embedded in the binary for that migration version. A
missing, modified, renamed, or extra user schema object is a hard open failure;
never repair it automatically. A NULL `sql` value for a non-internal object is
also a hard failure. Do not include `sqlite_%` implementation objects.

The current v0.1.4 migration reference digest on SQLite 3.46.1 is
`ebd62f05318476f81cc9fd739d2f45e30d9b9cebb90e5399080f5d921e1e3b67`. This is a
**candidate reference**, not yet a release constant: the app must pin its SQLite
implementation/version (prefer the bundled SQLite build), then regenerate and
verify the digest in Rust integration tests before freezing it. Schema migrations
that intentionally change objects require a new migration-specific digest.

The fingerprint is a tamper detector for the declared SQLite schema, not a
cryptographic authenticity guarantee for the database file or its contents.

## 4. Command API shape

The public API should express intent, not expose SQL:

```rust
pub struct CommandBatch {
    pub transaction_id: TransactionId,
    pub expected_revision: i64,
    pub origin: CommandOrigin, // Ui | Ai | System
    pub label: String,
    pub commands: Vec<Command>,
}

pub enum Command {
    CreateTrack { track: TrackDraft },
    RenameTrack { track_id: EntityId, name: String },
    CreateClip { clip: ClipDraft },
    MoveClip { clip_id: EntityId, track_id: EntityId, start: Ticks },
    TrimClip { clip_id: EntityId, source_in: Ticks, source_out: Ticks },
    DeleteEntity { entity_id: EntityId },
}
```

This is illustrative, not a frozen API. Add only commands whose rules and inverse snapshots are specified. No generic patch/set-field command in V1. Reject empty batches, oversized batches, duplicate IDs, unknown fields, invalid UTF-8/JSON, and values outside explicit limits. Command and label byte limits must be enforced in Rust before serialization as well as by SQL where applicable.

### Idempotency

- `transaction_id` is unique.
- On a retry, look up the existing journal row **before** checking `expected_revision`.
- If the same transaction ID has byte-identical canonical `commands_json` and matching immutable request metadata, return the original receipt without writing or incrementing revision.
- Compare the immutable request tuple explicitly: `kind`, `origin`, `label`, `ref_rev`, canonical `commands_json`, and the original `expected_revision` (`journal.rev - 1`). `transaction_id` is the lookup key.
- For undo/redo, `commands_json` and `changes_json` are exactly `[]`; `ref_rev` identifies the edit being undone/redone. The inverse/forward entity snapshots are always derived from the referenced edit, never copied into an undo/redo row.
- A retry of an already-committed transaction returns its original receipt even if that edit has subsequently been undone or its redo state has changed. Perform this lookup before current revision/frontier checks.
- If the same transaction ID is reused with different payload/metadata, return `IdempotencyConflict`.
- Canonical serialization must be deterministic: stable field order/representation, no floating-point values, no nondeterministic map iteration.

## 5. Execute-batch transaction protocol

All steps below occur on the single writer connection:

1. Validate request shape and canonicalize/serialize commands before taking the write lock where safe.
2. `BEGIN IMMEDIATE`.
3. Check idempotency key. Exact retry returns prior receipt; conflicting reuse aborts.
4. Read current project revision. Require exact equality with `expected_revision`; otherwise return `RevisionConflict { expected, actual }`.
5. Load only the entities needed by the batch. Validate entity kinds, references, and all command preconditions against a coherent transaction snapshot.
6. Run pure domain rules: IDs and names, clip parent must be a track, source range positive, timeline range within project cap, frame alignment where required, no invalid overlaps if that rule is part of the V1 model, and all arithmetic checked.
7. Build a complete in-memory mutation plan. It must contain each entity's exact `before` image (or null if absent) and exact `after` image (or null if deleted). Reject contradictory duplicate mutations to one entity unless the planner deliberately folds them into one final before/after pair.
8. Apply all entity mutations. Deferred composite foreign keys allow parent/child insertion or deletion order within the transaction, but the complete relationship graph must be valid at COMMIT.
9. Insert exactly one `journal` row with `rev = current_revision + 1`, `kind='edit'`, `undo_state='applied'`, the full command array, and the complete changes array. Do not manually update project revision; the SQL trigger does it atomically.
10. Run `PRAGMA foreign_key_check` before COMMIT. Any returned row is a deferred relationship failure and must produce the same validation verdict as a real COMMIT; this check is mandatory for normal edits, undo, redo and dry-run.
11. COMMIT. If COMMIT fails, explicitly attempt ROLLBACK. A deferred-FK COMMIT failure may leave the transaction open. If COMMIT or ROLLBACK fails with an I/O/durability error such that the outcome cannot be established, return `CommitOutcomeUnknown`/`RollbackFailed`, poison and close the writer connection, reopen the project, reload the revision, and let the caller retry with the same `transaction_id`. Never reuse a connection after `RollbackFailed` or an unknown commit outcome.
11. Return a receipt containing transaction ID, committed revision, and affected entity IDs. Never return success before COMMIT succeeds.

Any failure in steps 3–10 rolls back the whole batch. The SQL trigger advances revision on journal insertion, so the journal insert must be the final logical mutation before COMMIT.

## 6. `changes_json` contract for undo/redo

The schema currently validates that `changes_json` is a JSON array, not its internal semantics. The engine must validate it before any write. Proposed entry shape:

```json
{
  "entity_id": "stable-id",
  "before": null,
  "after": {
    "id": "stable-id",
    "kind": "track",
    "name": "Video 1"
  }
}
```

Rules:

- `before` and `after` are either null or complete canonical entity records; never partial patches.
- At least one side is non-null, and before != after.
- The embedded entity ID must equal `entity_id` on both sides.
- The record's `kind`, `parent_id`, and JSON fields must agree with the SQL columns and the migration's checks.
- Each entity ID appears at most once in one changes array after folding.
- For an edit, the database must match every `before` image immediately before applying the edit. This prevents stale plans from overwriting newer state.
- For undo, expected current state is the original edit's `after`; restore `before` (delete when `before` is null).
- For redo, expected current state is original edit's `before`; restore `after` (delete when `after` is null).
- Apply all inverse/forward entity changes in one `BEGIN IMMEDIATE` transaction. Recheck expected images inside that transaction.
- Deferred FK validation must pass at COMMIT. A failed inverse/forward application must not append the undo/redo journal row or advance revision.

The journal lifecycle triggers validate which edit may be undone/redone and automatically transition its `undo_state`. A state transition is legal only while processing the newest matching journal action: `undo` for `applied -> undone`, `redo` for `undone -> applied`, or a new `edit` for `undone -> discarded`. Direct updates are rejected. Undo/redo rows must have `commands_json='[]'` and `changes_json='[]'`; they derive snapshots from `ref_rev`. The engine still applies the referenced edit's entity snapshots in the same transaction. Do **not** manually update `undo_state` in Rust.

## 7. Undo and redo transaction protocol

For `undo(target_rev, expected_revision, transaction_id)`:

1. `BEGIN IMMEDIATE`; perform idempotency check.
2. Require project revision equals expected revision.
3. Load target journal row; require it is an `edit` and is the latest `applied` edit. SQL trigger independently enforces this at journal insertion.
4. Validate and apply inverse `changes_json` as described above.
5. Insert one journal row with `kind='undo'`, `ref_rev=target_rev`, `undo_state='record'`, `commands_json='[]'` and `changes_json='[]'`. The referenced edit is the single source of truth for the inverse snapshot.
6. The SQL triggers transition the target edit to `undone` and advance project revision.
7. COMMIT; return receipt.

Redo follows the same protocol, but the target must be the oldest currently `undone` edit and the forward `after` images are restored. A new edit automatically discards the redo stack in SQL. The engine must not attempt to revive discarded entries.

Important: SQL `journal` triggers protect ordering/state, but they cannot prove that Rust applied the entity snapshots correctly. That proof belongs in Rust integration tests.

## 8. Dry-run contract

Dry-run executes the same validation and mutation path inside a write transaction, then runs `PRAGMA foreign_key_check` before always rolling back. This explicit check is required because SQLite deferred foreign keys are checked at COMMIT, while dry-run deliberately does not COMMIT. A dry-run must return the same validation verdict as the equivalent real transaction, including deferred-FK failures, and must not leave entity changes, journal rows, undo-state changes, revision changes, allocated IDs, caches or in-memory counters advanced. Return a preview of intended operations and warnings. Do not implement dry-run as a separate weaker validator.

## 9. Initial typed errors

At minimum:

- `ProjectNotFound`, `UnsupportedSchemaVersion`, `WrongApplicationId`, `ForeignKeysUnavailable`
- `InvalidCommand`, `EmptyBatch`, `LimitExceeded`, `InvalidEntityKind`, `EntityNotFound`
- `RevisionConflict`, `IdempotencyConflict`, `HistoryConflict`, `NothingToUndo`, `NothingToRedo`
- `InvalidTime`, `ArithmeticOverflow`, `OutOfProjectRange`, `FrameAlignmentError`
- `SqliteBusy`, `SqliteLocked`, `DiskFull`, `ReadOnly`, `CorruptProject`, `NotDatabase`, `IoFailure`, `CommitFailed`, `CommitOutcomeUnknown`, `RollbackFailed`, `ProjectInUse`

Errors crossing the UI boundary should be stable machine-readable codes plus safe explanatory text. Never expose raw SQL or filesystem internals as user-facing instructions.

## 10. Required tests before calling the engine reliable

### Pure Rust tests
- Signed rational PTS conversion including negative values and tie rounding.
- FrameRate validation independent of frame count; common frame/sample rates exactness.
- Overflow, 100-hour cap, negative timeline positions vs negative source timestamps (separate domain rules).
- Command canonicalization determinism and payload byte limits.
- Every command rule has valid and invalid cases.

### SQLite integration tests (real `rusqlite`, not Python-only)
- Open every reader and writer connection with foreign keys enabled and verified; verify `trusted_schema=OFF`, defensive mode and schema fingerprint.
- Reject wrong application ID, unsupported/future user_version, missing project row, corrupted DB.
- Create project atomically through temp-path + close/flush/rename; simulate failure before completion and verify no valid partial project. Simulate partial migration and verify both schema and version stamps roll back.
- Batch with multiple commands creates one journal row and one revision increment.
- Mid-batch validation/SQL failure rolls back all entity and journal changes.
- Two writers with same expected revision: exactly one succeeds; other receives revision conflict or bounded busy error.
- Exact idempotent retry returns same receipt and does not increment revision; changed payload with same ID conflicts.
- Undo/redo correctly restores full entity snapshots including create/update/delete and parent/child groups.
- Out-of-order undo/redo rejected; new edit discards redo stack.
- Dry-run/real-commit deferred-FK verdict equivalence; run `foreign_key_check` before dry-run rollback.
- COMMIT busy/failure behavior is handled without false success; disk-full and process interruption tests; poison/reopen after unknown outcome.
- Reopen after abrupt process termination; verify SQLite integrity and application-level project invariants; when `clean_shutdown=0`, run `quick_check` and FK validation.
- Tampered schema: missing, modified and extra triggers/indexes/tables are rejected by fingerprint before project operations.
- NUL/control-character/Unicode limits on every bounded text field; JSON missing keys, wrong types and mismatched `kind` are rejected.
- `next_id` never decreases; committed create IDs are never reused by undo; local references between commands in one batch resolve deterministically.
- Model-based random edit/undo/redo sequences: folding the immutable edit journal always reconstructs the entity table.
- Backup/restore round-trip including WAL state; never delete the last known-good backup.

### Acceptance gate
Do not freeze schema or time arithmetic until: (a) Rust compiles in free isolated CI, (b) all pure Rust and `rusqlite` integration tests pass, (c) migration/recovery/backup tests pass, (d) independent Claude and Gemini reviews have no unresolved high-severity findings, and (e) all third-party crate licenses are checked against the intended distribution model.

## 11. Snapshot and ID decisions (candidate, not frozen)

- `entities` contains only the canonical entity columns (`entity_id`, `kind`, `parent_id`, `parent_kind`, `data_json`). `created_revision` and `updated_revision` are excluded: they were not part of the before/after snapshot contract and cannot be restored consistently by the current journal model.
- `project.next_id` is an engine-owned, monotonically increasing allocation counter. It may only increase. A committed create consumes an ID permanently; undoing that create does not decrement/reuse the counter. Failed transactions and dry-runs do not consume IDs. The engine preallocates IDs for a batch and resolves explicit local references to entities created earlier in that same batch.
- All bounded SQL text fields use both character and byte limits and reject embedded NUL. Rust additionally rejects prohibited control characters before SQL. Journal `commands_json` and `changes_json` are each capped at 1 MiB; `data_json` remains capped at 64 KiB.
- Canonical serialization is shared for commands, entity records and change snapshots. Floating-point values are forbidden in all persisted command/entity/snapshot JSON; integer/rational representations only. A create-then-delete that folds to `before=null, after=null` is removed from the folded change set. If the entire batch folds to no changes, return `NothingChanged` without a journal row or revision increment.
- System-origin behavior must be explicitly classified. For Core V1, system maintenance/repair actions are not user-undoable; use a distinct journal action kind or exclude them from the user undo frontier. Do not silently place maintenance actions in the normal user undo stack.
- The journal is append-only and retains full snapshots in V1. Growth is an accepted tradeoff for this milestone; expose a project-size warning threshold. Do not prune history until a separately designed checkpoint/compaction format exists.

## 12. Shutdown marker semantics

`clean_shutdown` is advisory application metadata, not SQLite's recovery mechanism. On successful project open, after initial integrity checks, set it to `0` before normal editing begins. On orderly shutdown, stop accepting commands, finish/rollback the active transaction, checkpoint if WAL is enabled, set it to `1` in a final committed transaction, then close all connections and release the project lock. Any failed shutdown step leaves it `0`. On next open, a `0` value requires `quick_check` and `foreign_key_check`; SQLite itself performs WAL/journal recovery. The app journal is never replayed as a substitute for SQLite recovery.

## 13. Explicitly out of scope for this milestone

No Tauri commands, React UI, FFmpeg, preview, export, proxy/cache, media scanning, plugins, local LLM, voice, telemetry, cloud service, or arbitrary filesystem access. No laptop install/build/test. No claim of performance or Windows stability until a safe isolated test target exists.

### 8.1 B2 reference evidence (not runtime implementation)

`tests/b2_dry_run_reference.py` is a Python behavioral reference for the contract above. It exercises both a valid deferred parent/child insertion and an invalid missing-parent insertion through dry-run and real-COMMIT paths. The invalid dry-run uses `PRAGMA foreign_key_check` before unconditional rollback; the real path attempts COMMIT and explicitly rolls back if SQLite reports the deferred-FK violation. Both paths must return the same verdict. The test also checks that dry-run leaves revision, `next_id`, entities and journal unchanged. Passing this reference test does not establish that the future Rust engine follows the contract; equivalent `rusqlite` integration tests remain mandatory.
