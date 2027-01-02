# Verification report

Status: **PASS on Linux, Windows, and macOS** for the Part 1 Rust core hardening commit.

- Exact verified commit: `fded5946c8d2649b7aed4b06ab6b0a49711db1b9`
- GitHub Actions run: [#53261667583](https://github.com/saifkhan818786-svg/AI-Video-Studio-/actions/runs/53261667583)
- Matrix: `ubuntu-latest`, `windows-latest`, `macos-26-intel`
- Rust toolchain: 1.85.1
- Result: all three jobs completed successfully.

Each platform passed, in workflow order:

1. Python SQL validation — 83 assertions.
2. Schema fingerprint/tamper checks.
3. B2 deferred-foreign-key dry-run/commit reference — 10 checks.
4. `cargo fmt --all -- --check`.
5. `cargo clippy --locked --all-targets -- -D warnings`.
6. `cargo check --locked --all-targets`.
7. `cargo test --locked --all-targets`.
8. `cargo build --locked --all-targets`.

Linux Rust test counts on this exact commit:
- 39 unit tests passed.
- 26 core integration tests passed.
- 3 history-query/model-based tests passed.
- 0 failures.

The tests include backup/restore stage-failure injection, real filesystem parent-type failures, no-clobber races, post-publication durability reporting, media capability containment, retained media handles, and a deterministic 300-operation Undo/Redo model sequence.

Earlier failed runs on intermediate commits are historical and superseded by the exact successful run above. No local Windows laptop work was performed.

## Remaining limitations (not a passing-test claim)

- Disk-full and forced process-termination recovery are not deterministically reproduced in hosted CI.
- Managed-media write/move operations and preview/render consumption of retained file handles are future integration work.
- WAL remains disabled; if enabled, backup coverage must be expanded for WAL-resident commits.
- Independent Saniya QA and ordered PR-chain integration are still separate completion gates.
