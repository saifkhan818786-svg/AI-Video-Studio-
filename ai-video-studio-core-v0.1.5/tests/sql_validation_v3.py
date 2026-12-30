"""Runs the REVIEW-REVISION migration against Python's bundled SQLite. Evidence = this script's output only."""
from pathlib import Path
import sqlite3, json

MIGRATIONS = Path(__file__).resolve().parents[1] / "migrations"
SQL = (MIGRATIONS / "0001_init.sql").read_text() + "\n" + (MIGRATIONS / "0002_clip_source_asset.sql").read_text()
passed = 0

def fresh():
    c = sqlite3.connect(":memory:", isolation_level=None)
    c.execute("PRAGMA foreign_keys=ON")
    c.executescript(SQL)
    c.execute("INSERT INTO project VALUES (1,?,?,141120000,50803200000000,30000,1001,48000,0,1,0,1)",
              ("a" * 32, "demo"))
    return c

def bare():
    c = sqlite3.connect(":memory:", isolation_level=None)
    c.execute("PRAGMA foreign_keys=ON"); c.executescript(SQL); return c

def rejected(fn):
    try: fn()
    except sqlite3.Error: return True
    return False

def rejected_for(fn, message):
    try: fn()
    except sqlite3.Error as exc: return message in str(exc)
    return False

def check(name, cond):
    global passed
    assert cond, "FAIL: " + name
    passed += 1
    print("PASS", name)

def ent(c, eid, kind, parent=None, extra=None, rev=1):
    d = {"id": eid, "kind": kind}
    if kind == "clip": d["track_id"] = parent
    if extra: d.update(extra)
    c.execute("INSERT INTO entities (entity_id, kind, parent_id, parent_kind, data_json) VALUES (?,?,?,?,?)",
              (eid, kind, parent, "track" if kind == "clip" else None, json.dumps(d)))

def commit_edit(c, tx, label="t", n_cmds=1, state="applied", kind="edit", ref=None, ts=1):
    rev = c.execute("SELECT revision FROM project").fetchone()[0] + 1
    c.execute("BEGIN IMMEDIATE")
    commands = [] if kind != "edit" else [{}] * n_cmds
    c.execute("INSERT INTO journal VALUES (?,?,?,?,?,?,?,?,?,?)",
              (rev, tx, "ui", kind, label, json.dumps(commands), "[]", ref, state, ts))
    c.execute("COMMIT")
    return rev

c = fresh()
# --- the 10 original assertions' intent, re-checked on the revised schema
check("application_id", c.execute("PRAGMA application_id").fetchone()[0] == 1096176433)
check("user_version", c.execute("PRAGMA user_version").fetchone()[0] == 2)
check("foreign_keys must be set per connection (fresh connection reads 0)",
      sqlite3.connect(":memory:").execute("PRAGMA foreign_keys").fetchone()[0] == 0)
ent(c, "track_1", "track"); ent(c, "asset_1", "asset"); ent(c, "clip_1", "clip", "track_1")
linked_payload = json.dumps({"id": "clip_linked", "kind": "clip", "track_id": "track_1", "source_asset_id": "asset_1"})
c.execute(
    "INSERT INTO entities (entity_id, kind, parent_id, parent_kind, data_json, source_asset_id) VALUES (?,?,?,?,?,?)",
    ("clip_linked", "clip", "track_1", "track", linked_payload, "asset_1"),
)
check("clip source_asset_id references an existing asset", c.execute(
    "SELECT source_asset_id FROM entities WHERE entity_id='clip_linked'"
).fetchone()[0] == "asset_1")
check("clip source_asset_id rejects a non-asset entity", rejected(lambda: c.execute(
    "INSERT INTO entities (entity_id, kind, parent_id, parent_kind, data_json, source_asset_id) VALUES (?,?,?,?,?,?)",
    ("clip_bad_asset", "clip", "track_1", "track",
     json.dumps({"id": "clip_bad_asset", "kind": "clip", "track_id": "track_1", "source_asset_id": "track_1"}),
     "track_1"),
)))
check("clip source_asset_id JSON and relational values must match", rejected(lambda: c.execute(
    "INSERT INTO entities (entity_id, kind, parent_id, parent_kind, data_json, source_asset_id) VALUES (?,?,?,?,?,?)",
    ("clip_mismatch", "clip", "track_1", "track",
     json.dumps({"id": "clip_mismatch", "kind": "clip", "track_id": "track_1", "source_asset_id": "asset_1"}),
     "missing_asset"),
)))
check("asset deletion is blocked while a clip references it", rejected(lambda: c.execute(
    "DELETE FROM entities WHERE entity_id='asset_1'"
)))
check("clip with an ASSET parent rejected (immediately, autocommit)", rejected(lambda: ent(c, "clip_bad", "clip", "asset_1")))
check("invalid JSON rejected", rejected(lambda: c.execute("INSERT INTO entities (entity_id, kind, parent_id, parent_kind, data_json) VALUES ('bj','asset',NULL,NULL,'{')")))
check("STRICT rejects text in integer column", rejected(lambda: c.execute("UPDATE project SET next_id='x'")))

# --- gaps found in v0.1 that are now closed
c.execute("BEGIN IMMEDIATE"); ent(c, "clip_2", "clip", "track_2"); ent(c, "track_2", "track"); c.execute("COMMIT")
check("child-before-parent allowed inside one transaction (undo can restore in any order)",
      c.execute("SELECT COUNT(*) FROM entities WHERE entity_id IN ('clip_2','track_2')").fetchone()[0] == 2)
c.execute("BEGIN IMMEDIATE"); ent(c, "clip_9", "clip", "ghost", rev=2)
check("dangling parent rejected at COMMIT", rejected(lambda: c.execute("COMMIT")))
if c.in_transaction: c.execute("ROLLBACK")
check("entity_id != data.id rejected", rejected(lambda: c.execute("INSERT INTO entities (entity_id, kind, parent_id, parent_kind, data_json) VALUES ('x1','asset',NULL,NULL,'{\"id\":\"zzz\",\"kind\":\"asset\"}')")))
check("parent_id != data.track_id rejected", rejected(lambda: c.execute("INSERT INTO entities (entity_id, kind, parent_id, parent_kind, data_json) VALUES ('clip_m','clip','track_1','track','{\"id\":\"clip_m\",\"kind\":\"clip\",\"track_id\":\"track_2\"}')")))
check("non-object JSON rejected", rejected(lambda: c.execute("INSERT INTO entities (entity_id, kind, parent_id, parent_kind, data_json) VALUES ('x2','asset',NULL,NULL,'[1,2]')")))
check("multibyte payload over 64 KiB (bytes) rejected", rejected(lambda: c.execute("INSERT INTO entities (entity_id, kind, parent_id, parent_kind, data_json) VALUES ('x3','asset',NULL,NULL,?)", ('{"id":"x3","n":"' + "\u20ac" * 30000 + '"}',))))
check("entity JSON duplicate key rejected on INSERT", rejected(lambda: c.execute("INSERT INTO entities (entity_id, kind, parent_id, parent_kind, data_json) VALUES ('dup_i','asset',NULL,NULL,?)", ('{"id":"dup_i","kind":"asset","n":1,"n":2}',))))

# Large sibling sets exercise the bounded, single-pass duplicate-key trigger path.
large_fields = {f"k{i}": {"v": [i, i + 1]} for i in range(1000)}
large_started = __import__("time").perf_counter()
ent(c, "large_valid", "asset", extra={"payload": large_fields})
large_elapsed = __import__("time").perf_counter() - large_started
check("large 1000-key entity JSON passes duplicate-key validation under 2 seconds",
      large_elapsed < 2.0)
large_duplicate = ('{"id":"large_duplicate","kind":"asset","payload":{' +
                   ','.join(f'"k{i}":{i}' for i in range(1000)) + ',"k0":0}}')
large_duplicate_started = __import__("time").perf_counter()
large_duplicate_rejected = rejected(lambda: c.execute(
    "INSERT INTO entities (entity_id, kind, parent_id, parent_kind, data_json) VALUES (?,?,?,?,?)",
    ("large_duplicate", "asset", None, None, large_duplicate)))
large_duplicate_elapsed = __import__("time").perf_counter() - large_duplicate_started
check("large nested duplicate key is rejected in under 2 seconds",
      large_duplicate_rejected and large_duplicate_elapsed < 2.0)
check("entity JSON float rejected on INSERT", rejected(lambda: c.execute("INSERT INTO entities (entity_id, kind, parent_id, parent_kind, data_json) VALUES ('float_i','asset',NULL,NULL,?)", ('{"id":"float_i","kind":"asset","n":1.5}',))))
check("entity JSON duplicate key rejected on UPDATE", rejected(lambda: c.execute("UPDATE entities SET data_json=? WHERE entity_id='asset_1'", ('{"id":"asset_1","kind":"asset","n":1,"n":2}',))))
check("entity JSON float rejected on UPDATE", rejected(lambda: c.execute("UPDATE entities SET data_json=? WHERE entity_id='asset_1'", ('{"id":"asset_1","kind":"asset","n":1.5}',))))
control_id = "bad\x01id"
control_payload = json.dumps({"id": control_id, "kind": "asset"})
check("entity IDs reject prohibited control characters", rejected(lambda: c.execute("INSERT INTO entities (entity_id, kind, parent_id, parent_kind, data_json) VALUES (?, 'asset',NULL,NULL,?)", (control_id, control_payload))))
check("re-typing a track that has clips rejected", rejected(lambda: c.execute("UPDATE entities SET kind='asset' WHERE entity_id='track_1'")))
check("deleting a track that still has clips rejected", rejected(lambda: c.execute("DELETE FROM entities WHERE entity_id='track_1'")))
c.execute("BEGIN IMMEDIATE"); c.execute("DELETE FROM entities WHERE entity_id='clip_1'"); c.execute("DELETE FROM entities WHERE entity_id='clip_linked'"); c.execute("DELETE FROM entities WHERE entity_id='track_1'"); c.execute("COMMIT")
check("deleting clip and track together in one transaction works", c.execute("SELECT COUNT(*) FROM entities WHERE entity_id IN ('clip_1','track_1')").fetchone()[0] == 0)

c = fresh()
check("project row cannot be deleted", rejected(lambda: c.execute("DELETE FROM project")))
check("revision cannot jump with no journal row", rejected(lambda: c.execute("UPDATE project SET revision=999")))
check("timing settings immutable", rejected(lambda: c.execute("UPDATE project SET fps_num=25, fps_den=1")))
b = bare()
check("unsupported frame rate 25000/1001 rejected on an EMPTY project table (not a PK clash)", rejected(lambda: b.execute("INSERT INTO project VALUES (1,?,?,141120000,50803200000000,25000,1001,48000,0,1,0,1)", ("b"*32, "x"))))
check("supported frame rate 30000/1001 accepted on an empty project table", not rejected(lambda: b.execute("INSERT INTO project VALUES (1,?,?,141120000,50803200000000,30000,1001,48000,0,1,0,1)", ("b"*32, "x"))))
check("sample rate 96000 rejected as a SEQUENCE rate in V1 (empty table)", rejected(lambda: bare().execute("INSERT INTO project VALUES (1,?,?,141120000,50803200000000,24,1,96000,0,1,0,1)", ("b"*32, "x"))))
check("project_id must be lowercase hex (empty table)", rejected(lambda: bare().execute("INSERT INTO project VALUES (1,?,?,141120000,50803200000000,24,1,48000,0,1,0,1)", ("Z"*32, "x"))))

# --- journal: multi-command transaction = ONE row; revision continuity
r1 = commit_edit(c, "tx-1", n_cmds=3)
check("a 3-command transaction is one journal row / one revision", c.execute("SELECT COUNT(*) FROM journal").fetchone()[0] == 1 and r1 == 1)
check("revision follows journal", c.execute("SELECT revision FROM project").fetchone()[0] == 1)
check("journal row with a revision gap rejected", rejected(lambda: c.execute("INSERT INTO journal VALUES (5,'tx-5','ui','edit','t','[]','[]',NULL,'applied',1)")))
check("duplicate transaction_id rejected", rejected(lambda: (c.execute("BEGIN IMMEDIATE"), c.execute("INSERT INTO journal VALUES (2,'tx-1','ui','edit','t','[]','[]',NULL,'applied',1)"))))
if c.in_transaction: c.execute("ROLLBACK")
check("non-array changes_json rejected", rejected(lambda: c.execute("INSERT INTO journal VALUES (2,'tx-z','ui','edit','t','[]','{}',NULL,'applied',1)")))
check("journal content cannot be edited", rejected(lambda: c.execute("UPDATE journal SET label='x' WHERE rev=1")))
check("journal rows cannot be deleted", rejected(lambda: c.execute("DELETE FROM journal WHERE rev=1")))
check("illegal undo_state transition rejected (applied -> discarded)", rejected(lambda: c.execute("UPDATE journal SET undo_state='discarded' WHERE rev=1")))
check("edit row with ref_rev / undo row without ref_rev rejected", rejected(lambda: c.execute("INSERT INTO journal VALUES (2,'u','ui','undo','t','[]','[]',NULL,'record',1)")))

# --- undo/redo state machine on the merged journal
c = fresh()
e1, e2, e3 = commit_edit(c, "E1"), commit_edit(c, "E2"), commit_edit(c, "E3")
def top(c):  r = c.execute("SELECT rev FROM journal WHERE kind='edit' AND undo_state='applied' ORDER BY rev DESC LIMIT 1").fetchone(); return r and r[0]
def first_undone(c): r = c.execute("SELECT rev FROM journal WHERE kind='edit' AND undo_state='undone' ORDER BY rev ASC LIMIT 1").fetchone(); return r and r[0]
def undo(c):
    t = top(c); commit_edit(c, f"undo-{t}-{c.execute('select revision from project').fetchone()[0]+1}", kind="undo", state="record", ref=t, n_cmds=0)
    return t
def redo(c):
    t = first_undone(c); commit_edit(c, f"redo-{t}-{c.execute('select revision from project').fetchone()[0]+1}", kind="redo", state="record", ref=t, n_cmds=0)
    return t
check("undo newest applied (E3)", undo(c) == e3)
check("undo next (E2)", undo(c) == e2)
check("redo reinstates oldest undone first (E2)", redo(c) == e2)
check("redo then E3", redo(c) == e3)
undo(c); undo(c)
e4 = commit_edit(c, "E4")
st = dict(c.execute("SELECT transaction_id, undo_state FROM journal WHERE kind='edit'").fetchall())
check("new edit discards the redo stack", st == {"E1": "applied", "E2": "discarded", "E3": "discarded", "E4": "applied"})
check("revisions strictly increase through undo/redo", [r[0] for r in c.execute("SELECT rev FROM journal ORDER BY rev")] == list(range(1, c.execute("SELECT revision FROM project").fetchone()[0] + 1)))
check("discarded edits can no longer be redone (discarded -> applied illegal)", rejected(lambda: c.execute("UPDATE journal SET undo_state='applied' WHERE transaction_id='E2'")))

# --- supplemental integrity checks added after independent adversarial review
b = bare()
check("journal rejected until singleton project row exists", rejected(lambda: b.execute("INSERT INTO journal VALUES (1,'orphan','ui','edit','x','[]','[]',NULL,'applied',1)")))
check("journal insert advances project revision atomically", (lambda: (lambda z: (z.execute("INSERT INTO journal VALUES (1,'auto-rev','ui','edit','x','[{}]','[]',NULL,'applied',1)"), z.execute("SELECT revision FROM project").fetchone()[0] == 1))(fresh()))())

c = fresh()
e1, e2 = commit_edit(c, "X1"), commit_edit(c, "X2")
def try_undo_target(conn, rev, tx):
    nxt = conn.execute("SELECT revision+1 FROM project").fetchone()[0]
    conn.execute("BEGIN IMMEDIATE")
    conn.execute("INSERT INTO journal VALUES (?,?,?,?,?,?,?,?,?,?)", (nxt,tx,"ui","undo","u","[]","[]",rev,"record",nxt))
    conn.execute("COMMIT")
check("out-of-order undo rejected", rejected(lambda: try_undo_target(c, e1, "bad-undo-old")))
if c.in_transaction: c.execute("ROLLBACK")
check("undo may target only an edit, not an undo record", rejected(lambda: try_undo_target(c, e2 + 1, "bad-undo-event")))
if c.in_transaction: c.execute("ROLLBACK")
# A valid undo automatically transitions its target; no separate state write is required.
try_undo_target(c, e2, "valid-undo")
check("valid undo automatically marks its target undone", c.execute("SELECT undo_state FROM journal WHERE rev=?", (e2,)).fetchone()[0] == "undone")

# Redo is similarly automatic and only allowed for the oldest undone edit.
def try_redo_target(conn, rev, tx):
    nxt = conn.execute("SELECT revision+1 FROM project").fetchone()[0]
    conn.execute("BEGIN IMMEDIATE")
    conn.execute("INSERT INTO journal VALUES (?,?,?,?,?,?,?,?,?,?)", (nxt,tx,"ui","redo","r","[]","[]",rev,"record",nxt))
    conn.execute("COMMIT")
try_redo_target(c, e2, "valid-redo")
check("valid redo automatically marks its target applied", c.execute("SELECT undo_state FROM journal WHERE rev=?", (e2,)).fetchone()[0] == "applied")

# --- Claude independent adversarial probes / regression coverage
c = fresh()
probe_e1 = commit_edit(c, "probe-E1")
probe_e2 = commit_edit(c, "probe-E2")
check("B1: missing JSON id rejected (CHECK NULL semantics)", rejected(lambda: c.execute("INSERT INTO entities (entity_id, kind, parent_id, parent_kind, data_json) VALUES ('missing_id','asset',NULL,NULL,'{\"kind\":\"asset\"}')")))
check("B1: missing clip track_id rejected", rejected(lambda: c.execute("INSERT INTO entities (entity_id, kind, parent_id, parent_kind, data_json) VALUES ('missing_track','clip','track_1','track','{\"id\":\"missing_track\",\"kind\":\"clip\"}')")))
check("B1: JSON kind must match SQL kind", rejected(lambda: c.execute("INSERT INTO entities (entity_id, kind, parent_id, parent_kind, data_json) VALUES ('kind_drift','track',NULL,NULL,'{\"id\":\"kind_drift\",\"kind\":\"clip\"}')")))
check("B1: numeric JSON id rejected even when text coercion matches", rejected(lambda: c.execute("INSERT INTO entities (entity_id, kind, parent_id, parent_kind, data_json) VALUES ('5','asset',NULL,NULL,'{\"id\":5,\"kind\":\"asset\"}')")))
check("H3: NUL in project name rejected", rejected(lambda: bare().execute("INSERT INTO project VALUES (1,?,?,141120000,50803200000000,24,1,48000,0,1,0,1)", ("c"*32, "x\x00y"))))
check("H3: control character in project name rejected", rejected(lambda: bare().execute("INSERT INTO project VALUES (1,?,?,141120000,50803200000000,24,1,48000,0,1,0,1)", ("c"*32, "x\x01y"))))
check("H3: NUL in journal label rejected", rejected(lambda: fresh().execute("INSERT INTO journal VALUES (1,'nul-label','ui','edit',?,'[{}]','[]',NULL,'applied',1)", ("x\x00y",))))
check("H3: control character in journal label rejected", rejected(lambda: fresh().execute("INSERT INTO journal VALUES (1,'control-label','ui','edit',?,'[{}]','[]',NULL,'applied',1)", ("x\x01y",))))
check("H3: empty journal label rejected", rejected(lambda: fresh().execute("INSERT INTO journal VALUES (1,'empty-label','ui','edit','','[{}]','[]',NULL,'applied',1)")))
check("H3: NUL in transaction_id rejected", rejected(lambda: fresh().execute("INSERT INTO journal VALUES (1,?,'ui','edit','x','[{}]','[]',NULL,'applied',1)", ("x\x00y",))))
check("M3: commands_json over 1 MiB rejected", rejected(lambda: c.execute("INSERT INTO journal VALUES (1,'huge-cmd','ui','edit','x',?,'[]',NULL,'applied',1)", ('[' + ' ' * 1048576 + ']',))))
check("M3: changes_json over 1 MiB rejected", rejected(lambda: c.execute("INSERT INTO journal VALUES (1,'huge-change','ui','edit','x','[]',?,NULL,'applied',1)", ('[' + ' ' * 1048576 + ']',))))
check("H2: direct out-of-order undo_state update rejected", rejected(lambda: c.execute("UPDATE journal SET undo_state='undone' WHERE rev=1")))
check("H2: undo/redo rows must carry empty snapshot arrays", rejected(lambda: c.execute("INSERT INTO journal VALUES (3,'junk-undo','ui','undo','u','[]','[{}]',2,'record',3)")))
check("M1: revision metadata columns removed from entities snapshot model", not any(row[1] in ('created_revision','updated_revision') for row in c.execute("PRAGMA table_info(entities)")))
c.execute("UPDATE project SET next_id=2")
check("M2: project next_id cannot decrease", rejected(lambda: c.execute("UPDATE project SET next_id=1")))
check("empty edit command array rejected without a revision", rejected(lambda: fresh().execute("INSERT INTO journal VALUES (1,'empty-edit','ui','edit','x','[]','[]',NULL,'applied',1)")))
strict_json_error = "journal JSON must not contain duplicate keys or floating-point values"
check("journal duplicate key rejected on INSERT", rejected_for(lambda: fresh().execute("INSERT INTO journal VALUES (1,'dup-j','ui','edit','x','[{\"k\":1,\"k\":2}]','[]',NULL,'applied',1)"), strict_json_error))
check("journal float rejected on INSERT", rejected_for(lambda: fresh().execute("INSERT INTO journal VALUES (1,'float-j','ui','edit','x','[{\"k\":1.5}]','[]',NULL,'applied',1)"), strict_json_error))
json_update_db = fresh()
commit_edit(json_update_db, "json-update")
check("journal duplicate key rejected on UPDATE", rejected_for(lambda: json_update_db.execute("UPDATE journal SET commands_json='[{\"k\":1,\"k\":2}]' WHERE rev=1"), strict_json_error))
check("journal float rejected on UPDATE", rejected_for(lambda: json_update_db.execute("UPDATE journal SET commands_json='[{\"k\":1.5}]' WHERE rev=1"), strict_json_error))

# Deferred FK check must be explicitly run before dry-run rollback, otherwise rollback
# would skip the COMMIT-time validation that a real transaction receives.
c.execute("BEGIN IMMEDIATE")
ent(c, "dry_orphan", "clip", "missing_parent")
violations = c.execute("PRAGMA foreign_key_check").fetchall()
check("B2: foreign_key_check detects deferred orphan before dry-run rollback", len(violations) == 1)
c.execute("ROLLBACK")
c.execute("BEGIN IMMEDIATE")
ent(c, "commit_orphan", "clip", "missing_parent")
check("B2: real COMMIT rejects the same deferred orphan", rejected(lambda: c.execute("COMMIT")))
if c.in_transaction: c.execute("ROLLBACK")

# Atomic migration simulation: fail after DDL but before identity stamps; rollback
# must leave no schema and no version/application identity behind.
failed_migration = SQL.replace("-- Schema identity is stamped only after all schema objects have been created.", "THIS IS INTENTIONALLY INVALID SQL;\\n-- Schema identity is stamped only after all schema objects have been created.")
m = sqlite3.connect(":memory:", isolation_level=None)
try:
    m.executescript(failed_migration)
except sqlite3.Error:
    if m.in_transaction: m.execute("ROLLBACK")
check("B3: failed migration rolls back all DDL and leaves user_version 0", m.execute("PRAGMA user_version").fetchone()[0] == 0 and m.execute("SELECT count(*) FROM sqlite_master WHERE type='table'").fetchone()[0] == 0)
check("B3: failed migration leaves application_id 0", m.execute("PRAGMA application_id").fetchone()[0] == 0)

# Schema trigger tamper probe: this demonstrates why open-time fingerprinting is
# required; schema identity alone cannot prove that critical triggers still exist.
tampered = fresh()
tampered.execute("DROP TRIGGER journal_action_target_guard")
check("H1: trigger tampering leaves app_id/version intact (open fingerprint required)", tampered.execute("PRAGMA application_id").fetchone()[0] == 1096176433 and tampered.execute("PRAGMA user_version").fetchone()[0] == 2 and tampered.execute("SELECT count(*) FROM sqlite_master WHERE type='trigger' AND name='journal_action_target_guard'").fetchone()[0] == 0)

# --- REPLACE semantics: append-only journal protection depends on per-connection recursive_triggers
replace_guarded = fresh()
commit_edit(replace_guarded, "replace-protected")
replace_guarded.execute("PRAGMA recursive_triggers=ON")
check("REPLACE cannot remove append-only journal row when recursive_triggers is ON", rejected(lambda: replace_guarded.execute(
    "INSERT OR REPLACE INTO journal VALUES (2,'replace-protected','ui','edit','replacement','[{}]','[]',NULL,'applied',2)"
)))
replace_unguarded = fresh()
commit_edit(replace_unguarded, "replace-unprotected")
replace_unguarded.execute("PRAGMA recursive_triggers=OFF")
replace_unguarded.execute(
    "INSERT OR REPLACE INTO journal VALUES (2,'replace-unprotected','ui','edit','replacement','[{}]','[]',NULL,'applied',2)"
)
check("REPLACE bypass is reproducible when recursive_triggers is OFF (configuration must enforce ON)",
      replace_unguarded.execute("SELECT rev, label FROM journal").fetchall() == [(2, "replacement")])

print(f"\nALL {passed} CHECKS PASSED (SQLite {sqlite3.sqlite_version})")
