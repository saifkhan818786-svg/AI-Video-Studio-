use crate::error::{CoreError, Result};
use crate::json::{canonical_json, parse_strict_json};
use crate::model::{
    Command, CommandBatch, CommandOrigin, CommandReceipt, EntityDraft, EntityId, EntityKind,
    EntitySnapshot, MediaAvailability, MediaLocation, MediaLocationKind, Preview, ProjectConfig,
    ProjectInfo,
};
use crate::time::{FrameRate, Ticks, MAX_TICKS};
use fs2::FileExt;
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const APPLICATION_ID: i64 = 1_096_176_433;
const SCHEMA_VERSION: i64 = 2;
const BUSY_TIMEOUT_MS: u64 = 5_000;
const MAX_COMMANDS: usize = 256;
const MAX_JOURNAL_JSON_BYTES: usize = 1_048_576;
const MAX_ENTITY_JSON_BYTES: usize = 65_536;
const MIGRATION: &str = include_str!("../../migrations/0001_init.sql");
const MIGRATION_V2: &str = include_str!("../../migrations/0002_clip_source_asset.sql");
const EXPECTED_FINGERPRINT: &str = include_str!("../../schema_fingerprint.txt");

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct EntityRecord {
    entity_id: String,
    kind: String,
    parent_id: Option<String>,
    parent_kind: Option<String>,
    #[serde(default)]
    source_asset_id: Option<String>,
    data_json: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct Change {
    entity_id: String,
    before: Option<EntityRecord>,
    after: Option<EntityRecord>,
}

/// Metadata describing the exact SQLite snapshot published by `Store::backup_to`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupReceipt {
    /// Canonical path to the published .avs backup.
    pub path: PathBuf,
    /// Stable identity of the source project captured in the snapshot.
    pub project_id: String,
    /// Project revision captured by the snapshot.
    pub captured_revision: i64,
    /// Database schema version captured by the snapshot.
    pub schema_version: i64,
    /// Published SQLite database size in bytes.
    pub byte_length: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BackupRestoreStage {
    Snapshot,
    Copy,
    Validation,
    OpenValidation,
    Sync,
    Publish,
    #[cfg(unix)]
    DirectorySync,
}

pub struct Store {
    connection: Connection,
    path: PathBuf,
    lock_file: File,
}

impl Store {
    pub fn create(path: impl AsRef<Path>, name: &str, config: ProjectConfig) -> Result<Self> {
        validate_text(name, 200, 800)?;
        FrameRate::new(config.fps_num, config.fps_den).map_err(|_| CoreError::InvalidTime)?;
        if !matches!(config.sample_rate, 44_100 | 48_000) {
            return Err(CoreError::InvalidCommand("unsupported sample rate".into()));
        }

        let requested_path = path.as_ref();
        validate_project_extension(requested_path)?;
        let requested_parent = requested_path.parent().unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(requested_parent)?;
        let parent = fs::canonicalize(requested_parent)?;
        let filename = requested_path
            .file_name()
            .ok_or_else(|| CoreError::InvalidCommand("project path has no file name".into()))?;
        let destination = parent.join(filename);
        let lock_file = acquire_project_lock(&destination)?;
        if destination.exists() {
            return Err(CoreError::InvalidCommand(
                "project destination already exists".into(),
            ));
        }
        let mut temporary = None;
        for attempt in 0..32_u32 {
            let candidate = parent.join(format!(
                ".{}.{}.{}.tmp",
                filename.to_string_lossy(),
                std::process::id(),
                attempt
            ));
            if !candidate.exists() {
                temporary = Some(candidate);
                break;
            }
        }
        let temporary = temporary
            .ok_or_else(|| CoreError::InvalidCommand("could not reserve temporary path".into()))?;

        let result = (|| {
            let connection = Connection::open(&temporary)?;
            configure_connection(&connection)?;
            connection.execute_batch(MIGRATION)?;
            connection.execute_batch(MIGRATION_V2)?;
            let project_id = uuid::Uuid::new_v4().simple().to_string();
            let created_ms = now_ms()?;
            connection.execute(
                "INSERT INTO project (singleton_id, project_id, name, ticks_per_second, max_duration_ticks, fps_num, fps_den, sample_rate, revision, next_id, created_unix_ms, clean_shutdown) VALUES (1, ?1, ?2, 141120000, 50803200000000, ?3, ?4, ?5, 0, 1, ?6, 0)",
                params![project_id, name, config.fps_num, config.fps_den, config.sample_rate, created_ms],
            )?;
            verify_schema(&connection)?;
            connection.close().map_err(|(_, error)| error)?;
            OpenOptions::new()
                .read(true)
                .write(true)
                .open(&temporary)?
                .sync_all()?;
            // Windows does not reliably permit hard-link creation in all supported
            // environments. Rename is atomic on the same volume and fails rather
            // than replacing an existing destination on Windows.
            #[cfg(windows)]
            fs::rename(&temporary, &destination)?;
            #[cfg(not(windows))]
            {
                fs::hard_link(&temporary, &destination)?;
                fs::remove_file(&temporary)?;
            }
            // Opening a directory as a File is supported on Unix, but returns
            // ACCESS_DENIED on Windows. Directory durability sync is best-effort
            // only on platforms where std exposes it.
            #[cfg(unix)]
            if let Ok(directory) = fs::File::open(parent) {
                directory.sync_all()?;
            }
            Self::open_locked(&destination, lock_file)
        })();
        if temporary.exists() {
            let _ = fs::remove_file(&temporary);
        }
        result
    }

    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let requested_path = path.as_ref();
        validate_project_extension(requested_path)?;
        if !requested_path.exists() {
            return Err(CoreError::ProjectNotFound);
        }
        let path = fs::canonicalize(requested_path)?;
        Self::open_locked(&path, acquire_project_lock(&path)?)
    }

    fn open_locked(path: &Path, lock_file: File) -> Result<Self> {
        let connection = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        configure_connection(&connection)?;
        let application_id: i64 =
            connection.query_row("PRAGMA application_id", [], |row| row.get(0))?;
        if application_id != APPLICATION_ID {
            return Err(CoreError::WrongApplicationId);
        }
        let version: i64 = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        match version {
            1 => connection.execute_batch(MIGRATION_V2)?,
            SCHEMA_VERSION => {}
            other => return Err(CoreError::UnsupportedSchemaVersion(other)),
        }
        let upgraded_version: i64 =
            connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if upgraded_version != SCHEMA_VERSION {
            return Err(CoreError::UnsupportedSchemaVersion(upgraded_version));
        }
        verify_schema(&connection)?;
        let info = read_project_info(&connection)?;
        if !info.clean_shutdown {
            let quick_check: String =
                connection.query_row("PRAGMA quick_check", [], |row| row.get(0))?;
            if quick_check != "ok" || foreign_key_violations(&connection)? {
                return Err(CoreError::CorruptProject);
            }
        }
        connection.execute(
            "UPDATE project SET clean_shutdown = 0 WHERE singleton_id = 1",
            [],
        )?;
        Ok(Self {
            connection,
            path: path.to_path_buf(),
            lock_file,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn info(&self) -> Result<ProjectInfo> {
        read_project_info(&self.connection)
    }

    /// Return the immutable sequence configuration stored in the authoritative project database.
    pub fn config(&self) -> Result<ProjectConfig> {
        self.connection
            .query_row(
                "SELECT fps_num, fps_den, sample_rate FROM project WHERE singleton_id = 1",
                [],
                |row| {
                    Ok(ProjectConfig {
                        fps_num: row.get(0)?,
                        fps_den: row.get(1)?,
                        sample_rate: row.get(2)?,
                    })
                },
            )
            .map_err(Into::into)
    }

    /// Flush committed project data to the project file before reporting an explicit save.
    pub fn save(&self) -> Result<()> {
        OpenOptions::new()
            .read(true)
            .write(true)
            .open(&self.path)?
            .sync_all()?;
        #[cfg(unix)]
        if let Some(parent) = self.path.parent() {
            File::open(parent)?.sync_all()?;
        }
        Ok(())
    }

    /// Return the edit revision that can be undone next, if any.
    ///
    /// This is read-only and does not change the project revision or journal.
    /// The returned revision must be passed to `undo` together with the
    /// current project revision from `info`.
    pub fn next_undo_revision(&self) -> Result<Option<i64>> {
        self.connection
            .query_row(
                "SELECT MAX(rev) FROM journal WHERE kind = 'edit' AND undo_state = 'applied'",
                [],
                |row| row.get(0),
            )
            .map_err(Into::into)
    }

    /// Return the edit revision that can be redone next, if any.
    ///
    /// This is read-only and does not change the project revision or journal.
    /// The returned revision must be passed to `redo` together with the
    /// current project revision from `info`.
    pub fn next_redo_revision(&self) -> Result<Option<i64>> {
        self.connection
            .query_row(
                "SELECT MIN(rev) FROM journal WHERE kind = 'edit' AND undo_state = 'undone'",
                [],
                |row| row.get(0),
            )
            .map_err(Into::into)
    }

    /// Read one entity without changing the project revision or journal.
    pub fn get_entity(&self, id: &EntityId) -> Result<Option<EntitySnapshot>> {
        validate_entity_id(id)?;
        load_entity(&self.connection, &id.0)?
            .map(entity_snapshot)
            .transpose()
    }

    /// Read entities in stable order. Passing None returns all entity kinds.
    pub fn list_entities(&self, kind: Option<EntityKind>) -> Result<Vec<EntitySnapshot>> {
        let kind_filter = kind.map(EntityKind::as_str);
        let mut statement = self.connection.prepare(
            "SELECT entity_id, kind, parent_id, parent_kind, data_json, source_asset_id
             FROM entities
             WHERE (?1 IS NULL OR kind = ?1)
             ORDER BY CASE kind WHEN 'track' THEN 0 WHEN 'clip' THEN 1 WHEN 'asset' THEN 2 ELSE 3 END,
                      entity_id",
        )?;
        let records = statement.query_map(params![kind_filter], |row| {
            Ok(EntityRecord {
                entity_id: row.get(0)?,
                kind: row.get(1)?,
                parent_id: row.get(2)?,
                parent_kind: row.get(3)?,
                data_json: row.get(4)?,
                source_asset_id: row.get(5)?,
            })
        })?;
        let mut snapshots = Vec::new();
        for record in records {
            snapshots.push(entity_snapshot(record?)?);
        }
        Ok(snapshots)
    }

    /// Open an asset's media as a retained, read-only capability handle.
    ///
    /// Project-relative files are constrained to the project directory.
    /// External absolute files are opened relative to their selected parent
    /// directory; the returned handle can be passed to preview/render workers
    /// without reopening an ambient path.
    pub fn open_asset_media(&self, asset_id: &EntityId) -> Result<cap_std::fs::File> {
        validate_entity_id(asset_id)?;
        let entity = require_entity(&self.connection, asset_id, "asset")?;
        let data = parse_strict_json(&entity.data_json)?;
        let Some(value) = data.get("media_location") else {
            return Err(CoreError::InvalidCommand(
                "asset has no linked media file".into(),
            ));
        };
        let location: MediaLocation = serde_json::from_value(value.clone())?;
        validate_media_location_syntax(&location)?;

        match location.kind {
            MediaLocationKind::ProjectRelative => {
                let root = self.path.parent().unwrap_or_else(|| Path::new("."));
                crate::safe_fs::SafeProjectMediaRoot::open(root)?
                    .open_read(&location.path)
                    .map_err(Into::into)
            }
            MediaLocationKind::ExternalAbsolute => {
                crate::safe_fs::open_external_read(&location.path).map_err(Into::into)
            }
        }
    }

    /// Inspect an asset's current locator without changing project state.
    pub fn media_availability(&self, asset_id: &EntityId) -> Result<MediaAvailability> {
        validate_entity_id(asset_id)?;
        let entity = require_entity(&self.connection, asset_id, "asset")?;
        let data = parse_strict_json(&entity.data_json)?;
        let Some(value) = data.get("media_location") else {
            return Ok(MediaAvailability::Unresolved);
        };
        let location: MediaLocation = serde_json::from_value(value.clone())?;
        Ok(inspect_media_location(&self.path, &location))
    }

    pub fn execute(&mut self, batch: &CommandBatch) -> Result<CommandReceipt> {
        validate_batch(batch)?;
        let commands_json = canonical_json(&batch.commands)?;
        let request = RequestIdentity {
            transaction_id: &batch.transaction_id,
            origin: batch.origin,
            kind: "edit",
            label: &batch.label,
            ref_rev: None,
            commands_json: &commands_json,
            expected_revision: batch.expected_revision,
        };
        begin_immediate(&self.connection)?;
        let outcome = (|| {
            if let Some(receipt) = self.idempotent_receipt(&request)? {
                return Ok(receipt);
            }
            check_revision(&self.connection, batch.expected_revision)?;
            let before = apply_commands(&self.connection, &self.path, &batch.commands)?;
            let changes = fold_changes(&self.connection, before)?;
            if changes.is_empty() {
                return Err(CoreError::NothingChanged);
            }
            let changes_json = canonical_json(&changes)?;
            if changes_json.len() > MAX_JOURNAL_JSON_BYTES {
                return Err(CoreError::LimitExceeded);
            }
            let revision = batch.expected_revision + 1;
            self.insert_journal(
                revision,
                &batch.transaction_id,
                batch.origin,
                "edit",
                &batch.label,
                &commands_json,
                &changes_json,
                None,
                "applied",
            )?;
            ensure_foreign_keys(&self.connection)?;
            Ok(CommandReceipt {
                transaction_id: batch.transaction_id.clone(),
                revision,
                affected_entities: changes
                    .iter()
                    .map(|change| EntityId(change.entity_id.clone()))
                    .collect(),
                replayed: false,
            })
        })();
        finish_transaction(&self.connection, &batch.transaction_id, outcome)
    }

    pub fn dry_run(&mut self, batch: &CommandBatch) -> Result<Preview> {
        validate_batch(batch)?;
        begin_immediate(&self.connection)?;
        let outcome = (|| {
            check_revision(&self.connection, batch.expected_revision)?;
            let before = apply_commands(&self.connection, &self.path, &batch.commands)?;
            let changes = fold_changes(&self.connection, before)?;
            if changes.is_empty() {
                return Err(CoreError::NothingChanged);
            }
            ensure_foreign_keys(&self.connection)?;
            Ok(Preview {
                affected_entities: changes
                    .iter()
                    .map(|change| EntityId(change.entity_id.clone()))
                    .collect(),
                expected_revision: batch.expected_revision,
            })
        })();
        rollback_always(&self.connection, &batch.transaction_id, outcome)
    }

    pub fn undo(
        &mut self,
        target_revision: i64,
        expected_revision: i64,
        transaction_id: &str,
        origin: CommandOrigin,
        label: &str,
    ) -> Result<CommandReceipt> {
        self.apply_history(
            "undo",
            target_revision,
            expected_revision,
            transaction_id,
            origin,
            label,
        )
    }

    pub fn redo(
        &mut self,
        target_revision: i64,
        expected_revision: i64,
        transaction_id: &str,
        origin: CommandOrigin,
        label: &str,
    ) -> Result<CommandReceipt> {
        self.apply_history(
            "redo",
            target_revision,
            expected_revision,
            transaction_id,
            origin,
            label,
        )
    }

    /// Create a consistent SQLite snapshot at a new .avs destination.
    ///
    /// The source project remains open and unchanged. The destination is never
    /// replaced; publication occurs only after the snapshot passes integrity
    /// and schema validation.
    pub fn backup_to(&self, destination: impl AsRef<Path>) -> Result<BackupReceipt> {
        self.backup_to_with_hook(destination, |_| Ok(()))
    }

    fn backup_to_with_hook<F>(
        &self,
        destination: impl AsRef<Path>,
        mut before_stage: F,
    ) -> Result<BackupReceipt>
    where
        F: FnMut(BackupRestoreStage) -> Result<()>,
    {
        let project_info = self.info()?;
        let requested = destination.as_ref();
        validate_project_extension(requested)?;
        let requested_parent = requested.parent().unwrap_or_else(|| Path::new("."));
        let parent = fs::canonicalize(requested_parent)?;
        let filename = requested
            .file_name()
            .ok_or_else(|| CoreError::InvalidCommand("backup path has no file name".into()))?;
        let destination = parent.join(filename);
        if destination == self.path || destination.exists() {
            return Err(CoreError::InvalidCommand(
                "backup destination must be a new file separate from the open project".into(),
            ));
        }

        let mut reserved = None;
        for attempt in 0..32_u32 {
            let candidate = parent.join(format!(
                ".{}.{}.{}.backup.tmp",
                filename.to_string_lossy(),
                std::process::id(),
                attempt
            ));
            match OpenOptions::new()
                .write(true)
                .read(true)
                .create_new(true)
                .open(&candidate)
            {
                Ok(file) => {
                    drop(file);
                    reserved = Some(candidate);
                    break;
                }
                Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error.into()),
            }
        }
        let temporary = reserved.ok_or_else(|| {
            CoreError::InvalidCommand("could not reserve backup temporary file".into())
        })?;

        let result = (|| {
            before_stage(BackupRestoreStage::Snapshot)?;
            let temporary_name = temporary.to_str().ok_or_else(|| {
                CoreError::InvalidCommand("backup path is not valid UTF-8".into())
            })?;
            self.connection
                .execute("VACUUM INTO ?1", [temporary_name])?;

            before_stage(BackupRestoreStage::Validation)?;
            validate_snapshot(&temporary)?;
            let byte_length = fs::metadata(&temporary)?.len();
            before_stage(BackupRestoreStage::Sync)?;
            OpenOptions::new()
                .read(true)
                .write(true)
                .open(&temporary)?
                .sync_all()?;

            // A same-volume hard link publishes without replacing an existing
            // destination, including when another process races this operation.
            before_stage(BackupRestoreStage::Publish)?;
            fs::hard_link(&temporary, &destination)?;
            fs::remove_file(&temporary)?;

            #[cfg(unix)]
            {
                before_stage(BackupRestoreStage::DirectorySync).map_err(|error| {
                    CoreError::PublishedButNotDurable {
                        path: destination.clone(),
                        reason: error.to_string(),
                    }
                })?;
                sync_published_parent(&parent, &destination)?;
            }

            Ok(BackupReceipt {
                path: destination.clone(),
                project_id: project_info.project_id.clone(),
                captured_revision: project_info.revision,
                schema_version: SCHEMA_VERSION,
                byte_length,
            })
        })();

        if temporary.exists() {
            let _ = fs::remove_file(&temporary);
        }
        result
    }

    /// Restore a validated backup to a new .avs destination without replacing files.
    ///
    /// The backup is never modified. The restored project is published only after
    /// its copied SQLite database passes the same integrity and schema checks.
    pub fn restore_from(
        backup: impl AsRef<Path>,
        destination: impl AsRef<Path>,
    ) -> Result<PathBuf> {
        Self::restore_from_with_hook(backup, destination, |_| Ok(()))
    }

    fn restore_from_with_hook<F>(
        backup: impl AsRef<Path>,
        destination: impl AsRef<Path>,
        mut before_stage: F,
    ) -> Result<PathBuf>
    where
        F: FnMut(BackupRestoreStage) -> Result<()>,
    {
        let backup_requested = backup.as_ref();
        validate_project_extension(backup_requested)?;
        let backup_path = fs::canonicalize(backup_requested)?;
        if !backup_path.is_file() {
            return Err(CoreError::InvalidCommand(
                "backup source must be a regular file".into(),
            ));
        }
        validate_snapshot(&backup_path)?;

        let requested = destination.as_ref();
        validate_project_extension(requested)?;
        let requested_parent = requested.parent().unwrap_or_else(|| Path::new("."));
        let parent = fs::canonicalize(requested_parent)?;
        let filename = requested
            .file_name()
            .ok_or_else(|| CoreError::InvalidCommand("restore path has no file name".into()))?;
        let destination = parent.join(filename);
        if destination == backup_path || destination.exists() {
            return Err(CoreError::InvalidCommand(
                "restore destination must be a new file separate from the backup".into(),
            ));
        }

        let mut reserved = None;
        for attempt in 0..32_u32 {
            let candidate = parent.join(format!(
                ".{}.{}.{}.restore.tmp",
                filename.to_string_lossy(),
                std::process::id(),
                attempt
            ));
            match OpenOptions::new()
                .write(true)
                .read(true)
                .create_new(true)
                .open(&candidate)
            {
                Ok(file) => {
                    drop(file);
                    reserved = Some(candidate);
                    break;
                }
                Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error.into()),
            }
        }
        let temporary = reserved.ok_or_else(|| {
            CoreError::InvalidCommand("could not reserve restore temporary file".into())
        })?;

        let result = (|| {
            before_stage(BackupRestoreStage::Copy)?;
            fs::copy(&backup_path, &temporary)?;
            before_stage(BackupRestoreStage::Validation)?;
            validate_snapshot(&temporary)?;

            // Exercise the normal writable Store-open path before publication:
            // this verifies connection PRAGMAs, schema, project metadata, and
            // the exclusive project lock against the copied database.
            before_stage(BackupRestoreStage::OpenValidation)?;
            let mut lock_acquired = false;
            let open_validation = (|| {
                let lock_file = acquire_project_lock(&temporary)?;
                lock_acquired = true;
                let restored_store = Self::open_locked(&temporary, lock_file)?;
                restored_store.close()
            })();
            if lock_acquired {
                let mut lock_name = temporary.as_os_str().to_os_string();
                lock_name.push(".lock");
                fs::remove_file(PathBuf::from(lock_name))?;
            }
            open_validation?;

            before_stage(BackupRestoreStage::Sync)?;
            OpenOptions::new()
                .read(true)
                .write(true)
                .open(&temporary)?
                .sync_all()?;

            // Hard-link publication is atomic and fails if the destination races
            // into existence; it never replaces an existing project.
            before_stage(BackupRestoreStage::Publish)?;
            fs::hard_link(&temporary, &destination)?;
            fs::remove_file(&temporary)?;

            #[cfg(unix)]
            {
                before_stage(BackupRestoreStage::DirectorySync).map_err(|error| {
                    CoreError::PublishedButNotDurable {
                        path: destination.clone(),
                        reason: error.to_string(),
                    }
                })?;
                sync_published_parent(&parent, &destination)?;
            }

            Ok(destination.clone())
        })();

        if temporary.exists() {
            let _ = fs::remove_file(&temporary);
        }
        result
    }

    pub fn close(self) -> Result<()> {
        self.connection.execute(
            "UPDATE project SET clean_shutdown = 1 WHERE singleton_id = 1",
            [],
        )?;
        self.connection.close().map_err(|(_, error)| error)?;
        FileExt::unlock(&self.lock_file)?;
        Ok(())
    }

    fn apply_history(
        &mut self,
        kind: &'static str,
        target_revision: i64,
        expected_revision: i64,
        transaction_id: &str,
        origin: CommandOrigin,
        label: &str,
    ) -> Result<CommandReceipt> {
        validate_transaction_id(transaction_id)?;
        validate_text(label, 200, 800)?;
        if expected_revision < 0 || target_revision < 1 {
            return Err(CoreError::InvalidCommand("invalid history revision".into()));
        }
        let empty = "[]";
        let request = RequestIdentity {
            transaction_id,
            origin,
            kind,
            label,
            ref_rev: Some(target_revision),
            commands_json: empty,
            expected_revision,
        };
        begin_immediate(&self.connection)?;
        let outcome = (|| {
            if let Some(receipt) = self.idempotent_receipt(&request)? {
                return Ok(receipt);
            }
            check_revision(&self.connection, expected_revision)?;
            let state = if kind == "undo" { "applied" } else { "undone" };
            let target: Option<(String, String)> = self
                .connection
                .query_row(
                    "SELECT kind, changes_json FROM journal WHERE rev = ?1 AND undo_state = ?2",
                    params![target_revision, state],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            let (target_kind, changes_json) = target.ok_or(CoreError::HistoryConflict)?;
            if target_kind != "edit" {
                return Err(CoreError::HistoryConflict);
            }
            let next_target: Option<i64> = if kind == "undo" {
                self.connection.query_row(
                    "SELECT MAX(rev) FROM journal WHERE kind='edit' AND undo_state='applied'",
                    [],
                    |row| row.get(0),
                )?
            } else {
                self.connection.query_row(
                    "SELECT MIN(rev) FROM journal WHERE kind='edit' AND undo_state='undone'",
                    [],
                    |row| row.get(0),
                )?
            };
            if next_target != Some(target_revision) {
                return Err(CoreError::HistoryConflict);
            }
            let changes: Vec<Change> = serde_json::from_str(&changes_json)?;
            apply_history_changes(&self.connection, &changes, kind == "undo")?;
            ensure_foreign_keys(&self.connection)?;
            let revision = expected_revision + 1;
            self.insert_journal(
                revision,
                transaction_id,
                origin,
                kind,
                label,
                empty,
                empty,
                Some(target_revision),
                "record",
            )?;
            Ok(CommandReceipt {
                transaction_id: transaction_id.to_owned(),
                revision,
                affected_entities: changes
                    .iter()
                    .map(|change| EntityId(change.entity_id.clone()))
                    .collect(),
                replayed: false,
            })
        })();
        finish_transaction(&self.connection, transaction_id, outcome)
    }

    fn idempotent_receipt(&self, request: &RequestIdentity<'_>) -> Result<Option<CommandReceipt>> {
        let existing: Option<JournalRecord> = self
            .connection
            .query_row(
                "SELECT rev, origin, kind, label, ref_rev, commands_json, changes_json FROM journal WHERE transaction_id = ?1",
                [request.transaction_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?, row.get(6)?)),
            )
            .optional()?;
        let Some((revision, origin, kind, label, ref_rev, commands_json, changes_json)) = existing
        else {
            return Ok(None);
        };
        if origin != request.origin.as_str()
            || kind != request.kind
            || label != request.label
            || ref_rev != request.ref_rev
            || commands_json != request.commands_json
            || revision - 1 != request.expected_revision
        {
            return Err(CoreError::IdempotencyConflict);
        }
        let affected_entities = if request.kind == "edit" {
            serde_json::from_str::<Vec<Change>>(&changes_json)?
                .into_iter()
                .map(|change| EntityId(change.entity_id))
                .collect()
        } else {
            let ref_rev = request
                .ref_rev
                .expect("history requests have a reference revision");
            let changes: String = self.connection.query_row(
                "SELECT changes_json FROM journal WHERE rev = ?1",
                [ref_rev],
                |row| row.get(0),
            )?;
            serde_json::from_str::<Vec<Change>>(&changes)?
                .into_iter()
                .map(|change| EntityId(change.entity_id))
                .collect()
        };
        Ok(Some(CommandReceipt {
            transaction_id: request.transaction_id.to_owned(),
            revision,
            affected_entities,
            replayed: true,
        }))
    }

    #[allow(clippy::too_many_arguments)]
    fn insert_journal(
        &self,
        revision: i64,
        transaction_id: &str,
        origin: CommandOrigin,
        kind: &str,
        label: &str,
        commands_json: &str,
        changes_json: &str,
        ref_revision: Option<i64>,
        undo_state: &str,
    ) -> Result<()> {
        self.connection.execute(
            "INSERT INTO journal (rev, transaction_id, origin, kind, label, commands_json, changes_json, ref_rev, undo_state, created_unix_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![revision, transaction_id, origin.as_str(), kind, label, commands_json, changes_json, ref_revision, undo_state, now_ms()?],
        )?;
        Ok(())
    }
}

struct RequestIdentity<'a> {
    transaction_id: &'a str,
    origin: CommandOrigin,
    kind: &'a str,
    label: &'a str,
    ref_rev: Option<i64>,
    commands_json: &'a str,
    expected_revision: i64,
}

type JournalRecord = (i64, String, String, String, Option<i64>, String, String);

fn configure_connection(connection: &Connection) -> Result<()> {
    connection.busy_timeout(std::time::Duration::from_millis(BUSY_TIMEOUT_MS))?;
    connection.execute_batch(
        "PRAGMA foreign_keys = ON;
         PRAGMA recursive_triggers = ON;
         PRAGMA trusted_schema = OFF;",
    )?;
    let foreign_keys: i64 = connection.query_row("PRAGMA foreign_keys", [], |row| row.get(0))?;
    let recursive: i64 = connection.query_row("PRAGMA recursive_triggers", [], |row| row.get(0))?;
    let trusted: i64 = connection.query_row("PRAGMA trusted_schema", [], |row| row.get(0))?;
    let busy_timeout: i64 = connection.query_row("PRAGMA busy_timeout", [], |row| row.get(0))?;
    if foreign_keys != 1 || recursive != 1 || trusted != 0 || busy_timeout != BUSY_TIMEOUT_MS as i64
    {
        return Err(CoreError::ForeignKeysUnavailable);
    }
    let mut defensive = 0;
    let result = unsafe {
        rusqlite::ffi::sqlite3_db_config(
            connection.handle(),
            rusqlite::ffi::SQLITE_DBCONFIG_DEFENSIVE,
            1,
            &mut defensive,
        )
    };
    if result != rusqlite::ffi::SQLITE_OK || defensive != 1 {
        return Err(CoreError::CorruptProject);
    }
    Ok(())
}

#[cfg(unix)]
fn sync_published_parent(parent: &Path, destination: &Path) -> Result<()> {
    let directory = File::open(parent).map_err(|error| CoreError::PublishedButNotDurable {
        path: destination.to_path_buf(),
        reason: error.to_string(),
    })?;
    directory
        .sync_all()
        .map_err(|error| CoreError::PublishedButNotDurable {
            path: destination.to_path_buf(),
            reason: error.to_string(),
        })
}

fn acquire_project_lock(project_path: &Path) -> Result<File> {
    let mut lock_name = project_path.as_os_str().to_os_string();
    lock_name.push(".lock");
    let lock_file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(PathBuf::from(lock_name))?;
    match lock_file.try_lock_exclusive() {
        Ok(()) => Ok(lock_file),
        Err(error) if error.kind() == ErrorKind::WouldBlock => Err(CoreError::ProjectInUse),
        // Windows reports a conflicting LockFileEx range as ERROR_LOCK_VIOLATION (33),
        // rather than mapping it to std::io::ErrorKind::WouldBlock.
        #[cfg(windows)]
        Err(error) if error.raw_os_error() == Some(33) => Err(CoreError::ProjectInUse),
        Err(error) => Err(CoreError::Io(error)),
    }
}

fn validate_project_extension(path: &Path) -> Result<()> {
    if path.extension().and_then(|extension| extension.to_str()) != Some("avs") {
        return Err(CoreError::InvalidCommand(
            "project files must use the .avs extension".into(),
        ));
    }
    Ok(())
}

fn verify_schema(connection: &Connection) -> Result<()> {
    let mut statement = connection.prepare(
        "SELECT type, name, tbl_name, sql FROM sqlite_schema WHERE type IN ('table','index','view','trigger') AND name NOT LIKE 'sqlite_%' ORDER BY type, name, tbl_name",
    )?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
            ))
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    if rows.iter().any(|row| row.3.is_none()) {
        return Err(CoreError::SchemaMismatch);
    }
    let bytes = serde_json::to_vec(&rows)?;
    let digest = format!("{:x}", Sha256::digest(bytes));
    if digest != EXPECTED_FINGERPRINT.trim() {
        return Err(CoreError::SchemaMismatch);
    }
    Ok(())
}

fn read_project_info(connection: &Connection) -> Result<ProjectInfo> {
    let (ticks_per_second, max_duration): (i64, i64) = connection
        .query_row(
            "SELECT ticks_per_second, max_duration_ticks FROM project WHERE singleton_id=1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?
        .ok_or(CoreError::CorruptProject)?;
    if ticks_per_second != 141_120_000 || max_duration != MAX_TICKS {
        return Err(CoreError::CorruptProject);
    }
    connection
        .query_row(
            "SELECT project_id, name, revision, next_id, clean_shutdown FROM project WHERE singleton_id=1",
            [],
            |row| {
                Ok(ProjectInfo {
                    project_id: row.get(0)?,
                    name: row.get(1)?,
                    revision: row.get(2)?,
                    next_id: row.get(3)?,
                    clean_shutdown: row.get::<_, i64>(4)? == 1,
                })
            },
        )
        .optional()?
        .ok_or(CoreError::CorruptProject)
}

fn foreign_key_violations(connection: &Connection) -> Result<bool> {
    let mut statement = connection.prepare("PRAGMA foreign_key_check")?;
    Ok(statement.exists([])?)
}

fn ensure_foreign_keys(connection: &Connection) -> Result<()> {
    if foreign_key_violations(connection)? {
        Err(CoreError::CorruptProject)
    } else {
        Ok(())
    }
}

fn begin_immediate(connection: &Connection) -> Result<()> {
    connection.execute_batch("BEGIN IMMEDIATE")?;
    Ok(())
}

fn finish_transaction<T>(
    connection: &Connection,
    transaction_id: &str,
    result: Result<T>,
) -> Result<T> {
    match result {
        Ok(value) => match connection.execute_batch("COMMIT") {
            Ok(()) => Ok(value),
            Err(error) => {
                // Once SQLite has left the transaction state, a COMMIT error alone
                // cannot prove whether the write committed or was rolled back.
                if commit_error_requires_reconciliation(connection) {
                    return Err(CoreError::TransactionOutcomeUnknown(
                        transaction_id.to_owned(),
                    ));
                }
                if connection.execute_batch("ROLLBACK").is_err() {
                    return Err(CoreError::TransactionOutcomeUnknown(
                        transaction_id.to_owned(),
                    ));
                }
                Err(CoreError::Sqlite(error))
            }
        },
        Err(error) => {
            if connection.execute_batch("ROLLBACK").is_err() {
                return Err(CoreError::TransactionOutcomeUnknown(
                    transaction_id.to_owned(),
                ));
            }
            Err(error)
        }
    }
}

fn commit_error_requires_reconciliation(connection: &Connection) -> bool {
    // Non-zero means SQLite currently has no active transaction.
    unsafe { rusqlite::ffi::sqlite3_get_autocommit(connection.handle()) != 0 }
}

fn rollback_always<T>(
    connection: &Connection,
    transaction_id: &str,
    result: Result<T>,
) -> Result<T> {
    let rollback = connection.execute_batch("ROLLBACK");
    match (result, rollback) {
        (Ok(value), Ok(())) => Ok(value),
        (Err(error), Ok(())) => Err(error),
        (_, Err(_)) => Err(CoreError::TransactionOutcomeUnknown(
            transaction_id.to_owned(),
        )),
    }
}

fn validate_batch(batch: &CommandBatch) -> Result<()> {
    validate_transaction_id(&batch.transaction_id)?;
    validate_text(&batch.label, 200, 800)?;
    if batch.expected_revision < 0 {
        return Err(CoreError::InvalidCommand(
            "negative expected revision".into(),
        ));
    }
    if batch.commands.is_empty() {
        return Err(CoreError::EmptyBatch);
    }
    if batch.commands.len() > MAX_COMMANDS {
        return Err(CoreError::LimitExceeded);
    }
    for command in &batch.commands {
        match command {
            Command::CreateTrackAuto { name } | Command::CreateAssetAuto { name } => {
                validate_text(name, 200, 800)?;
            }
            Command::CreateClipAuto {
                track_id,
                asset_id,
                start_ticks,
                source_in_ticks,
                source_out_ticks,
            } => {
                validate_entity_id(track_id)?;
                validate_entity_id(asset_id)?;
                validate_clip_times(*start_ticks, *source_in_ticks, *source_out_ticks)?;
            }
            Command::CreateClipFromAsset {
                id,
                track_id,
                asset_id,
                start_ticks,
                source_in_ticks,
                source_out_ticks,
            } => {
                validate_entity_id(id)?;
                validate_entity_id(track_id)?;
                validate_entity_id(asset_id)?;
                validate_clip_times(*start_ticks, *source_in_ticks, *source_out_ticks)?;
            }
            Command::CreateTrack { track } | Command::CreateAsset { asset: track } => {
                validate_entity_id(&track.id)?;
                validate_text(&track.name, 200, 800)?;
            }
            Command::RenameTrack { track_id, name } => {
                validate_entity_id(track_id)?;
                validate_text(name, 200, 800)?;
            }
            Command::CreateClip {
                id,
                track_id,
                start_ticks,
                source_in_ticks,
                source_out_ticks,
            } => {
                validate_entity_id(id)?;
                validate_entity_id(track_id)?;
                validate_clip_times(*start_ticks, *source_in_ticks, *source_out_ticks)?;
            }
            Command::MoveClip {
                clip_id,
                track_id,
                start_ticks,
            } => {
                validate_entity_id(clip_id)?;
                validate_entity_id(track_id)?;
                if *start_ticks < 0 || *start_ticks > MAX_TICKS {
                    return Err(CoreError::InvalidTime);
                }
            }
            Command::TrimClip {
                clip_id,
                source_in_ticks,
                source_out_ticks,
            } => {
                validate_entity_id(clip_id)?;
                if *source_in_ticks < 0 || source_out_ticks <= source_in_ticks {
                    return Err(CoreError::InvalidTime);
                }
            }
            Command::SplitClip {
                clip_id,
                split_at_ticks,
            } => {
                validate_entity_id(clip_id)?;
                if *split_at_ticks < 0 || *split_at_ticks > MAX_TICKS {
                    return Err(CoreError::InvalidTime);
                }
            }
            Command::SetAssetLocation { asset_id, location } => {
                validate_entity_id(asset_id)?;
                validate_media_location_syntax(location)?;
            }
            Command::ClearAssetLocation { asset_id } => validate_entity_id(asset_id)?,
            Command::DeleteEntity { entity_id } => validate_entity_id(entity_id)?,
        }
    }
    let canonical = canonical_json(&batch.commands)?;
    if canonical.len() > MAX_JOURNAL_JSON_BYTES {
        return Err(CoreError::LimitExceeded);
    }
    Ok(())
}

fn validate_transaction_id(id: &str) -> Result<()> {
    if id.is_empty()
        || id.len() > 64
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._:-".contains(&byte))
    {
        return Err(CoreError::InvalidCommand("invalid transaction ID".into()));
    }
    Ok(())
}

fn validate_entity_id(id: &EntityId) -> Result<()> {
    if id.0.is_empty()
        || id.0.chars().count() > 128
        || id.0.len() > 512
        || id.0.chars().any(char::is_control)
        || id.0.contains('\0')
    {
        return Err(CoreError::InvalidCommand("invalid entity ID".into()));
    }
    Ok(())
}

fn validate_text(value: &str, max_chars: usize, max_bytes: usize) -> Result<()> {
    if value.is_empty()
        || value.chars().count() > max_chars
        || value.len() > max_bytes
        || value.chars().any(char::is_control)
    {
        return Err(CoreError::InvalidCommand("invalid text value".into()));
    }
    Ok(())
}

fn validate_clip_times(start: i64, source_in: i64, source_out: i64) -> Result<()> {
    if start < 0
        || source_in < 0
        || source_out <= source_in
        || start > MAX_TICKS
        || source_out > MAX_TICKS
        || start
            .checked_add(source_out - source_in)
            .is_none_or(|end| end > MAX_TICKS)
    {
        return Err(CoreError::InvalidTime);
    }
    Ticks::new(start).map_err(|_| CoreError::InvalidTime)?;
    Ok(())
}

fn check_revision(connection: &Connection, expected: i64) -> Result<()> {
    let actual: i64 = connection.query_row(
        "SELECT revision FROM project WHERE singleton_id=1",
        [],
        |row| row.get(0),
    )?;
    if actual != expected {
        Err(CoreError::RevisionConflict { expected, actual })
    } else {
        Ok(())
    }
}

fn apply_commands(
    connection: &Connection,
    project_path: &Path,
    commands: &[Command],
) -> Result<BTreeMap<String, Option<EntityRecord>>> {
    let mut before = BTreeMap::new();
    for command in commands {
        if let Some(id) = command_entity_id(command) {
            remember_before(connection, &mut before, id)?;
        }
        match command {
            Command::CreateTrackAuto { name } => {
                let id = allocate_entity_id(connection)?;
                remember_before(connection, &mut before, &id)?;
                insert_named_entity(
                    connection,
                    &EntityDraft {
                        id,
                        name: name.clone(),
                    },
                    EntityKind::Track,
                )?;
            }
            Command::CreateAssetAuto { name } => {
                let id = allocate_entity_id(connection)?;
                remember_before(connection, &mut before, &id)?;
                insert_named_entity(
                    connection,
                    &EntityDraft {
                        id,
                        name: name.clone(),
                    },
                    EntityKind::Asset,
                )?;
            }
            Command::CreateClipAuto {
                track_id,
                asset_id,
                start_ticks,
                source_in_ticks,
                source_out_ticks,
            } => {
                let id = allocate_entity_id(connection)?;
                remember_before(connection, &mut before, &id)?;
                insert_clip(
                    connection,
                    &id,
                    track_id,
                    Some(asset_id),
                    *start_ticks,
                    *source_in_ticks,
                    *source_out_ticks,
                )?;
            }
            Command::CreateClipFromAsset {
                id,
                track_id,
                asset_id,
                start_ticks,
                source_in_ticks,
                source_out_ticks,
            } => insert_clip(
                connection,
                id,
                track_id,
                Some(asset_id),
                *start_ticks,
                *source_in_ticks,
                *source_out_ticks,
            )?,
            Command::CreateTrack { track } => {
                insert_named_entity(connection, track, EntityKind::Track)?
            }
            Command::CreateAsset { asset } => {
                insert_named_entity(connection, asset, EntityKind::Asset)?
            }
            Command::RenameTrack { track_id, name } => {
                let mut entity = require_entity(connection, track_id, "track")?;
                let mut data = parse_strict_json(&entity.data_json)?;
                data.as_object_mut()
                    .ok_or(CoreError::CorruptProject)?
                    .insert("name".into(), serde_json::Value::String(name.clone()));
                entity.data_json = canonical_json(&data)?;
                update_entity(connection, &entity)?;
            }
            Command::CreateClip {
                id,
                track_id,
                start_ticks,
                source_in_ticks,
                source_out_ticks,
            } => insert_clip(
                connection,
                id,
                track_id,
                None,
                *start_ticks,
                *source_in_ticks,
                *source_out_ticks,
            )?,
            Command::MoveClip {
                clip_id,
                track_id,
                start_ticks,
            } => {
                require_entity(connection, track_id, "track")?;
                let mut entity = require_entity(connection, clip_id, "clip")?;
                let mut data = parse_strict_json(&entity.data_json)?;
                let object = data.as_object_mut().ok_or(CoreError::CorruptProject)?;
                let source_in = object
                    .get("source_in_ticks")
                    .and_then(serde_json::Value::as_i64)
                    .ok_or(CoreError::CorruptProject)?;
                let source_out = object
                    .get("source_out_ticks")
                    .and_then(serde_json::Value::as_i64)
                    .ok_or(CoreError::CorruptProject)?;
                validate_clip_times(*start_ticks, source_in, source_out)?;
                object.insert(
                    "track_id".into(),
                    serde_json::Value::String(track_id.0.clone()),
                );
                object.insert("start_ticks".into(), serde_json::Value::from(*start_ticks));
                entity.parent_id = Some(track_id.0.clone());
                entity.data_json = canonical_json(&data)?;
                update_entity(connection, &entity)?;
            }
            Command::TrimClip {
                clip_id,
                source_in_ticks,
                source_out_ticks,
            } => {
                let mut entity = require_entity(connection, clip_id, "clip")?;
                let mut data = parse_strict_json(&entity.data_json)?;
                let object = data.as_object_mut().ok_or(CoreError::CorruptProject)?;
                let start = object
                    .get("start_ticks")
                    .and_then(serde_json::Value::as_i64)
                    .ok_or(CoreError::CorruptProject)?;
                validate_clip_times(start, *source_in_ticks, *source_out_ticks)?;
                object.insert(
                    "source_in_ticks".into(),
                    serde_json::Value::from(*source_in_ticks),
                );
                object.insert(
                    "source_out_ticks".into(),
                    serde_json::Value::from(*source_out_ticks),
                );
                entity.data_json = canonical_json(&data)?;
                update_entity(connection, &entity)?;
            }
            Command::SplitClip {
                clip_id,
                split_at_ticks,
            } => {
                let mut entity = require_entity(connection, clip_id, "clip")?;
                let mut data = parse_strict_json(&entity.data_json)?;
                let object = data.as_object_mut().ok_or(CoreError::CorruptProject)?;
                let start = object
                    .get("start_ticks")
                    .and_then(serde_json::Value::as_i64)
                    .ok_or(CoreError::CorruptProject)?;
                let source_in = object
                    .get("source_in_ticks")
                    .and_then(serde_json::Value::as_i64)
                    .ok_or(CoreError::CorruptProject)?;
                let source_out = object
                    .get("source_out_ticks")
                    .and_then(serde_json::Value::as_i64)
                    .ok_or(CoreError::CorruptProject)?;
                let duration = source_out
                    .checked_sub(source_in)
                    .ok_or(CoreError::InvalidTime)?;
                let timeline_end = start.checked_add(duration).ok_or(CoreError::InvalidTime)?;
                if *split_at_ticks <= start || *split_at_ticks >= timeline_end {
                    return Err(CoreError::InvalidTime);
                }
                let source_offset = split_at_ticks
                    .checked_sub(start)
                    .ok_or(CoreError::InvalidTime)?;
                let source_split = source_in
                    .checked_add(source_offset)
                    .ok_or(CoreError::InvalidTime)?;
                if source_split <= source_in || source_split >= source_out {
                    return Err(CoreError::InvalidTime);
                }

                object.insert(
                    "source_out_ticks".into(),
                    serde_json::Value::from(source_split),
                );
                entity.data_json = canonical_json(&data)?;
                update_entity(connection, &entity)?;

                let track_id = EntityId(entity.parent_id.clone().ok_or(CoreError::CorruptProject)?);
                let asset_id = entity.source_asset_id.clone().map(EntityId);
                let second_clip_id = allocate_entity_id(connection)?;
                remember_before(connection, &mut before, &second_clip_id)?;
                insert_clip(
                    connection,
                    &second_clip_id,
                    &track_id,
                    asset_id.as_ref(),
                    *split_at_ticks,
                    source_split,
                    source_out,
                )?;
            }
            Command::SetAssetLocation { asset_id, location } => {
                let mut entity = require_entity(connection, asset_id, "asset")?;
                validate_media_location_file(project_path, location)?;
                let mut data = parse_strict_json(&entity.data_json)?;
                data.as_object_mut()
                    .ok_or(CoreError::CorruptProject)?
                    .insert("media_location".into(), serde_json::to_value(location)?);
                entity.data_json = canonical_json(&data)?;
                update_entity(connection, &entity)?;
            }
            Command::ClearAssetLocation { asset_id } => {
                let mut entity = require_entity(connection, asset_id, "asset")?;
                let mut data = parse_strict_json(&entity.data_json)?;
                data.as_object_mut()
                    .ok_or(CoreError::CorruptProject)?
                    .remove("media_location");
                entity.data_json = canonical_json(&data)?;
                update_entity(connection, &entity)?;
            }
            Command::DeleteEntity { entity_id } => {
                if load_entity(connection, &entity_id.0)?.is_none() {
                    return Err(CoreError::EntityNotFound(entity_id.0.clone()));
                }
                connection.execute("DELETE FROM entities WHERE entity_id=?1", [&entity_id.0])?;
            }
        }
    }
    Ok(before)
}

fn remember_before(
    connection: &Connection,
    before: &mut BTreeMap<String, Option<EntityRecord>>,
    id: &EntityId,
) -> Result<()> {
    before
        .entry(id.0.clone())
        .or_insert(load_entity(connection, &id.0)?);
    Ok(())
}

fn allocate_entity_id(connection: &Connection) -> Result<EntityId> {
    loop {
        let next_id: i64 = connection.query_row(
            "SELECT next_id FROM project WHERE singleton_id=1",
            [],
            |row| row.get(0),
        )?;
        let following = next_id.checked_add(1).ok_or(CoreError::LimitExceeded)?;
        let candidate = format!("e{next_id}");
        connection.execute(
            "UPDATE project SET next_id=?1 WHERE singleton_id=1",
            [following],
        )?;
        let exists: bool = connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM entities WHERE entity_id=?1)",
            [&candidate],
            |row| row.get(0),
        )?;
        if !exists {
            return Ok(EntityId(candidate));
        }
    }
}

fn insert_clip(
    connection: &Connection,
    id: &EntityId,
    track_id: &EntityId,
    asset_id: Option<&EntityId>,
    start_ticks: i64,
    source_in_ticks: i64,
    source_out_ticks: i64,
) -> Result<()> {
    require_entity(connection, track_id, "track")?;
    if let Some(asset_id) = asset_id {
        require_entity(connection, asset_id, "asset")?;
    }
    let mut data = serde_json::json!({
        "id": id.0,
        "kind": "clip",
        "track_id": track_id.0,
        "start_ticks": start_ticks,
        "source_in_ticks": source_in_ticks,
        "source_out_ticks": source_out_ticks
    });
    if let Some(asset_id) = asset_id {
        data.as_object_mut()
            .ok_or(CoreError::CorruptProject)?
            .insert(
                "source_asset_id".into(),
                serde_json::Value::String(asset_id.0.clone()),
            );
    }
    insert_record(
        connection,
        &EntityRecord {
            entity_id: id.0.clone(),
            kind: "clip".into(),
            parent_id: Some(track_id.0.clone()),
            parent_kind: Some("track".into()),
            source_asset_id: asset_id.map(|asset| asset.0.clone()),
            data_json: canonical_json(&data)?,
        },
    )
}

fn command_entity_id(command: &Command) -> Option<&EntityId> {
    match command {
        Command::CreateTrackAuto { .. }
        | Command::CreateAssetAuto { .. }
        | Command::CreateClipAuto { .. } => None,
        Command::CreateTrack { track } => Some(&track.id),
        Command::RenameTrack { track_id, .. } => Some(track_id),
        Command::CreateAsset { asset } => Some(&asset.id),
        Command::CreateClip { id, .. } | Command::CreateClipFromAsset { id, .. } => Some(id),
        Command::MoveClip { clip_id, .. }
        | Command::TrimClip { clip_id, .. }
        | Command::SplitClip { clip_id, .. } => Some(clip_id),
        Command::SetAssetLocation { asset_id, .. } | Command::ClearAssetLocation { asset_id } => {
            Some(asset_id)
        }
        Command::DeleteEntity { entity_id } => Some(entity_id),
    }
}

fn insert_named_entity(
    connection: &Connection,
    draft: &EntityDraft,
    kind: EntityKind,
) -> Result<()> {
    let data = serde_json::json!({"id": draft.id.0, "kind": kind.as_str(), "name": draft.name});
    insert_record(
        connection,
        &EntityRecord {
            entity_id: draft.id.0.clone(),
            kind: kind.as_str().into(),
            parent_id: None,
            parent_kind: None,
            source_asset_id: None,
            data_json: canonical_json(&data)?,
        },
    )
}

fn insert_record(connection: &Connection, entity: &EntityRecord) -> Result<()> {
    if entity.data_json.len() > MAX_ENTITY_JSON_BYTES {
        return Err(CoreError::LimitExceeded);
    }
    connection.execute(
        "INSERT INTO entities (entity_id, kind, parent_id, parent_kind, data_json, source_asset_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![entity.entity_id, entity.kind, entity.parent_id, entity.parent_kind, entity.data_json, entity.source_asset_id],
    )?;
    Ok(())
}

fn update_entity(connection: &Connection, entity: &EntityRecord) -> Result<()> {
    if entity.data_json.len() > MAX_ENTITY_JSON_BYTES {
        return Err(CoreError::LimitExceeded);
    }
    connection.execute(
        "UPDATE entities SET kind=?2, parent_id=?3, parent_kind=?4, data_json=?5, source_asset_id=?6 WHERE entity_id=?1",
        params![entity.entity_id, entity.kind, entity.parent_id, entity.parent_kind, entity.data_json, entity.source_asset_id],
    )?;
    Ok(())
}

fn load_entity(connection: &Connection, id: &str) -> Result<Option<EntityRecord>> {
    Ok(connection
        .query_row(
            "SELECT entity_id, kind, parent_id, parent_kind, data_json, source_asset_id FROM entities WHERE entity_id=?1",
            [id],
            |row| {
                Ok(EntityRecord {
                    entity_id: row.get(0)?,
                    kind: row.get(1)?,
                    parent_id: row.get(2)?,
                    parent_kind: row.get(3)?,
                    data_json: row.get(4)?,
                    source_asset_id: row.get(5)?,
                })
            },
        )
        .optional()?)
}

fn entity_snapshot(record: EntityRecord) -> Result<EntitySnapshot> {
    let kind = match record.kind.as_str() {
        "asset" => EntityKind::Asset,
        "track" => EntityKind::Track,
        "clip" => EntityKind::Clip,
        _ => return Err(CoreError::CorruptProject),
    };
    Ok(EntitySnapshot {
        id: EntityId(record.entity_id),
        kind,
        parent_id: record.parent_id.map(EntityId),
        source_asset_id: record.source_asset_id.map(EntityId),
        data_json: record.data_json,
    })
}

fn require_entity(connection: &Connection, id: &EntityId, kind: &str) -> Result<EntityRecord> {
    let entity =
        load_entity(connection, &id.0)?.ok_or_else(|| CoreError::EntityNotFound(id.0.clone()))?;
    if !kind.is_empty() && entity.kind != kind {
        return Err(CoreError::InvalidCommand(format!("expected {kind} entity")));
    }
    Ok(entity)
}

fn fold_changes(
    connection: &Connection,
    before: BTreeMap<String, Option<EntityRecord>>,
) -> Result<Vec<Change>> {
    let mut changes = Vec::new();
    for (entity_id, before) in before {
        let after = load_entity(connection, &entity_id)?;
        if before != after {
            changes.push(Change {
                entity_id,
                before,
                after,
            });
        }
    }
    Ok(changes)
}

fn apply_history_changes(connection: &Connection, changes: &[Change], undo: bool) -> Result<()> {
    for change in changes {
        let expected = if undo { &change.after } else { &change.before };
        let current = load_entity(connection, &change.entity_id)?;
        if &current != expected {
            return Err(CoreError::HistoryConflict);
        }
    }

    // Remove children before parents so clip -> track and clip -> asset foreign keys
    // remain valid even when a single undo removes an entire edit batch.
    let mut removals: Vec<&Change> = changes
        .iter()
        .filter(|change| {
            let desired = if undo { &change.before } else { &change.after };
            desired.is_none()
        })
        .collect();
    removals.sort_by_key(|change| {
        let current = if undo {
            change.after.as_ref()
        } else {
            change.before.as_ref()
        };
        match current.map(|entity| entity.kind.as_str()) {
            Some("clip") => 0,
            Some(_) => 1,
            None => 2,
        }
    });
    for change in removals {
        connection.execute(
            "DELETE FROM entities WHERE entity_id=?1",
            [&change.entity_id],
        )?;
    }

    // Restore parent entities before clips that reference them.
    let mut restorations: Vec<&Change> = changes
        .iter()
        .filter(|change| {
            let desired = if undo { &change.before } else { &change.after };
            desired.is_some()
        })
        .collect();
    restorations.sort_by_key(|change| {
        let desired = if undo { &change.before } else { &change.after };
        match desired.as_ref().map(|entity| entity.kind.as_str()) {
            Some("clip") => 1,
            Some(_) => 0,
            None => 2,
        }
    });
    for change in restorations {
        let desired = if undo { &change.before } else { &change.after };
        if let Some(entity) = desired {
            if load_entity(connection, &change.entity_id)?.is_some() {
                update_entity(connection, entity)?;
            } else {
                insert_record(connection, entity)?;
            }
        }
    }
    Ok(())
}

fn validate_media_location_syntax(location: &MediaLocation) -> Result<()> {
    match location.kind {
        MediaLocationKind::ProjectRelative => {
            crate::media_path::normalize_project_relative(&location.path)?;
        }
        MediaLocationKind::ExternalAbsolute => {
            let parsed = crate::media_path::parse_external_absolute(&location.path)?;
            let host_flavor = if cfg!(windows) {
                crate::media_path::PathFlavor::Windows
            } else {
                crate::media_path::PathFlavor::Posix
            };
            match parsed {
                crate::media_path::ParsedMediaPath::ExternalAbsolute { flavor, .. }
                    if flavor == host_flavor => {}
                _ => {
                    return Err(CoreError::InvalidCommand(
                        "external media path belongs to a different platform".into(),
                    ));
                }
            }
        }
    }
    Ok(())
}

fn resolve_media_location(project_path: &Path, location: &MediaLocation) -> Result<()> {
    validate_media_location_syntax(location)?;
    match location.kind {
        MediaLocationKind::ProjectRelative => {
            let root = project_path.parent().unwrap_or_else(|| Path::new("."));
            let safe_root = crate::safe_fs::SafeProjectMediaRoot::open(root)?;
            let _file = safe_root.open_read(&location.path).map_err(|error| {
                if error.kind() == ErrorKind::NotFound {
                    CoreError::Io(error)
                } else {
                    CoreError::InvalidCommand(
                        "project media path is inaccessible or escapes the project root".into(),
                    )
                }
            })?;
        }
        MediaLocationKind::ExternalAbsolute => {
            let _file = crate::safe_fs::open_external_read(&location.path)?;
        }
    }
    Ok(())
}

fn validate_media_location_file(project_path: &Path, location: &MediaLocation) -> Result<()> {
    resolve_media_location(project_path, location).map(|_| ())
}

fn inspect_media_location(project_path: &Path, location: &MediaLocation) -> MediaAvailability {
    if validate_media_location_syntax(location).is_err() {
        return MediaAvailability::Inaccessible;
    }
    match resolve_media_location(project_path, location) {
        Ok(_) => MediaAvailability::Online,
        Err(CoreError::Io(error)) if error.kind() == ErrorKind::NotFound => {
            MediaAvailability::Missing
        }
        Err(_) => MediaAvailability::Inaccessible,
    }
}

fn validate_snapshot(path: &Path) -> Result<()> {
    let connection = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    let application_id: i64 =
        connection.query_row("PRAGMA application_id", [], |row| row.get(0))?;
    if application_id != APPLICATION_ID {
        return Err(CoreError::WrongApplicationId);
    }
    let version: i64 = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if version != SCHEMA_VERSION {
        return Err(CoreError::UnsupportedSchemaVersion(version));
    }
    verify_schema(&connection)?;
    let quick_check: String = connection.query_row("PRAGMA quick_check", [], |row| row.get(0))?;
    if quick_check != "ok" || foreign_key_violations(&connection)? {
        return Err(CoreError::CorruptProject);
    }
    let _ = read_project_info(&connection)?;
    Ok(())
}

fn now_ms() -> Result<i64> {
    let duration = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| CoreError::InvalidCommand("system clock predates Unix epoch".into()))?;
    i64::try_from(duration.as_millis()).map_err(|_| CoreError::LimitExceeded)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_project_config() -> ProjectConfig {
        ProjectConfig {
            fps_num: 24,
            fps_den: 1,
            sample_rate: 48_000,
        }
    }

    fn assert_no_temp_files(directory: &Path, suffix: &str) {
        let leftovers = fs::read_dir(directory)
            .unwrap()
            .filter_map(std::result::Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().contains(suffix))
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        assert!(
            leftovers.is_empty(),
            "unexpected temporary files: {leftovers:?}"
        );
    }

    #[test]
    fn backup_failure_injection_cleans_temporary_files_and_preserves_source() {
        for stage in [
            BackupRestoreStage::Snapshot,
            BackupRestoreStage::Validation,
            BackupRestoreStage::Sync,
            BackupRestoreStage::Publish,
        ] {
            let directory = tempfile::tempdir().unwrap();
            let source_path = directory.path().join("source.avs");
            let destination = directory.path().join("injected-backup.avs");
            let source =
                Store::create(&source_path, "Injected backup", test_project_config()).unwrap();
            let before = source.info().unwrap();

            let result = source.backup_to_with_hook(&destination, |current| {
                if current == stage {
                    Err(CoreError::InvalidCommand("injected backup failure".into()))
                } else {
                    Ok(())
                }
            });

            assert!(result.is_err(), "stage {stage:?} should fail");
            assert!(!destination.exists(), "stage {stage:?} published a backup");
            assert_eq!(source.info().unwrap(), before);
            assert_no_temp_files(directory.path(), ".backup.tmp");
            source.close().unwrap();
        }
    }

    #[test]
    fn restore_failure_injection_cleans_temporary_files_and_preserves_backup() {
        for stage in [
            BackupRestoreStage::Copy,
            BackupRestoreStage::Validation,
            BackupRestoreStage::OpenValidation,
            BackupRestoreStage::Sync,
            BackupRestoreStage::Publish,
        ] {
            let directory = tempfile::tempdir().unwrap();
            let source_path = directory.path().join("source.avs");
            let backup_path = directory.path().join("source-backup.avs");
            let destination = directory.path().join("injected-restore.avs");
            let source =
                Store::create(&source_path, "Injected restore", test_project_config()).unwrap();
            source.backup_to(&backup_path).unwrap();
            source.close().unwrap();
            let backup_before = fs::read(&backup_path).unwrap();

            let result = Store::restore_from_with_hook(&backup_path, &destination, |current| {
                if current == stage {
                    Err(CoreError::InvalidCommand("injected restore failure".into()))
                } else {
                    Ok(())
                }
            });

            assert!(result.is_err(), "stage {stage:?} should fail");
            assert!(!destination.exists(), "stage {stage:?} published a restore");
            assert_eq!(fs::read(&backup_path).unwrap(), backup_before);
            assert_no_temp_files(directory.path(), ".restore.tmp");
            assert_no_temp_files(directory.path(), ".restore.tmp.lock");
        }
    }

    #[cfg(unix)]
    #[test]
    fn backup_restore_report_published_file_when_directory_sync_fails() {
        let directory = tempfile::tempdir().unwrap();
        let source_path = directory.path().join("source.avs");
        let backup_path = directory.path().join("published-backup.avs");
        let restored_path = directory.path().join("published-restore.avs");
        let source = Store::create(
            &source_path,
            "Published but not durable",
            test_project_config(),
        )
        .unwrap();

        let expected_backup_path = fs::canonicalize(directory.path())
            .unwrap()
            .join("published-backup.avs");
        let backup_result = source.backup_to_with_hook(&backup_path, |stage| {
            if stage == BackupRestoreStage::DirectorySync {
                Err(CoreError::InvalidCommand(
                    "injected directory sync failure".into(),
                ))
            } else {
                Ok(())
            }
        });
        assert!(
            matches!(
                backup_result,
                Err(CoreError::PublishedButNotDurable { ref path, .. })
                    if path == &expected_backup_path
            ),
            "unexpected backup result: {backup_result:?}"
        );
        assert!(backup_path.is_file());
        let backup_store = Store::open(&backup_path).unwrap();
        backup_store.close().unwrap();
        assert_no_temp_files(directory.path(), ".backup.tmp");

        let expected_restored_path = fs::canonicalize(directory.path())
            .unwrap()
            .join("published-restore.avs");
        let restore_result = Store::restore_from_with_hook(&backup_path, &restored_path, |stage| {
            if stage == BackupRestoreStage::DirectorySync {
                Err(CoreError::InvalidCommand(
                    "injected directory sync failure".into(),
                ))
            } else {
                Ok(())
            }
        });
        assert!(
            matches!(
                restore_result,
                Err(CoreError::PublishedButNotDurable { ref path, .. })
                    if path == &expected_restored_path
            ),
            "unexpected restore result: {restore_result:?}"
        );
        assert!(restored_path.is_file());
        let restored_store = Store::open(&restored_path).unwrap();
        restored_store.close().unwrap();
        assert_no_temp_files(directory.path(), ".restore.tmp");
        assert_no_temp_files(directory.path(), ".restore.tmp.lock");
        source.close().unwrap();
    }

    #[test]
    fn backup_and_restore_publication_never_clobber_racing_destinations() {
        let directory = tempfile::tempdir().unwrap();
        let source_path = directory.path().join("source.avs");
        let backup_path = directory.path().join("backup.avs");
        let backup_race_bytes = b"racing backup destination".to_vec();
        let source = Store::create(&source_path, "No-clobber race", test_project_config()).unwrap();

        let backup_result = source.backup_to_with_hook(&backup_path, |stage| {
            if stage == BackupRestoreStage::Publish {
                fs::write(&backup_path, &backup_race_bytes)?;
            }
            Ok(())
        });
        assert!(backup_result.is_err());
        assert_eq!(fs::read(&backup_path).unwrap(), backup_race_bytes);
        assert_no_temp_files(directory.path(), ".backup.tmp");

        fs::remove_file(&backup_path).unwrap();
        source.backup_to(&backup_path).unwrap();
        source.close().unwrap();

        let restore_path = directory.path().join("restored-race.avs");
        let restore_race_bytes = b"racing restore destination".to_vec();
        let backup_before = fs::read(&backup_path).unwrap();
        let restore_result = Store::restore_from_with_hook(&backup_path, &restore_path, |stage| {
            if stage == BackupRestoreStage::Publish {
                fs::write(&restore_path, &restore_race_bytes)?;
            }
            Ok(())
        });
        assert!(restore_result.is_err());
        assert_eq!(fs::read(&restore_path).unwrap(), restore_race_bytes);
        assert_eq!(fs::read(&backup_path).unwrap(), backup_before);
        assert_no_temp_files(directory.path(), ".restore.tmp");
        assert_no_temp_files(directory.path(), ".restore.tmp.lock");
    }

    #[test]
    fn media_locator_validation_uses_portable_path_rules() {
        let relative = MediaLocation {
            kind: MediaLocationKind::ProjectRelative,
            path: "Media\\Camera\\clip.mov".into(),
        };
        assert!(validate_media_location_syntax(&relative).is_ok());

        for invalid in [
            "../clip.mov",
            "Media/../../clip.mov",
            "Media/NUL.txt",
            "Media/file:stream",
        ] {
            let location = MediaLocation {
                kind: MediaLocationKind::ProjectRelative,
                path: invalid.into(),
            };
            assert!(
                validate_media_location_syntax(&location).is_err(),
                "accepted unsafe project-relative path {invalid:?}"
            );
        }

        let windows_absolute = MediaLocation {
            kind: MediaLocationKind::ExternalAbsolute,
            path: "C:\\Media\\clip.mov".into(),
        };
        let posix_absolute = MediaLocation {
            kind: MediaLocationKind::ExternalAbsolute,
            path: "/mnt/media/clip.mov".into(),
        };
        if cfg!(windows) {
            assert!(validate_media_location_syntax(&windows_absolute).is_ok());
            assert!(validate_media_location_syntax(&posix_absolute).is_err());
        } else {
            assert!(validate_media_location_syntax(&posix_absolute).is_ok());
            assert!(validate_media_location_syntax(&windows_absolute).is_err());
        }
    }

    #[test]
    fn external_absolute_media_accepts_a_regular_file_outside_the_project() {
        let project = tempfile::tempdir().unwrap();
        let external = tempfile::tempdir().unwrap();
        let media_path = external.path().join("camera-original.mov");
        std::fs::write(&media_path, b"video").unwrap();

        let location = MediaLocation {
            kind: MediaLocationKind::ExternalAbsolute,
            path: media_path.to_string_lossy().into_owned(),
        };

        assert!(resolve_media_location(&project.path().join("project.avs"), &location).is_ok());
    }

    #[test]
    fn external_absolute_media_rejects_directories() {
        let project = tempfile::tempdir().unwrap();
        let external = tempfile::tempdir().unwrap();
        let location = MediaLocation {
            kind: MediaLocationKind::ExternalAbsolute,
            path: external.path().to_string_lossy().into_owned(),
        };

        assert!(resolve_media_location(&project.path().join("project.avs"), &location).is_err());
    }

    #[test]
    fn sqlite_autocommit_state_identifies_ambiguous_commit_outcomes() {
        let connection = Connection::open_in_memory().unwrap();
        configure_connection(&connection).unwrap();
        assert!(commit_error_requires_reconciliation(&connection));
        connection.execute_batch("BEGIN IMMEDIATE").unwrap();
        assert!(!commit_error_requires_reconciliation(&connection));
        connection.execute_batch("ROLLBACK").unwrap();

        let error = CoreError::TransactionOutcomeUnknown("txn-reconcile-1".into());
        assert!(error.to_string().contains("txn-reconcile-1"));
        assert!(error.to_string().contains("retry the identical request"));
    }

    #[test]
    fn every_configured_connection_enables_required_pragmas_and_replace_guards() {
        let connection = Connection::open_in_memory().unwrap();
        configure_connection(&connection).unwrap();
        let foreign_keys: i64 = connection
            .query_row("PRAGMA foreign_keys", [], |row| row.get(0))
            .unwrap();
        let recursive_triggers: i64 = connection
            .query_row("PRAGMA recursive_triggers", [], |row| row.get(0))
            .unwrap();
        let trusted_schema: i64 = connection
            .query_row("PRAGMA trusted_schema", [], |row| row.get(0))
            .unwrap();
        assert_eq!(
            (foreign_keys, recursive_triggers, trusted_schema),
            (1, 1, 0)
        );
        connection.execute_batch(MIGRATION).unwrap();
        connection
            .execute(
                "INSERT INTO project VALUES (1, ?1, 'test', 141120000, 50803200000000, 24, 1, 48000, 0, 1, 0, 1)",
                ["a".repeat(32)],
            )
            .unwrap();
        assert!(connection
            .execute(
                "INSERT OR REPLACE INTO project VALUES (1, ?1, 'replaced', 141120000, 50803200000000, 24, 1, 48000, 0, 1, 0, 1)",
                ["b".repeat(32)],
            )
            .is_err());
        assert_eq!(
            connection
                .query_row("SELECT name FROM project", [], |row| row
                    .get::<_, String>(0))
                .unwrap(),
            "test"
        );
    }

    #[test]
    fn backup_and_restore_real_filesystem_parent_errors_leave_no_partial_outputs() {
        let directory = tempfile::tempdir().unwrap();
        let source_path = directory.path().join("source.avs");
        let backup_path = directory.path().join("source-backup.avs");
        let blocked_parent = directory.path().join("not-a-directory");
        fs::write(&blocked_parent, b"regular file, not a directory").unwrap();

        let source =
            Store::create(&source_path, "Filesystem failure", test_project_config()).unwrap();
        let source_before = source.info().unwrap();
        let source_bytes_before = fs::read(&source_path).unwrap();
        let backup_error = source.backup_to(blocked_parent.join("backup.avs"));
        assert!(backup_error.is_err());
        assert_eq!(source.info().unwrap(), source_before);
        assert_eq!(fs::read(&source_path).unwrap(), source_bytes_before);
        assert_no_temp_files(directory.path(), ".backup.tmp");

        source.backup_to(&backup_path).unwrap();
        source.close().unwrap();
        let backup_before = fs::read(&backup_path).unwrap();
        let restore_error = Store::restore_from(&backup_path, blocked_parent.join("restore.avs"));
        assert!(restore_error.is_err());
        assert_eq!(fs::read(&backup_path).unwrap(), backup_before);
        assert_no_temp_files(directory.path(), ".restore.tmp");
        assert_no_temp_files(directory.path(), ".restore.tmp.lock");
    }
}
