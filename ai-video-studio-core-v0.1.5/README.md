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

- Versioned STRICT SQLite schema, application ID/version checks, schema
  fingerprint verification, atomic temporary-file creation, and `.avs` storage.
- Per-connection foreign key, recursive trigger, trusted-schema, defensive-mode,
  and busy-timeout configuration/verification; an OS-backed exclusive project
  lock released automatically when the process exits.
- A typed Rust command engine for track, asset, and clip create/update/delete,
  revision checking, idempotent retries, dry runs, snapshots, undo, and redo.
- `BEGIN IMMEDIATE` transactions, pre-commit `foreign_key_check`, rollback on
  validation/SQL errors, and no-op batch rejection without a revision change.
- Strict JSON parsing/canonicalization that rejects duplicate keys and floating
  point values; SQL triggers enforce those constraints on both insert and update.
- Integer-only timeline limits and timebase conversion.
- Python validation scripts plus Rust unit and filesystem-backed integration
  tests.

## Known gaps (not represented as complete)

This implementation does not yet satisfy every item in the v0.1.4 design
contract. It has no generated/local-reference ID allocator,
crash/disk-full/commit-outcome-unknown recovery protocol, backup and restore
contract, project-size warning, randomized model-based history test, or Windows
locking validation. System-origin edits currently use the same
undoable journal path as UI/AI edits. The command set is intentionally limited
and does not implement all illustrative product operations or media paths.
WAL is not enabled. These gaps keep the format and implementation provisional.

## Build and verification

Requires Python 3.12+, Rust 1.82+, and Cargo. SQLite is bundled for the Rust
crate; the Python suite uses the interpreter's SQLite build.

```sh
python tests/sql_validation_v3.py
python tests/schema_fingerprint_reference.py
python tests/b2_dry_run_reference.py
cargo fmt --all -- --check
cargo test --locked --all-targets
cargo clippy --locked --all-targets -- -D warnings
```

The included `.github/workflows/ci.yml` runs those same checks on pushes and
pull requests touching this package. The repository also runs the checks from
its root workflow. See `TEST_REPORT.md` for the recorded environment, result
counts, and CI run. The downloadable archive has an adjacent `.sha256` sidecar;
verify it with `sha256sum -c <archive>.sha256`.
