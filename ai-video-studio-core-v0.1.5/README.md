# AI Video Studio Core v0.1.5 — new implementation

This is a new implementation built from the available v0.1.4 bootstrap and review
candidate. It is not recovered original v0.1.5 code. The `.avs` SQLite database
is the sole authoritative project store; there is no parallel project JSON file.
The crate is a library and has no UI, Tauri, media processing, network, or AI
provider dependencies.

## Reused source

- The candidate v0.1.4 `0001_init.sql` schema, extended with SQLite-level JSON
  duplicate-key/float validation, control-character validation for entity IDs,
  and empty-edit rejection.
- The v0.1.4 Python SQL regression suite, schema fingerprint reference, and B2
  deferred-foreign-key reference test, extended for the new constraints.
- The candidate `time.rs` integer/rational implementation and its unit cases.
- The v0.1.4 `STORAGE_COMMAND_ENGINE_SPEC.md` as the implementation contract.

The archive is labeled `v0.1.4-rust-bootstrap`, but its source directory is
`avs_v013_work`; it contains a v0.1.4 candidate specification and migration, not
a complete v0.1.4 engine. Its own notes explicitly state the Rust storage engine
was not implemented or tested.

## Implemented

- Versioned STRICT SQLite schema (currently v2), application ID/version checks,
  schema fingerprint verification, atomic temporary-file creation, and .avs storage.
- Automatic v1-to-v2 project upgrade for the relational clip-to-source-asset link;
  legacy clips remain readable without a source link.
- Per-connection foreign key, recursive trigger, trusted-schema, defensive-mode,
  and busy-timeout configuration/verification; an OS-backed exclusive project
  lock released automatically when the process exits.
- Typed Rust command engine for track, asset, and clip creation/update/delete,
  including undoable `SplitClip` with preserved source mapping, transaction-owned
  monotonic entity IDs, revision checking, idempotent retries, dry runs, snapshots,
  undo, and redo.
- Clip-to-asset referential integrity enforced by SQLite, including consistency
  between the relational source_asset_id column and canonical entity JSON.
- Transaction commit/rollback outcome reconciliation for ambiguous SQLite errors.
- Read-only entity lookup and stable entity listing APIs for future timeline and
  media-bin UI consumers; reads do not change the project revision or journal.
- Read-only `Store::open_asset_media` returns a retained capability-scoped file
  handle for project-relative or explicitly selected external media. Future
  preview/render workers must retain this handle rather than reopen raw paths.
- Read-only next-undo/next-redo revision queries, plus a deterministic 300-step
  model-based history test for undo/redo targets and entity counts.
- Undoable asset media locators, explicit project-relative vs external-absolute
  path kinds, relinking/clearing commands, and missing-file availability checks.
- Portable lexical media-path parsing: both slash styles are normalized for
  project-relative paths; traversal, Windows device names, ADS syntax, and
  unsupported path forms are rejected on every host.
- Capability-based SafeFs: `SafeProjectMediaRoot` opens the trusted project
  directory once and exposes read-only, handle-relative opens for project media.
  External absolute media is opened relative to the explicitly selected parent
  directory through a capability; final symlinks cannot redirect access outside
  that selected directory. `Store::open_asset_media` returns a retained read-only
  file handle for future preview/render consumers. Tests cover project-relative
  and external reads, directories, traversal, and symlink containment. These are
  targeted regression cases, not proof of universal race-free behaviour on every
  filesystem.
- BEGIN IMMEDIATE transactions, pre-commit foreign_key_check, rollback on
  validation/SQL errors, and no-op batch rejection without a revision change.
- Strict JSON parsing/canonicalization that rejects duplicate keys and floating
  point values; SQL triggers enforce those constraints on both insert and update.
- Integer-only timeline limits and timebase conversion.
- Backup snapshot and new-destination restore APIs: `Store::backup_to` returns a
  `BackupReceipt` (canonical path, project ID, captured revision, schema version,
  and byte length); `Store::restore_from` validates and publishes a copy without
  replacing an existing destination. See `BACKUP_RESTORE_CONTRACT.md` for exact
  behaviour and remaining gaps.
- Python validation scripts plus Rust unit and filesystem-backed integration
  tests. The active root GitHub Actions workflow runs the ordered Python and Rust
  verification suite on `ubuntu-latest`, `windows-latest`, and `macos-26-intel`.

## Known gaps (not represented as complete)

The Rust core is still a storage/command foundation, not a usable video editor.
The SafeFs layer provides read-only project-relative and selected-parent-scoped
external media opens, and `Store::open_asset_media` now exposes retained handles.
The preview/render pipeline does not yet consume those handles. It has no media
metadata/probing, thumbnail or waveform cache, proxy generation, playback/preview,
render/export pipeline, Tauri bindings, or React timeline/media-bin UI.

Further core hardening remains: managed-media write/move operations,
Windows/macOS-specific external symlink and race coverage, integration of
retained safe file handles into future preview/render consumers, reproducible
disk-full testing, project-size warning, randomized model-based history tests,
and a defined policy for non-undoable system-origin edits. The current policy
is that every `Store::execute` project-content mutation is journaled and
undoable regardless of origin; no non-undoable system edit path exists. WAL is
not enabled. See `PART1_CORE_HARDENING.md` for the Part 1 hardening record.
The .avs format and implementation remain provisional until these gaps are
addressed.

## Build and verification

Requires Python 3.12+, Rust 1.85.1+, and Cargo. SQLite is bundled for the Rust
crate; the Python suite uses the interpreter's SQLite build.

```sh
python tests/sql_validation_v3.py
python tests/schema_fingerprint_reference.py
python tests/b2_dry_run_reference.py
cargo fmt --all -- --check
cargo check --locked --all-targets
cargo test --locked --all-targets
cargo clippy --locked --all-targets -- -D warnings
cargo build --locked --all-targets
```

The active workflow verifies on Linux, Windows, and macOS. See `TEST_REPORT.md`
for the recorded environment, result counts, and CI run. The downloadable archive
has an adjacent `.sha256` sidecar; verify it with
`sha256sum -c <archive>.sha256`.
