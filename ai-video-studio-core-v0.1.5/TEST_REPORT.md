# Verification report

Status: local and GitHub-hosted verification passed.

Source verification was executed in the isolated agent environment, not on the
user's laptop. Local versions: Python 3.12.3 / SQLite 3.45.1, rustc 1.100.1
(`20ddd0171`, 2026-11-25), Cargo 1.100.1 (`3acc79c0c`, 2026-11-05), rusqlite
0.32.1 with bundled SQLite.

GitHub-hosted runner versions: Python 3.12.16 / SQLite 3.46.1, rustc 1.100.1
(`20ddd0171`, 2026-11-25), Cargo 1.100.1 (`3acc79c0c`, 2026-11-05). Hosted CI
run (final branch commit, manual dispatch): https://github.com/saifkhan818786-svg/AI-Video-Studio-/actions/runs/48959149852
An earlier push-triggered run also passed:
https://github.com/saifkhan818786-svg/AI-Video-Studio-/actions/runs/48958899307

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
