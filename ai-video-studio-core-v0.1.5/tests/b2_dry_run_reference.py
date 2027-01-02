"""Python reference tests for B2 dry-run/COMMIT deferred-FK verdict parity.

This is executable contract scaffolding, NOT the Rust application engine.
It uses the project's actual migration and Python's bundled SQLite only.
"""
from pathlib import Path
import json
import sqlite3

ROOT = Path(__file__).resolve().parents[1]
MIGRATION = (ROOT / "migrations" / "0001_init.sql").read_text(encoding="utf-8") + "\n" + (ROOT / "migrations" / "0002_clip_source_asset.sql").read_text(encoding="utf-8")
PROJECT_ID = "c" * 32


def fresh():
    db = sqlite3.connect(":memory:", isolation_level=None)
    db.execute("PRAGMA foreign_keys=ON")
    assert db.execute("PRAGMA foreign_keys").fetchone()[0] == 1
    db.executescript(MIGRATION)
    db.execute(
        "INSERT INTO project VALUES (1,?,?,141120000,50803200000000,30000,1001,48000,0,1,0,1)",
        (PROJECT_ID, "b2-reference"),
    )
    return db


def snapshot(db):
    return {
        "project": db.execute("SELECT revision,next_id,clean_shutdown FROM project").fetchall(),
        "entities": db.execute("SELECT entity_id,kind,parent_id,parent_kind,data_json,source_asset_id FROM entities ORDER BY entity_id").fetchall(),
        "journal": db.execute("SELECT rev,transaction_id FROM journal ORDER BY rev").fetchall(),
    }


def insert_track(db, entity_id="track_1"):
    payload = json.dumps({"id": entity_id, "kind": "track"}, separators=(",", ":"))
    db.execute("INSERT INTO entities (entity_id, kind, parent_id, parent_kind, data_json) VALUES (?,?,?,?,?)", (entity_id, "track", None, None, payload))


def insert_clip(db, entity_id="clip_1", track_id="missing_track"):
    payload = json.dumps({"id": entity_id, "kind": "clip", "track_id": track_id}, separators=(",", ":"))
    db.execute("INSERT INTO entities (entity_id, kind, parent_id, parent_kind, data_json) VALUES (?,?,?,?,?)", (entity_id, "clip", track_id, "track", payload))


def apply_operation(db, scenario):
    # Same logical mutation function is called by dry-run and real-commit paths.
    if scenario == "valid_parent_child":
        insert_clip(db, "clip_valid", "track_valid")  # child first: FK is deferred
        insert_track(db, "track_valid")
    elif scenario == "missing_parent":
        insert_clip(db, "clip_orphan", "track_absent")
    else:
        raise AssertionError("unknown scenario")


def dry_run(scenario):
    db = fresh()
    before = snapshot(db)
    db.execute("BEGIN IMMEDIATE")
    try:
        apply_operation(db, scenario)
        violations = db.execute("PRAGMA foreign_key_check").fetchall()
        verdict = "DEFERRED_FK" if violations else "VALID"
    finally:
        db.execute("ROLLBACK")
    after = snapshot(db)
    db.close()
    return verdict, before == after


def real_commit(scenario):
    db = fresh()
    before = snapshot(db)
    db.execute("BEGIN IMMEDIATE")
    try:
        apply_operation(db, scenario)
        db.execute("COMMIT")
        verdict = "VALID"
    except sqlite3.IntegrityError:
        # SQLite may leave a deferred-FK-failed transaction open after COMMIT.
        if db.in_transaction:
            db.execute("ROLLBACK")
        verdict = "DEFERRED_FK"
    after = snapshot(db)
    db.close()
    return verdict, before == after


def check(name, condition):
    if not condition:
        raise AssertionError("FAIL: " + name)
    print("PASS", name)


def main():
    passed = 0
    for scenario, expected in (("valid_parent_child", "VALID"), ("missing_parent", "DEFERRED_FK")):
        dry_verdict, dry_clean = dry_run(scenario)
        commit_verdict, commit_clean = real_commit(scenario)
        check(f"{scenario}: dry-run verdict is {expected}", dry_verdict == expected); passed += 1
        check(f"{scenario}: real COMMIT verdict is {expected}", commit_verdict == expected); passed += 1
        check(f"{scenario}: dry-run and COMMIT verdicts match", dry_verdict == commit_verdict); passed += 1
        if scenario == "missing_parent":
            check("invalid dry-run leaves revision/entities/journal/next_id unchanged", dry_clean); passed += 1
            check("failed real COMMIT is rolled back without persistent changes", commit_clean); passed += 1
        else:
            check("valid dry-run leaves no persistent changes", dry_clean); passed += 1
            check("valid real COMMIT persists both parent and child", not commit_clean); passed += 1
    print(f"ALL {passed} B2 REFERENCE CHECKS PASSED (SQLite {sqlite3.sqlite_version})")


if __name__ == "__main__":
    main()
