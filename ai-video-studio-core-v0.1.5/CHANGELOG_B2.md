# Changelog — B2 dry-run/COMMIT parity reference

## Added
- `review-patch/tests/b2_dry_run_reference.py`: executes the same deferred-FK mutations through a dry-run path (`foreign_key_check` then unconditional rollback) and a real COMMIT path (explicit rollback after deferred-FK COMMIT failure).
- `B2_DRY_RUN_RESULTS.txt`: records the isolated test evidence and limitations.

## Verification
- 10/10 B2 reference checks passed on Python 3.13.5 / SQLite 3.46.1.
- Existing SQL regression suite re-run: 62/62 passed.
- Existing H1 schema fingerprint reference suite re-run: 6/6 passed; 19 schema objects; candidate digest unchanged.

## Scope boundary
This is Python reference scaffolding, not Rust runtime enforcement. B2 remains unimplemented in the actual engine because no Rust crate/toolchain is available. H4 uncertain-commit recovery remains specification-only.
