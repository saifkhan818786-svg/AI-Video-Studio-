use avs_core::{
    Command, CommandBatch, CommandOrigin, CoreError, EntityDraft, EntityId, ProjectConfig, Store,
};
use rusqlite::Connection;
use tempfile::tempdir;

fn config() -> ProjectConfig {
    ProjectConfig {
        fps_num: 30_000,
        fps_den: 1_001,
        sample_rate: 48_000,
    }
}

fn batch(tx: &str, expected_revision: i64, commands: Vec<Command>) -> CommandBatch {
    CommandBatch {
        transaction_id: tx.to_owned(),
        expected_revision,
        origin: CommandOrigin::Ui,
        label: "integration edit".to_owned(),
        commands,
    }
}

#[test]
fn rust_owned_entity_ids_are_transactional_monotonic_and_undo_safe() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("automatic-ids.avs");
    let mut store = Store::create(&path, "Automatic IDs", config()).unwrap();

    let preview = batch(
        "auto-preview",
        0,
        vec![Command::CreateTrackAuto {
            name: "Preview only".into(),
        }],
    );
    let preview_result = store.dry_run(&preview).unwrap();
    assert_eq!(
        preview_result.affected_entities,
        vec![EntityId("e1".into())]
    );
    assert_eq!(store.info().unwrap().next_id, 1);

    let first = batch(
        "auto-track-1",
        0,
        vec![Command::CreateTrackAuto {
            name: "Video".into(),
        }],
    );
    let first_receipt = store.execute(&first).unwrap();
    assert_eq!(first_receipt.affected_entities, vec![EntityId("e1".into())]);
    assert_eq!(store.info().unwrap().next_id, 2);
    let replay = store.execute(&first).unwrap();
    assert!(replay.replayed);
    assert_eq!(replay.affected_entities, vec![EntityId("e1".into())]);

    store
        .undo(1, 1, "auto-undo-1", CommandOrigin::Ui, "Undo auto ID")
        .unwrap();
    assert_eq!(store.info().unwrap().next_id, 2);

    let second = batch(
        "auto-track-2",
        2,
        vec![Command::CreateTrackAuto {
            name: "Video 2".into(),
        }],
    );
    let second_receipt = store.execute(&second).unwrap();
    assert_eq!(
        second_receipt.affected_entities,
        vec![EntityId("e2".into())]
    );

    let linked_entities = batch(
        "auto-asset-clip",
        3,
        vec![
            Command::CreateAssetAuto {
                name: "Source media".into(),
            },
            Command::CreateClipAuto {
                track_id: EntityId("e2".into()),
                start_ticks: 0,
                source_in_ticks: 0,
                source_out_ticks: 141_120_000,
            },
        ],
    );
    let linked_receipt = store.execute(&linked_entities).unwrap();
    assert_eq!(
        linked_receipt.affected_entities,
        vec![EntityId("e3".into()), EntityId("e4".into())]
    );
    assert_eq!(store.info().unwrap().next_id, 5);

    let ids: Vec<String> = {
        let connection = Connection::open(&path).unwrap();
        let mut statement = connection
            .prepare("SELECT entity_id FROM entities ORDER BY entity_id")
            .unwrap();
        statement
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<std::result::Result<_, _>>()
            .unwrap()
    };
    assert_eq!(ids, vec!["e2", "e3", "e4"]);
    store.close().unwrap();
}

#[test]
fn rust_owned_entity_ids_skip_collisions_with_legacy_ids() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("automatic-id-collision.avs");
    let mut store = Store::create(&path, "Automatic ID collision", config()).unwrap();
    let legacy = batch(
        "legacy-e1",
        0,
        vec![Command::CreateTrack {
            track: EntityDraft {
                id: EntityId("e1".into()),
                name: "Legacy".into(),
            },
        }],
    );
    store.execute(&legacy).unwrap();

    let automatic = batch(
        "automatic-after-legacy",
        1,
        vec![Command::CreateAssetAuto {
            name: "Media".into(),
        }],
    );
    let receipt = store.execute(&automatic).unwrap();
    assert_eq!(receipt.affected_entities, vec![EntityId("e2".into())]);
    assert_eq!(store.info().unwrap().next_id, 3);
    store.close().unwrap();
}

#[test]
fn create_open_edit_noop_idempotency_undo_and_redo() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("project.avs");
    let mut store = Store::create(&path, "Integration", config()).unwrap();

    let edit = batch(
        "create-1",
        0,
        vec![
            Command::CreateTrack {
                track: EntityDraft {
                    id: EntityId("track1".into()),
                    name: "Video".into(),
                },
            },
            Command::CreateClip {
                id: EntityId("clip1".into()),
                track_id: EntityId("track1".into()),
                start_ticks: 0,
                source_in_ticks: 0,
                source_out_ticks: 141_120_000,
            },
        ],
    );
    let receipt = store.execute(&edit).unwrap();
    assert_eq!(receipt.revision, 1);
    assert_eq!(store.info().unwrap().revision, 1);

    let retry = store.execute(&edit).unwrap();
    assert!(retry.replayed);
    assert_eq!(retry.revision, 1);
    let mut conflicting_retry = edit.clone();
    conflicting_retry.label.push('!');
    assert!(matches!(
        store.execute(&conflicting_retry),
        Err(CoreError::IdempotencyConflict)
    ));

    let no_op = batch(
        "noop-1",
        1,
        vec![Command::RenameTrack {
            track_id: EntityId("track1".into()),
            name: "Video".into(),
        }],
    );
    assert!(matches!(
        store.execute(&no_op),
        Err(CoreError::NothingChanged)
    ));
    assert_eq!(store.info().unwrap().revision, 1);

    let undo = store
        .undo(1, 1, "undo-1", CommandOrigin::Ui, "Undo")
        .unwrap();
    assert_eq!(undo.revision, 2);
    assert!(store.execute(&edit).unwrap().replayed);
    let entity_count: i64 = Connection::open(&path)
        .unwrap()
        .query_row("SELECT count(*) FROM entities", [], |row| row.get(0))
        .unwrap();
    assert_eq!(entity_count, 0);

    let redo = store
        .redo(1, 2, "redo-1", CommandOrigin::Ui, "Redo")
        .unwrap();
    assert_eq!(redo.revision, 3);
    let entity_count: i64 = Connection::open(&path)
        .unwrap()
        .query_row("SELECT count(*) FROM entities", [], |row| row.get(0))
        .unwrap();
    assert_eq!(entity_count, 2);
    store.close().unwrap();
}

#[test]
fn b2_deferred_foreign_key_dry_run_and_commit_verdicts_match() {
    let migration = include_str!("../migrations/0001_init.sql");
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch("PRAGMA foreign_keys=ON; PRAGMA recursive_triggers=ON;")
        .unwrap();
    db.execute_batch(migration).unwrap();
    db.execute(
        "INSERT INTO project VALUES (1, ?1, 'B2', 141120000, 50803200000000, 24, 1, 48000, 0, 1, 0, 1)",
        ["c".repeat(32)],
    )
    .unwrap();
    let before: i64 = db
        .query_row("SELECT revision FROM project", [], |row| row.get(0))
        .unwrap();

    db.execute_batch("BEGIN IMMEDIATE").unwrap();
    db.execute(
        "INSERT INTO entities VALUES ('orphan-preview','clip','missing-track','track','{\"id\":\"orphan-preview\",\"kind\":\"clip\",\"track_id\":\"missing-track\"}')",
        [],
    )
    .unwrap();
    let dry_violations = {
        let mut statement = db.prepare("PRAGMA foreign_key_check").unwrap();
        let mut rows = statement.query([]).unwrap();
        usize::from(rows.next().unwrap().is_some()) + usize::from(rows.next().unwrap().is_some())
    };
    db.execute_batch("ROLLBACK").unwrap();

    db.execute_batch("BEGIN IMMEDIATE").unwrap();
    db.execute(
        "INSERT INTO entities VALUES ('orphan-commit','clip','missing-track','track','{\"id\":\"orphan-commit\",\"kind\":\"clip\",\"track_id\":\"missing-track\"}')",
        [],
    )
    .unwrap();
    let commit_error = db.execute_batch("COMMIT").is_err();
    if !db.is_autocommit() {
        db.execute_batch("ROLLBACK").unwrap();
    }

    let after: i64 = db
        .query_row("SELECT revision FROM project", [], |row| row.get(0))
        .unwrap();
    let entities: i64 = db
        .query_row("SELECT count(*) FROM entities", [], |row| row.get(0))
        .unwrap();
    assert_eq!(dry_violations, 1);
    assert!(commit_error);
    assert_eq!(before, after);
    assert_eq!(entities, 0);
}

#[test]
fn dry_run_rolls_back_and_rejects_empty_batches() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("dry-run.avs");
    let mut store = Store::create(&path, "Dry run", config()).unwrap();
    let preview = store
        .dry_run(&batch(
            "preview-1",
            0,
            vec![Command::CreateTrack {
                track: EntityDraft {
                    id: EntityId("preview-track".into()),
                    name: "Preview".into(),
                },
            }],
        ))
        .unwrap();
    assert_eq!(preview.expected_revision, 0);
    assert!(matches!(
        store.execute(&batch("empty-1", 0, vec![])),
        Err(CoreError::EmptyBatch)
    ));
    assert_eq!(store.info().unwrap().revision, 0);
    let count: i64 = Connection::open(&path)
        .unwrap()
        .query_row("SELECT count(*) FROM entities", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 0);
    store.close().unwrap();
}

#[test]
fn schema_tampering_and_future_versions_are_rejected() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("tamper.avs");
    Store::create(&path, "Tamper", config())
        .unwrap()
        .close()
        .unwrap();
    let raw = Connection::open(&path).unwrap();
    raw.execute_batch("DROP TRIGGER journal_action_target_guard")
        .unwrap();
    drop(raw);
    assert!(matches!(Store::open(&path), Err(CoreError::SchemaMismatch)));

    let future = temp.path().join("future.avs");
    Store::create(&future, "Future", config())
        .unwrap()
        .close()
        .unwrap();
    Connection::open(&future)
        .unwrap()
        .execute_batch("PRAGMA user_version=999")
        .unwrap();
    assert!(matches!(
        Store::open(&future),
        Err(CoreError::UnsupportedSchemaVersion(999))
    ));

    let wrong_app = temp.path().join("wrong-app.avs");
    Store::create(&wrong_app, "Wrong app", config())
        .unwrap()
        .close()
        .unwrap();
    Connection::open(&wrong_app)
        .unwrap()
        .execute_batch("PRAGMA application_id=7")
        .unwrap();
    assert!(matches!(
        Store::open(&wrong_app),
        Err(CoreError::WrongApplicationId)
    ));
}

#[test]
fn project_creation_never_replaces_existing_destination() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("existing.avs");
    Store::create(&path, "Original", config())
        .unwrap()
        .close()
        .unwrap();
    assert!(Store::create(&path, "Overwrite", config()).is_err());
    let reopened = Store::open(&path).unwrap();
    assert_eq!(reopened.info().unwrap().name, "Original");
}

#[test]
fn writer_lock_is_exclusive_and_stale_lock_files_do_not_block_reopen() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("locked.avs");
    let active = Store::create(&path, "Locked", config()).unwrap();
    assert!(matches!(Store::open(&path), Err(CoreError::ProjectInUse)));
    active.close().unwrap();
    let reopened = Store::open(&path).unwrap();
    assert_eq!(reopened.info().unwrap().name, "Locked");
    reopened.close().unwrap();
}

#[test]
fn entity_control_characters_are_rejected_before_sql() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("invalid-id.avs");
    let mut store = Store::create(&path, "Invalid ID", config()).unwrap();
    let invalid = batch(
        "invalid-id-1",
        0,
        vec![Command::CreateTrack {
            track: EntityDraft {
                id: EntityId("track\u{0085}bad".into()),
                name: "Video".into(),
            },
        }],
    );
    assert!(matches!(
        store.execute(&invalid),
        Err(CoreError::InvalidCommand(_))
    ));
    assert_eq!(store.info().unwrap().revision, 0);
    store.close().unwrap();
}
