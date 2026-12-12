# Verification report

Status: local verification passed; GitHub Actions run not yet recorded.

Source verification was executed in the isolated agent environment, not on the
user's laptop. Versions: Python 3.12.3, Python SQLite 3.45.1, rustc 1.100.1
(`20ddd0171`, 2026-11-25), Cargo 1.100.1 (`3acc79c0c`, 2026-11-05),
rusqlite 0.32.1 with bundled SQLite.

| Suite | Command | Result |
|---|---|---|
| SQL validation | `python3 tests/sql_validation_v3.py` | 75 assertions passed |
| Schema baseline and tamper tests | `python3 tests/schema_fingerprint_reference.py` | 6 checks passed; fingerprint `b9e451043fa0ce4c724c2972d2f987ce14794bf48ff26be04360c3d76eb4c9f2` |
| B2 dry-run/commit reference | `python3 tests/b2_dry_run_reference.py` | 10 checks passed |
| Rust unit and integration | `cargo test --locked --all-targets` | 20 passed (13 unit, 7 integration), 0 failed |
| Formatting | `cargo fmt --all -- --check` | Passed |
| Clippy | `cargo clippy --locked --all-targets -- -D warnings` | Passed with warnings denied |

Final local verification failures: 0. Earlier in-progress failures were fixed
before this final run. The required GitHub-hosted CI run and ZIP checksum will
be added after the workflow runs against the pushed implementation branch.
