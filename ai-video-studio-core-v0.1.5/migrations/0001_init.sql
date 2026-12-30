-- AI Video Studio Project Core V1 -- hardened review candidate (v3).
-- Requires SQLite >= 3.37 (STRICT) with JSON functions. foreign_keys is per connection.
-- This migration is atomic: schema stamps are written only after every object is created.
BEGIN IMMEDIATE;

CREATE TABLE project (
    singleton_id       INTEGER PRIMARY KEY CHECK (singleton_id = 1),
    project_id         TEXT    NOT NULL CHECK (length(project_id) = 32 AND length(CAST(project_id AS BLOB)) = 32 AND project_id NOT GLOB '*[^0-9a-f]*' AND instr(project_id, char(0)) = 0),
    name               TEXT    NOT NULL CHECK (
                                    length(name) BETWEEN 1 AND 200
                                    AND length(CAST(name AS BLOB)) <= 800
                                    AND instr(name, char(0)) = 0
                                    AND name NOT GLOB '*' || '[' || char(1) || '-' || char(31) || char(127) || '-' || char(159) || ']' || '*'
                                ),
    ticks_per_second   INTEGER NOT NULL CHECK (ticks_per_second = 141120000),
    max_duration_ticks INTEGER NOT NULL CHECK (max_duration_ticks = 50803200000000),
    fps_num            INTEGER NOT NULL,
    fps_den            INTEGER NOT NULL,
    sample_rate        INTEGER NOT NULL CHECK (sample_rate IN (44100, 48000)),
    revision           INTEGER NOT NULL CHECK (revision >= 0),
    next_id            INTEGER NOT NULL CHECK (next_id >= 1),
    created_unix_ms    INTEGER NOT NULL,
    clean_shutdown     INTEGER NOT NULL CHECK (clean_shutdown IN (0, 1)),
    CHECK ((fps_num || '/' || fps_den) IN ('24000/1001','24/1','25/1','30000/1001','30/1','50/1','60000/1001','60/1'))
) STRICT;

CREATE TRIGGER project_no_delete BEFORE DELETE ON project
BEGIN SELECT RAISE(ABORT, 'project row cannot be deleted'); END;

CREATE TRIGGER project_settings_locked
BEFORE UPDATE OF project_id, ticks_per_second, max_duration_ticks, fps_num, fps_den, sample_rate ON project
BEGIN SELECT RAISE(ABORT, 'project identity and timing settings are immutable in V1'); END;

CREATE TRIGGER project_next_id_monotonic
BEFORE UPDATE OF next_id ON project
WHEN NEW.next_id <= OLD.next_id
BEGIN SELECT RAISE(ABORT, 'next_id must increase monotonically'); END;

CREATE TRIGGER project_revision_follows_journal
BEFORE UPDATE OF revision ON project
WHEN NEW.revision != OLD.revision + 1
  OR NEW.revision != (SELECT COALESCE(MAX(rev), 0) FROM journal)
BEGIN SELECT RAISE(ABORT, 'revision must advance by 1 and match the journal'); END;

-- Entity data is canonical JSON with required text identity fields. IS comparisons
-- and explicit json_type(... ) IS 'text' prevent CHECK-NULL from accepting missing keys.
CREATE TABLE entities (
    entity_id   TEXT PRIMARY KEY CHECK (
                    length(entity_id) BETWEEN 1 AND 128
                    AND length(CAST(entity_id AS BLOB)) <= 512
                    AND instr(entity_id, char(0)) = 0
                    AND entity_id NOT GLOB '*' || '[' || char(1) || '-' || char(31) || char(127) || '-' || char(159) || ']' || '*'
                ),
    kind        TEXT NOT NULL CHECK (kind IN ('asset', 'track', 'clip')),
    parent_id   TEXT,
    parent_kind TEXT,
    data_json   TEXT NOT NULL CHECK (
                    length(CAST(data_json AS BLOB)) <= 65536
                    AND json_valid(data_json)
                    AND json_type(data_json) = 'object'
                ),
    UNIQUE (entity_id, kind),
    CHECK ((kind = 'clip' AND parent_id IS NOT NULL AND parent_kind = 'track')
        OR (kind != 'clip' AND parent_id IS NULL AND parent_kind IS NULL)),
    CHECK (json_type(data_json, '$.id') IS 'text' AND json_extract(data_json, '$.id') IS entity_id),
    CHECK (json_type(data_json, '$.kind') IS 'text' AND json_extract(data_json, '$.kind') IS kind),
    CHECK ((kind = 'clip' AND json_type(data_json, '$.track_id') IS 'text' AND json_extract(data_json, '$.track_id') IS parent_id)
        OR (kind != 'clip' AND json_type(data_json, '$.track_id') IS NULL)),
    FOREIGN KEY (parent_id, parent_kind) REFERENCES entities (entity_id, kind)
        DEFERRABLE INITIALLY DEFERRED
) STRICT;
CREATE INDEX entities_parent_idx ON entities(parent_id) WHERE parent_id IS NOT NULL;
CREATE INDEX entities_kind_idx ON entities(kind);

CREATE TRIGGER entities_json_strict_insert
BEFORE INSERT ON entities
WHEN EXISTS (
    SELECT 1 FROM json_tree(NEW.data_json) AS node
    WHERE node.type = 'real'
) OR EXISTS (
    SELECT 1
      FROM json_tree(NEW.data_json) AS node
      JOIN json_tree(NEW.data_json) AS parent ON parent.id = node.parent
     WHERE parent.type = 'object'
     GROUP BY node.parent, node.key
    HAVING count(*) > 1
)
BEGIN SELECT RAISE(ABORT, 'entity JSON must not contain duplicate keys or floating-point values'); END;

CREATE TRIGGER entities_json_strict_update
BEFORE UPDATE OF data_json ON entities
WHEN EXISTS (
    SELECT 1 FROM json_tree(NEW.data_json) AS node
    WHERE node.type = 'real'
) OR EXISTS (
    SELECT 1
      FROM json_tree(NEW.data_json) AS node
      JOIN json_tree(NEW.data_json) AS parent ON parent.id = node.parent
     WHERE parent.type = 'object'
     GROUP BY node.parent, node.key
    HAVING count(*) > 1
)
BEGIN SELECT RAISE(ABORT, 'entity JSON must not contain duplicate keys or floating-point values'); END;

CREATE TABLE journal (
    rev             INTEGER PRIMARY KEY,
    transaction_id  TEXT NOT NULL UNIQUE CHECK (
                        length(transaction_id) BETWEEN 1 AND 64
                        AND length(CAST(transaction_id AS BLOB)) <= 64
                        AND instr(transaction_id, char(0)) = 0
                        AND transaction_id NOT GLOB '*[^A-Za-z0-9._:-]*'
                    ),
    origin          TEXT NOT NULL CHECK (origin IN ('ui', 'ai', 'system')),
    kind            TEXT NOT NULL CHECK (kind IN ('edit', 'undo', 'redo')),
    label           TEXT NOT NULL CHECK (
                        length(label) BETWEEN 1 AND 200
                        AND length(CAST(label AS BLOB)) <= 800
                        AND instr(label, char(0)) = 0
                        AND label NOT GLOB '*' || '[' || char(1) || '-' || char(31) || char(127) || '-' || char(159) || ']' || '*'
                    ),
    commands_json   TEXT NOT NULL CHECK (
                        length(CAST(commands_json AS BLOB)) <= 1048576
                        AND json_valid(commands_json) AND json_type(commands_json) = 'array'
                    ),
    changes_json    TEXT NOT NULL CHECK (
                        length(CAST(changes_json AS BLOB)) <= 1048576
                        AND json_valid(changes_json) AND json_type(changes_json) = 'array'
                    ),
    ref_rev         INTEGER REFERENCES journal(rev),
    undo_state      TEXT NOT NULL CHECK (undo_state IN ('applied', 'undone', 'discarded', 'record')),
    created_unix_ms INTEGER NOT NULL,
    CHECK ((kind = 'edit') = (undo_state != 'record')),
    CHECK ((kind = 'edit') = (ref_rev IS NULL)),
    CHECK (ref_rev IS NULL OR ref_rev < rev),
    CHECK (kind = 'edit' OR (commands_json = '[]' AND changes_json = '[]'))
) STRICT;

CREATE TRIGGER journal_rev_follows_project
BEFORE INSERT ON journal
WHEN NEW.rev != (SELECT revision FROM project WHERE singleton_id = 1) + 1
BEGIN SELECT RAISE(ABORT, 'journal revision must be project revision + 1'); END;

CREATE TRIGGER journal_append_only
BEFORE UPDATE ON journal
WHEN NEW.rev != OLD.rev OR NEW.transaction_id != OLD.transaction_id OR NEW.origin != OLD.origin
  OR NEW.kind != OLD.kind OR NEW.label != OLD.label OR NEW.commands_json != OLD.commands_json
  OR NEW.changes_json != OLD.changes_json OR NEW.ref_rev IS NOT OLD.ref_rev
  OR NEW.created_unix_ms != OLD.created_unix_ms
BEGIN SELECT RAISE(ABORT, 'journal rows are append-only (only undo_state may change)'); END;

-- State can change only as the consequence of the newest matching journal action.
-- SQLite does not guarantee ordering among independent AFTER INSERT triggers; each
-- AFTER trigger below is deliberately independent and must remain so.
CREATE TRIGGER journal_undo_state_transitions
BEFORE UPDATE OF undo_state ON journal
WHEN NOT (
    (OLD.undo_state = 'applied' AND NEW.undo_state = 'undone'
      AND EXISTS (SELECT 1 FROM journal action WHERE action.rev = (SELECT MAX(rev) FROM journal)
                  AND action.kind = 'undo' AND action.ref_rev = OLD.rev))
 OR (OLD.undo_state = 'undone' AND NEW.undo_state = 'applied'
      AND EXISTS (SELECT 1 FROM journal action WHERE action.rev = (SELECT MAX(rev) FROM journal)
                  AND action.kind = 'redo' AND action.ref_rev = OLD.rev))
 OR (OLD.undo_state = 'undone' AND NEW.undo_state = 'discarded'
      AND EXISTS (SELECT 1 FROM journal action WHERE action.rev = (SELECT MAX(rev) FROM journal)
                  AND action.kind = 'edit'))
)
BEGIN SELECT RAISE(ABORT, 'undo_state may change only through the matching journal action'); END;

CREATE TRIGGER journal_no_delete BEFORE DELETE ON journal
BEGIN SELECT RAISE(ABORT, 'journal rows cannot be deleted'); END;

CREATE TRIGGER journal_requires_project
BEFORE INSERT ON journal
WHEN NOT EXISTS (SELECT 1 FROM project WHERE singleton_id = 1)
BEGIN SELECT RAISE(ABORT, 'project must exist before journal entries'); END;

CREATE TRIGGER journal_insert_state_guard
BEFORE INSERT ON journal
WHEN (NEW.kind = 'edit' AND NEW.undo_state != 'applied')
  OR (NEW.kind IN ('undo', 'redo') AND NEW.undo_state != 'record')
  OR (NEW.kind = 'edit' AND json_array_length(NEW.commands_json) = 0)
BEGIN SELECT RAISE(ABORT, 'invalid initial journal state'); END;

CREATE TRIGGER journal_json_strict_insert
BEFORE INSERT ON journal
WHEN EXISTS (
    SELECT 1 FROM json_tree(NEW.commands_json) AS node
    WHERE node.type = 'real'
) OR EXISTS (
    SELECT 1
      FROM json_tree(NEW.commands_json) AS node
      JOIN json_tree(NEW.commands_json) AS parent ON parent.id = node.parent
     WHERE parent.type = 'object'
     GROUP BY node.parent, node.key
    HAVING count(*) > 1
) OR EXISTS (
    SELECT 1 FROM json_tree(NEW.changes_json) AS node
    WHERE node.type = 'real'
) OR EXISTS (
    SELECT 1
      FROM json_tree(NEW.changes_json) AS node
      JOIN json_tree(NEW.changes_json) AS parent ON parent.id = node.parent
     WHERE parent.type = 'object'
     GROUP BY node.parent, node.key
    HAVING count(*) > 1
)
BEGIN SELECT RAISE(ABORT, 'journal JSON must not contain duplicate keys or floating-point values'); END;

CREATE TRIGGER journal_json_strict_update
BEFORE UPDATE OF commands_json, changes_json ON journal
WHEN EXISTS (
    SELECT 1 FROM json_tree(NEW.commands_json) AS node
    WHERE node.type = 'real'
) OR EXISTS (
    SELECT 1
      FROM json_tree(NEW.commands_json) AS node
      JOIN json_tree(NEW.commands_json) AS parent ON parent.id = node.parent
     WHERE parent.type = 'object'
     GROUP BY node.parent, node.key
    HAVING count(*) > 1
) OR EXISTS (
    SELECT 1 FROM json_tree(NEW.changes_json) AS node
    WHERE node.type = 'real'
) OR EXISTS (
    SELECT 1
      FROM json_tree(NEW.changes_json) AS node
      JOIN json_tree(NEW.changes_json) AS parent ON parent.id = node.parent
     WHERE parent.type = 'object'
     GROUP BY node.parent, node.key
    HAVING count(*) > 1
)
BEGIN SELECT RAISE(ABORT, 'journal JSON must not contain duplicate keys or floating-point values'); END;

CREATE TRIGGER journal_action_target_guard
BEFORE INSERT ON journal
WHEN (NEW.kind = 'undo' AND NOT EXISTS (
        SELECT 1 FROM journal target WHERE target.rev = NEW.ref_rev
          AND target.kind = 'edit' AND target.undo_state = 'applied'
          AND target.rev = (SELECT MAX(rev) FROM journal WHERE kind = 'edit' AND undo_state = 'applied')
     ))
  OR (NEW.kind = 'redo' AND NOT EXISTS (
        SELECT 1 FROM journal target WHERE target.rev = NEW.ref_rev
          AND target.kind = 'edit' AND target.undo_state = 'undone'
          AND target.rev = (SELECT MIN(rev) FROM journal WHERE kind = 'edit' AND undo_state = 'undone')
     ))
BEGIN SELECT RAISE(ABORT, 'undo/redo must target the next valid edit'); END;

CREATE TRIGGER journal_apply_undo_redo
AFTER INSERT ON journal
WHEN NEW.kind IN ('undo', 'redo')
BEGIN
    UPDATE journal SET undo_state = CASE NEW.kind WHEN 'undo' THEN 'undone' ELSE 'applied' END
    WHERE rev = NEW.ref_rev;
END;

CREATE TRIGGER journal_discard_redo_stack
AFTER INSERT ON journal
WHEN NEW.kind = 'edit'
BEGIN
    UPDATE journal SET undo_state = 'discarded' WHERE kind = 'edit' AND undo_state = 'undone';
END;

CREATE TRIGGER journal_advance_project_revision
AFTER INSERT ON journal
BEGIN
    UPDATE project SET revision = NEW.rev WHERE singleton_id = 1;
END;

-- Schema identity is stamped only after all schema objects have been created.
PRAGMA application_id = 1096176433;
PRAGMA user_version = 1;
COMMIT;
