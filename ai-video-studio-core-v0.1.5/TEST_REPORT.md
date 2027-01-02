# Verification report

Status: GitHub-hosted verification passed on Linux, Windows, and macOS.

The latest cross-platform run verified commit `c2f303c8fef09506be74416e0fde4c56a5889d06`
on 2026-12-30. All three required jobs completed successfully:
https://github.com/saifkhan818786-svg/AI-Video-Studio-/actions/runs/52725384496

The run executed the ordered Python and Rust verification suite, including
formatting, Clippy with warnings denied, Cargo check, tests, and build. Rust
test suites reported zero failures on all three platforms. Platform-specific
test counts differ because Unix and Windows filesystem tests are conditionally
compiled.

Earlier local/hosted environment records below are historical and do not replace
the latest three-platform result.

| Suite | Command | Result |
|---|---|---|
| SQL validation | `python3 tests/sql_validation_v3.py` | Local 75 assertions passed; hosted 75 passed on SQLite 3.46.1 |
| Schema baseline and tamper tests | `python3 tests/schema_fingerprint_reference.py` | 6 checks passed; fingerprint `b9e451043fa0ce4c724c2972d2f987ce14794bf48ff26be04360c3d76eb4c9f2` |
| B2 dry-run/commit reference | `python3 tests/b2_dry_run_reference.py` | Local 10 checks passed; hosted 10 passed on SQLite 3.46.1 |
| Rust unit and integration | `cargo test --locked --all-targets` | Local and hosted 20 passed (13 unit, 7 integration), 0 failed |
| Formatting | `cargo fmt --all -- --check` | Local and hosted passed |
| Clippy | `cargo clippy --locked --all-targets -- -D warnings` | Local and hosted passed with warnings denied |

Final local and hosted test failures: 0. GitHub annotated a non-blocking Node.js
20 deprecation warning for checkout/setup-python; the runner forced Node.js 24.
Two later push-triggered workflow runs concluded `action_required` without jobs;
the workflow was then manually dispatched and completed successfully on the
final implementation commit. The SHA-256 checksum is supplied alongside the
distributable archive.
