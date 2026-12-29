-- AI Video Studio Project Core V1 schema upgrade: explicit clip source assets.
-- Legacy clips remain readable with source_asset_id NULL; all new linked-clip commands
-- populate both the relational column and canonical JSON representation.
BEGIN IMMEDIATE;

ALTER TABLE entities
    ADD COLUMN source_asset_id TEXT
    REFERENCES entities(entity_id)
    DEFERRABLE INITIALLY DEFERRED;

CREATE INDEX entities_source_asset_idx
    ON entities(source_asset_id)
    WHERE source_asset_id IS NOT NULL;

CREATE TRIGGER entities_source_asset_insert
BEFORE INSERT ON entities
WHEN (NEW.kind != 'clip' AND NEW.source_asset_id IS NOT NULL)
  OR (NEW.source_asset_id IS NOT NULL AND (
        NOT EXISTS (
            SELECT 1 FROM entities asset
             WHERE asset.entity_id = NEW.source_asset_id
               AND asset.kind = 'asset'
        )
        OR json_type(NEW.data_json, '$.source_asset_id') IS NOT 'text'
        OR json_extract(NEW.data_json, '$.source_asset_id') IS NOT NEW.source_asset_id
     ))
BEGIN SELECT RAISE(ABORT, 'clip source_asset_id must reference an asset and match entity JSON'); END;

CREATE TRIGGER entities_source_asset_update
BEFORE UPDATE OF kind, source_asset_id, data_json ON entities
WHEN (NEW.kind != 'clip' AND NEW.source_asset_id IS NOT NULL)
  OR (NEW.source_asset_id IS NOT NULL AND (
        NOT EXISTS (
            SELECT 1 FROM entities asset
             WHERE asset.entity_id = NEW.source_asset_id
               AND asset.kind = 'asset'
        )
        OR json_type(NEW.data_json, '$.source_asset_id') IS NOT 'text'
        OR json_extract(NEW.data_json, '$.source_asset_id') IS NOT NEW.source_asset_id
     ))
BEGIN SELECT RAISE(ABORT, 'clip source_asset_id must reference an asset and match entity JSON'); END;

CREATE TRIGGER entities_referenced_asset_kind_locked
BEFORE UPDATE OF kind ON entities
WHEN OLD.kind = 'asset'
 AND NEW.kind != 'asset'
 AND EXISTS (
    SELECT 1 FROM entities clip
     WHERE clip.kind = 'clip'
       AND clip.source_asset_id = OLD.entity_id
 )
BEGIN SELECT RAISE(ABORT, 'asset kind cannot change while clips reference it'); END;

PRAGMA user_version = 2;
COMMIT;
