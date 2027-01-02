"""Reference test for the v0.1.5 open-time schema fingerprint contract.

This is Python/SQLite verification scaffolding only; it is NOT the Rust runtime
implementation. It fingerprints every non-internal table/index/view/trigger by
(type, name, owning table, exact sqlite_schema.sql) in deterministic order.
"""
from pathlib import Path
import hashlib
import json
import sqlite3

MIGRATIONS = Path(__file__).resolve().parents[1] / "migrations"
MIGRATION = (MIGRATIONS / "0001_init.sql").read_text() + "\n" + (MIGRATIONS / "0002_clip_source_asset.sql").read_text()


def open_migrated():
    db = sqlite3.connect(":memory:", isolation_level=None)
    db.execute("PRAGMA foreign_keys=ON")
    db.executescript(MIGRATION)
    return db


def schema_rows(db):
    rows = db.execute(
        """SELECT type, name, tbl_name, sql
             FROM sqlite_schema
            WHERE type IN ('table','index','view','trigger')
              AND name NOT LIKE 'sqlite_%'
            ORDER BY type, name, tbl_name"""
    ).fetchall()
    # sqlite_schema.sql may be NULL for SQLite-generated internal objects; those
    # are excluded by name. Reject unexpected NULLs rather than normalizing them.
    if any(row[3] is None for row in rows):
        raise ValueError("unexpected NULL schema SQL")
    return rows


def fingerprint(db):
    payload = json.dumps(schema_rows(db), ensure_ascii=False, separators=(",", ":"))
    return hashlib.sha256(payload.encode("utf-8")).hexdigest()


def expect_rejected(label, mutate):
    db = open_migrated()
    mutate(db)
    actual = fingerprint(db)
    assert actual != EXPECTED, f"tamper was not detected: {label}"
    print(f"PASS tamper detected: {label}")
    db.close()


# Updated from the optimized v0.1.5 migration on the pinned test SQLite build.
EXPECTED = "d540f6813b154f70e64b36273c55875864c6a916011d38423928108c53289042"

base = open_migrated()
actual = fingerprint(base)
assert actual == EXPECTED, f"baseline schema fingerprint drift: {actual} != {EXPECTED}"
print(f"PASS baseline fingerprint: {actual}")
print(f"PASS schema objects fingerprinted: {len(schema_rows(base))}")
base.close()

expect_rejected("missing critical trigger", lambda db: db.execute("DROP TRIGGER journal_action_target_guard"))
expect_rejected("modified critical trigger", lambda db: db.executescript(
    "DROP TRIGGER journal_action_target_guard; "
    "CREATE TRIGGER journal_action_target_guard BEFORE INSERT ON journal BEGIN SELECT 1; END;"
))
expect_rejected("unexpected extra trigger", lambda db: db.execute(
    "CREATE TRIGGER unexpected_extra AFTER INSERT ON project BEGIN SELECT 1; END"
))
expect_rejected("missing index", lambda db: db.execute("DROP INDEX entities_kind_idx"))
expect_rejected("unexpected extra table", lambda db: db.execute("CREATE TABLE unexpected_extra(x INTEGER)"))
print("ALL SCHEMA FINGERPRINT REFERENCE CHECKS PASSED")
