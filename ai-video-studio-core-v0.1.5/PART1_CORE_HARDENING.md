# Part 1 Core Hardening Record

This change set extends the existing v0.1.5 Rust core without claiming the editor application itself is complete.

## Implemented in the parent Part 1 history branch

- `Store::open_asset_media` returns a retained read-only capability file handle for an asset.
- Project-relative media remains rooted at the `.avs` project directory.
- External absolute media is opened relative to the explicitly selected parent directory through `cap-std`; a final symlink cannot redirect access outside that parent.
- External media locator validation and actual media opens use the same capability-scoped path.
- Regression tests cover retained reads for both locator kinds and rejection of a final external symlink escape.
- Backup/restore tests now include real filesystem parent-type failures, in addition to stage-injection, no-clobber race, corrupt-source, cleanup, and post-publication durability tests already in the core.

## Still not claimed complete

- Managed-media copy/move/write operations are not implemented.
- Preview/render consumers must be wired to retain and use the returned handles.
- Disk-full behaviour is not deterministically reproduced in hosted CI.
- Windows/macOS-specific external symlink and race behaviour still requires independent verification.
- Randomized model-based history tests and a policy for non-undoable system-origin edits remain open.

The full Part 1 gate remains the exact Linux, Windows, and macOS Actions run passing `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo check`, `cargo test`, and `cargo build`, followed by independent QA and reconciliation of the stacked PR chain.