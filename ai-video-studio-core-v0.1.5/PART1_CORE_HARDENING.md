# Part 1 Core Hardening Record

This change set extends the existing v0.1.5 Rust core without claiming the editor application itself is complete.

## Implemented
- `Store::open_asset_media` returns a retained read-only capability file handle for an asset.
- Project-relative media remains rooted at the `.avs` project directory.
- External absolute media is opened relative to the explicitly selected parent directory through `cap-std`; a final symlink cannot redirect access outside that parent.
- External media locator validation and actual media opens use the same capability-scoped path.
- Regression tests cover retained reads for both locator kinds and rejection of final external symlink escapes on Unix and Windows.
- Backup/restore tests include real filesystem parent-type failures, in addition to stage-injection, no-clobber race, corrupt-source, cleanup, and post-publication durability tests already in the core.
- A deterministic 300-operation model-based test checks undo/redo target selection and project entity counts.

## Remaining limits
- Managed-media copy/move/write operations are not implemented.
- Preview/render consumers must be wired to retain and use the returned handles in a later integration stage.
- Disk-full behaviour is not deterministically reproduced in hosted CI.
- Process-kill interruption recovery and broader filesystem-specific durability behaviour remain documented limitations.
- Randomized history is deterministic and seeded for reproducibility; it is not an exhaustive proof of all possible histories.
- WAL remains disabled; if enabled later, backup snapshot behaviour must be tested with committed WAL-resident data.

## Part 1 verification gate
The exact latest Rust core commit must pass the Python SQL/schema/B2 checks and all five required Cargo checks on Linux, Windows, and macOS. The PR chain also requires dependency-order review and independent QA before Part 1 can be called fully complete.
