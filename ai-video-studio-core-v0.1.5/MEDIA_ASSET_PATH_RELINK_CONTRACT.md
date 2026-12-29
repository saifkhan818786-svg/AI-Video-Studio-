# Media Asset Paths and Relinking — Core V1 Contract

Status: implementation contract for the next media-foundation milestone. This document does not claim that media paths or relinking are implemented.

## Goal
Give every imported source asset a portable, safe, recoverable reference to its media file. The project database remains the sole authority for asset identity and edit state. A path is a locator, never the identity of an asset.

## Scope and completion boundary
This milestone is complete only when all of the following exist and pass cloud CI:
1. A versioned SQLite migration for asset locations, including upgrade tests from existing v1 and v2 .avs projects.
2. Typed Rust models and commands to register a source file, change/relink its location, and read its current location.
3. Deterministic path normalization and validation for Windows, macOS, and Linux path syntax.
4. A safe filesystem boundary that resolves paths only inside explicitly approved roots for managed media, and does not follow symlinks/reparse points outside those roots.
5. Missing/offline status computed from filesystem inspection at open/scan time, not trusted as a persisted boolean.
6. Relink validation that confirms the selected file exists, is a regular file, is readable, and matches the expected media identity policy before changing the asset locator.
7. Undo/redo, dry-run, idempotency, journal snapshots, and revision behavior covered for all location-changing commands.
8. Tests for moved project folders, missing external media, relinking, path traversal, symlink escape, case differences, Unicode filenames, Windows drive/UNC paths, POSIX absolute paths, and stale paths.
9. README and migration notes updated only after the implementation is verified.

## Location kinds
- project_relative: media is inside the project-managed media root and is stored as a normalized relative path. Absolute paths and parent traversal are forbidden.
- external_absolute: media remains at a user-selected external location. Store a platform-tagged absolute path; never silently convert it to a project-relative path.
- unresolved: legacy/imported asset has no usable locator yet. It is shown as offline until the user relinks it.
The asset ID remains stable across relinking. Clips continue to reference the asset ID, not a path.

## Path rules
- Never use a path string as an asset ID or as proof that two assets are the same.
- Never concatenate untrusted path fragments into a filesystem path.
- Reject NUL and control characters, empty paths, unsupported path prefixes, and invalid platform encodings.
- Normalize separators and dot segments lexically, but do not claim that lexical normalization proves filesystem containment.
- For project_relative, reject absolute, drive-qualified, UNC, and any path that escapes the managed root.
- For external_absolute, preserve the platform path flavor and require explicit user selection/relink; do not reinterpret a Windows path as a POSIX path or vice versa.
- Resolve filesystem paths through a dedicated SafeFs module. Canonicalize and verify containment against the approved root after resolution; defend against symlink/reparse-point escapes and time-of-check/time-of-use races.
- Core command validation remains pure and must not perform filesystem I/O. Filesystem probing is a separate service boundary whose validated result is passed into a command.

## Missing-media detection
Missing status is derived, not authoritative project state:
- online: the currently resolved locator points to a readable regular file.
- missing: the path cannot be found.
- inaccessible: permission or I/O failure prevents verification.
- unsupported_location: path flavor cannot be resolved on this host.
Do not persist missing=true as a durable fact. Re-scan after project open, relink, media-root change, or an explicit refresh. A missing file must not delete the asset, clip, or edit history.

## Relinking contract
Relink is a user-authorized locator change for an existing asset:
- The selected candidate must be inspected by SafeFs before the database command is issued.
- The asset ID and all clip links remain unchanged.
- The operation is one undoable journal transaction.
- If validation fails, no database state, revision, or journal entry changes.
- A relink does not overwrite, move, rename, or delete either source file.
- Automatic relinking by filename alone is prohibited. Optional future matching may use size/hash as evidence, but must never silently substitute a different file.

## Managed media and file operations
The first path milestone must not silently copy, move, rename, or delete user media. Managed-media import/copy and safe delete are separate operations requiring explicit user intent, atomic staging, collision policy, free-space checks, cancellation, and rollback/recovery design. No destructive filesystem operation is part of a normal relink.

## Compatibility and migration
- Existing assets in v1/v2 projects migrate to unresolved; no guessed path is synthesized from an asset name.
- Migration is atomic and versioned; released migrations are immutable.
- Schema fingerprint is regenerated for the new schema and checked by both Python reference tests and Rust integration tests.
- Old clips and their source-asset foreign keys remain valid.
- Project open must reject unsupported future schema versions without modifying the file.

## Out of scope for this milestone
Media probing/metadata, thumbnails, waveforms, proxies, decoding, playback, timeline UI, colour grading, transitions, motion graphics, and export/rendering. These depend on stable asset location and media identity first.