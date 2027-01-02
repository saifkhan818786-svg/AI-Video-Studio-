use avs_core::{
    Command, CommandBatch, CommandOrigin, CoreError, EntityDraft, EntityId, EntityKind,
    MediaAvailability, MediaLocation, MediaLocationKind, ProjectConfig, Store,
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
fn asset_media_location_is_relinkable_undoable_and_reports_missing_files() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("media-project.avs");
    let first_media = temp.path().join("first.mp4");
    let second_media = temp.path().join("second.mp4");
    std::fs::write(&first_media, b"first media").unwrap();
    std::fs::write(&second_media, b"second media").unwrap();

    let mut store = Store::create(&path, "Media paths", config()).unwrap();
    store
        .execute(&batch(
            "media-asset",
            0,
            vec![Command::CreateAssetAuto {
                name: "Camera original".into(),
            }],
        ))
        .unwrap();
    let asset_id = EntityId("e1".into());

    let first_location = MediaLocation {
        kind: MediaLocationKind::ProjectRelative,
        path: "first.mp4".into(),
    };
    let set_first = batch(
        "media-set-first",
        1,
        vec![Command::SetAssetLocation {
            asset_id: asset_id.clone(),
            location: first_location.clone(),
        }],
    );
    store.execute(&set_first).unwrap();
    assert_eq!(
        store.media_availability(&asset_id).unwrap(),
        MediaAvailability::Online
    );
    assert!(store.execute(&set_first).unwrap().replayed);

    let second_location = MediaLocation {
        kind: MediaLocationKind::ProjectRelative,
        path: "second.mp4".into(),
    };
    store
        .execute(&batch(
            "media-relink",
            2,
            vec![Command::SetAssetLocation {
                asset_id: asset_id.clone(),
                location: second_location,
            }],
        ))
        .unwrap();
    assert_eq!(
        store.media_availability(&asset_id).unwrap(),
        MediaAvailability::Online
    );

    std::fs::remove_file(&second_media).unwrap();
    assert_eq!(
        store.media_availability(&asset_id).unwrap(),
        MediaAvailability::Missing
    );

    store
        .undo(3, 3, "media-undo-relink", CommandOrigin::Ui, "Undo relink")
        .unwrap();
    assert_eq!(
        store.media_availability(&asset_id).unwrap(),
        MediaAvailability::Online
    );
    store
        .undo(
            2,
            4,
            "media-undo-location",
            CommandOrigin::Ui,
            "Undo media location",
        )
        .unwrap();
    assert_eq!(
        store.media_availability(&asset_id).unwrap(),
        MediaAvailability::Unresolved
    );
    store
        .redo(
            2,
            5,
            "media-redo-location",
            CommandOrigin::Ui,
            "Redo media location",
        )
        .unwrap();
    assert_eq!(
        store.media_availability(&asset_id).unwrap(),
        MediaAvailability::Online
    );
    store.close().unwrap();
}

#[test]
fn project_relative_media_paths_reject_parent_traversal_without_revision_change() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("safe-project.avs");
    std::fs::write(temp.path().join("safe.mp4"), b"safe").unwrap();
    std::fs::write(
        temp.path().parent().unwrap().join("outside.mp4"),
        b"outside",
    )
    .unwrap();
    let mut store = Store::create(&path, "Safe paths", config()).unwrap();
    store
        .execute(&batch(
            "safe-asset",
            0,
            vec![Command::CreateAssetAuto {
                name: "Asset".into(),
            }],
        ))
        .unwrap();

    let result = store.execute(&batch(
        "unsafe-relative",
        1,
        vec![Command::SetAssetLocation {
            asset_id: EntityId("e1".into()),
            location: MediaLocation {
                kind: MediaLocationKind::ProjectRelative,
                path: "../outside.mp4".into(),
            },
        }],
    ));
    assert!(matches!(result, Err(CoreError::InvalidCommand(_))));
    assert_eq!(store.info().unwrap().revision, 1);
    assert_eq!(
        store.media_availability(&EntityId("e1".into())).unwrap(),
        MediaAvailability::Unresolved
    );
    store.close().unwrap();
}

#[cfg(unix)]
#[test]
fn project_relative_media_symlinks_cannot_escape_the_project_folder() {
    use std::os::unix::fs::symlink;

    let temp = tempdir().unwrap();
    let path = temp.path().join("symlink-project.avs");
    let outside = temp.path().parent().unwrap().join("outside-media.mp4");
    std::fs::write(&outside, b"outside").unwrap();
    symlink(&outside, temp.path().join("escape.mp4")).unwrap();

    let mut store = Store::create(&path, "Symlink safety", config()).unwrap();
    store
        .execute(&batch(
            "symlink-asset",
            0,
            vec![Command::CreateAssetAuto {
                name: "Asset".into(),
            }],
        ))
        .unwrap();
    let result = store.execute(&batch(
        "symlink-escape",
        1,
        vec![Command::SetAssetLocation {
            asset_id: EntityId("e1".into()),
            location: MediaLocation {
                kind: MediaLocationKind::ProjectRelative,
                path: "escape.mp4".into(),
            },
        }],
    ));
    assert!(matches!(result, Err(CoreError::InvalidCommand(_))));
    assert_eq!(store.info().unwrap().revision, 1);
    store.close().unwrap();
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
                asset_id: EntityId("e3".into()),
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
fn clip_source_asset_link_survives_history_and_blocks_orphaned_media() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("clip-source-asset.avs");
    let mut store = Store::create(&path, "Clip source asset", config()).unwrap();

    let create = batch(
        "source-asset-create",
        0,
        vec![
            Command::CreateTrackAuto {
                name: "Video".into(),
            },
            Command::CreateAssetAuto {
                name: "Original footage".into(),
            },
            Command::CreateClipAuto {
                track_id: EntityId("e1".into()),
                asset_id: EntityId("e2".into()),
                start_ticks: 0,
                source_in_ticks: 0,
                source_out_ticks: 141_120_000,
            },
        ],
    );
    let receipt = store.execute(&create).unwrap();
    assert_eq!(
        receipt.affected_entities,
        vec![
            EntityId("e1".into()),
            EntityId("e2".into()),
            EntityId("e3".into())
        ]
    );

    let source_asset: Option<String> = Connection::open(&path)
        .unwrap()
        .query_row(
            "SELECT source_asset_id FROM entities WHERE entity_id='e3'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(source_asset.as_deref(), Some("e2"));

    let delete_source = batch(
        "source-asset-delete",
        1,
        vec![Command::DeleteEntity {
            entity_id: EntityId("e2".into()),
        }],
    );
    assert!(matches!(
        store.execute(&delete_source),
        Err(CoreError::CorruptProject)
    ));
    assert_eq!(store.info().unwrap().revision, 1);

    store
        .undo(
            1,
            1,
            "source-asset-undo",
            CommandOrigin::Ui,
            "Undo clip and source asset",
        )
        .unwrap();
    let remaining: i64 = Connection::open(&path)
        .unwrap()
        .query_row("SELECT count(*) FROM entities", [], |row| row.get(0))
        .unwrap();
    assert_eq!(remaining, 0);

    store
        .redo(
            1,
            2,
            "source-asset-redo",
            CommandOrigin::Ui,
            "Redo clip and source asset",
        )
        .unwrap();
    let restored_source: Option<String> = Connection::open(&path)
        .unwrap()
        .query_row(
            "SELECT source_asset_id FROM entities WHERE entity_id='e3'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(restored_source.as_deref(), Some("e2"));

    let move_clip = batch(
        "source-asset-move",
        3,
        vec![Command::MoveClip {
            clip_id: EntityId("e3".into()),
            track_id: EntityId("e1".into()),
            start_ticks: 141_120_000,
        }],
    );
    store.execute(&move_clip).unwrap();
    let trim_clip = batch(
        "source-asset-trim",
        4,
        vec![Command::TrimClip {
            clip_id: EntityId("e3".into()),
            source_in_ticks: 10,
            source_out_ticks: 70_560_000,
        }],
    );
    store.execute(&trim_clip).unwrap();

    let moved_and_trimmed_source: Option<String> = Connection::open(&path)
        .unwrap()
        .query_row(
            "SELECT source_asset_id FROM entities WHERE entity_id='e3'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(moved_and_trimmed_source.as_deref(), Some("e2"));

    let explicit = batch(
        "source-asset-explicit-clip",
        5,
        vec![Command::CreateClipFromAsset {
            id: EntityId("clip-explicit".into()),
            track_id: EntityId("e1".into()),
            asset_id: EntityId("e2".into()),
            start_ticks: 0,
            source_in_ticks: 0,
            source_out_ticks: 141_120_000,
        }],
    );
    store.execute(&explicit).unwrap();
    let explicit_source: Option<String> = Connection::open(&path)
        .unwrap()
        .query_row(
            "SELECT source_asset_id FROM entities WHERE entity_id='clip-explicit'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(explicit_source.as_deref(), Some("e2"));
    store.close().unwrap();
}

#[test]
fn split_clip_preserves_source_mapping_and_supports_dry_run_undo_redo() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("split-clip.avs");
    let mut store = Store::create(&path, "Split clip", config()).unwrap();

    store
        .execute(&batch(
            "split-setup",
            0,
            vec![
                Command::CreateTrackAuto {
                    name: "Video".into(),
                },
                Command::CreateAssetAuto {
                    name: "Original footage".into(),
                },
                Command::CreateClipAuto {
                    track_id: EntityId("e1".into()),
                    asset_id: EntityId("e2".into()),
                    start_ticks: 100,
                    source_in_ticks: 20,
                    source_out_ticks: 620,
                },
            ],
        ))
        .unwrap();

    let split = batch(
        "split-clip",
        1,
        vec![Command::SplitClip {
            clip_id: EntityId("e3".into()),
            split_at_ticks: 350,
        }],
    );
    let preview = store.dry_run(&split).unwrap();
    assert_eq!(
        preview.affected_entities,
        vec![EntityId("e3".into()), EntityId("e4".into())]
    );
    assert_eq!(store.info().unwrap().next_id, 4);
    assert!(store.get_entity(&EntityId("e4".into())).unwrap().is_none());

    let receipt = store.execute(&split).unwrap();
    assert_eq!(receipt.revision, 2);
    assert_eq!(
        receipt.affected_entities,
        vec![EntityId("e3".into()), EntityId("e4".into())]
    );
    assert!(store.execute(&split).unwrap().replayed);
    assert_eq!(store.info().unwrap().next_id, 5);

    let first = store.get_entity(&EntityId("e3".into())).unwrap().unwrap();
    let first_data: serde_json::Value = serde_json::from_str(&first.data_json).unwrap();
    assert_eq!(first.parent_id, Some(EntityId("e1".into())));
    assert_eq!(first.source_asset_id, Some(EntityId("e2".into())));
    assert_eq!(first_data["start_ticks"], 100);
    assert_eq!(first_data["source_in_ticks"], 20);
    assert_eq!(first_data["source_out_ticks"], 270);

    let second = store.get_entity(&EntityId("e4".into())).unwrap().unwrap();
    let second_data: serde_json::Value = serde_json::from_str(&second.data_json).unwrap();
    assert_eq!(second.parent_id, Some(EntityId("e1".into())));
    assert_eq!(second.source_asset_id, Some(EntityId("e2".into())));
    assert_eq!(second_data["start_ticks"], 350);
    assert_eq!(second_data["source_in_ticks"], 270);
    assert_eq!(second_data["source_out_ticks"], 620);

    store
        .undo(2, 2, "split-undo", CommandOrigin::Ui, "Undo split")
        .unwrap();
    let restored = store.get_entity(&EntityId("e3".into())).unwrap().unwrap();
    let restored_data: serde_json::Value = serde_json::from_str(&restored.data_json).unwrap();
    assert_eq!(restored_data["source_out_ticks"], 620);
    assert!(store.get_entity(&EntityId("e4".into())).unwrap().is_none());
    assert_eq!(store.info().unwrap().next_id, 5);

    store
        .redo(2, 3, "split-redo", CommandOrigin::Ui, "Redo split")
        .unwrap();
    assert!(store.get_entity(&EntityId("e4".into())).unwrap().is_some());
    assert_eq!(store.info().unwrap().revision, 4);
    store.close().unwrap();
}

#[test]
fn split_clip_rejects_timeline_edges_and_outside_positions_without_changes() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("invalid-split-clip.avs");
    let mut store = Store::create(&path, "Invalid split", config()).unwrap();
    store
        .execute(&batch(
            "invalid-split-setup",
            0,
            vec![
                Command::CreateTrackAuto {
                    name: "Video".into(),
                },
                Command::CreateAssetAuto {
                    name: "Source".into(),
                },
                Command::CreateClipAuto {
                    track_id: EntityId("e1".into()),
                    asset_id: EntityId("e2".into()),
                    start_ticks: 100,
                    source_in_ticks: 20,
                    source_out_ticks: 620,
                },
            ],
        ))
        .unwrap();

    for (index, split_at_ticks) in [99, 100, 700, 701].into_iter().enumerate() {
        let result = store.execute(&batch(
            &format!("invalid-split-{index}"),
            1,
            vec![Command::SplitClip {
                clip_id: EntityId("e3".into()),
                split_at_ticks,
            }],
        ));
        assert!(matches!(result, Err(CoreError::InvalidTime)));
        assert_eq!(store.info().unwrap().revision, 1);
        assert_eq!(store.info().unwrap().next_id, 4);
        assert!(store.get_entity(&EntityId("e4".into())).unwrap().is_none());
    }
    store.close().unwrap();
}

#[test]
fn opening_a_v1_project_applies_the_clip_asset_schema_upgrade() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("legacy-v1.avs");
    let connection = Connection::open(&path).unwrap();
    connection
        .execute_batch(
            "PRAGMA foreign_keys=ON; PRAGMA recursive_triggers=ON; PRAGMA trusted_schema=OFF;",
        )
        .unwrap();
    connection
        .execute_batch(include_str!("../migrations/0001_init.sql"))
        .unwrap();
    connection
        .execute(
            "INSERT INTO project (singleton_id, project_id, name, ticks_per_second, max_duration_ticks, fps_num, fps_den, sample_rate, revision, next_id, created_unix_ms, clean_shutdown) VALUES (1, ?1, 'Legacy V1', 141120000, 50803200000000, 30000, 1001, 48000, 0, 1, 0, 1)",
            ["d".repeat(32)],
        )
        .unwrap();
    connection.close().unwrap();

    let store = Store::open(&path).unwrap();
    let upgraded = Connection::open(&path).unwrap();
    let version: i64 = upgraded
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, 2);
    let has_source_asset: i64 = upgraded
        .query_row(
            "SELECT count(*) FROM pragma_table_info('entities') WHERE name='source_asset_id'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(has_source_asset, 1);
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
fn no_op_batches_rollback_metadata_and_leave_transaction_ids_available() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("no-op-project.avs");
    let mut store = Store::create(&path, "No-op integrity", config()).unwrap();

    // The batch creates e1 and then deletes it. Its entity snapshot is unchanged,
    // so the entire transaction, including next_id, must roll back.
    let net_zero = batch(
        "noop-reusable",
        0,
        vec![
            Command::CreateTrackAuto {
                name: "Transient".into(),
            },
            Command::DeleteEntity {
                entity_id: EntityId("e1".into()),
            },
        ],
    );
    assert!(matches!(
        store.execute(&net_zero),
        Err(CoreError::NothingChanged)
    ));
    assert_eq!(store.info().unwrap().revision, 0);
    assert_eq!(store.info().unwrap().next_id, 1);

    let connection = Connection::open(&path).unwrap();
    assert_eq!(
        connection
            .query_row("SELECT count(*) FROM journal", [], |row| row
                .get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert_eq!(
        connection
            .query_row("SELECT count(*) FROM entities", [], |row| row
                .get::<_, i64>(0))
            .unwrap(),
        0
    );
    drop(connection);

    let dry_run = batch(
        "noop-preview",
        0,
        vec![
            Command::CreateTrackAuto {
                name: "Preview only".into(),
            },
            Command::DeleteEntity {
                entity_id: EntityId("e1".into()),
            },
        ],
    );
    assert!(matches!(
        store.dry_run(&dry_run),
        Err(CoreError::NothingChanged)
    ));
    assert_eq!(store.info().unwrap().revision, 0);
    assert_eq!(store.info().unwrap().next_id, 1);

    // A failed no-op must not reserve its transaction ID or consume the allocator.
    let committed = store
        .execute(&batch(
            "noop-reusable",
            0,
            vec![Command::CreateTrackAuto {
                name: "Persistent".into(),
            }],
        ))
        .unwrap();
    assert_eq!(committed.revision, 1);
    assert_eq!(committed.affected_entities, vec![EntityId("e1".into())]);
    assert_eq!(
        store
            .get_entity(&EntityId("e1".into()))
            .unwrap()
            .unwrap()
            .id,
        EntityId("e1".into())
    );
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
fn writer_lock_child_process_probe() {
    let Some(path) = std::env::var_os("AVS_LOCK_PROBE_PATH") else {
        return;
    };
    let path = std::path::PathBuf::from(path);
    match std::env::var("AVS_LOCK_PROBE_MODE").as_deref() {
        Ok("locked") => {
            let result = Store::open(&path);
            assert!(
                matches!(result, Err(CoreError::ProjectInUse)),
                "expected ProjectInUse, got: {:?}",
                result.err()
            );
        }
        Ok("unlocked") => {
            Store::open(&path).unwrap().close().unwrap();
        }
        _ => panic!("invalid writer-lock probe mode"),
    }
}

#[test]
fn writer_lock_is_exclusive_and_stale_lock_files_do_not_block_reopen() {
    use std::process::Command as ProcessCommand;

    let temp = tempdir().unwrap();
    let path = temp.path().join("locked.avs");
    let active = Store::create(&path, "Locked", config()).unwrap();
    let run_probe = |mode: &str| {
        let status = ProcessCommand::new(std::env::current_exe().unwrap())
            .arg("--exact")
            .arg("writer_lock_child_process_probe")
            .arg("--nocapture")
            .env("AVS_LOCK_PROBE_PATH", &path)
            .env("AVS_LOCK_PROBE_MODE", mode)
            .status()
            .unwrap();
        assert!(status.success(), "writer-lock child probe failed: {mode}");
    };

    // LockFileEx and flock have process-level semantics that differ from
    // opening a second handle in the same process. Verify exclusivity from
    // a separate process on every supported operating system.
    run_probe("locked");
    active.close().unwrap();
    run_probe("unlocked");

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

#[test]
fn read_only_entity_queries_return_stable_timeline_and_media_relationships() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("entity-read-api.avs");
    let mut store = Store::create(&path, "Entity Read API", config()).unwrap();
    let create = batch(
        "entity-read-create",
        0,
        vec![
            Command::CreateTrackAuto {
                name: "Video 1".into(),
            },
            Command::CreateAssetAuto {
                name: "Camera original".into(),
            },
            Command::CreateClipAuto {
                track_id: EntityId("e1".into()),
                asset_id: EntityId("e2".into()),
                start_ticks: 141_120_000,
                source_in_ticks: 0,
                source_out_ticks: 282_240_000,
            },
        ],
    );
    store.execute(&create).unwrap();
    let revision_before_reads = store.info().unwrap().revision;

    let all = store.list_entities(None).unwrap();
    assert_eq!(
        all.iter().map(|entity| entity.kind).collect::<Vec<_>>(),
        vec![EntityKind::Track, EntityKind::Clip, EntityKind::Asset]
    );
    assert_eq!(
        all.iter()
            .map(|entity| entity.id.0.as_str())
            .collect::<Vec<_>>(),
        vec!["e1", "e3", "e2"]
    );

    let clips = store.list_entities(Some(EntityKind::Clip)).unwrap();
    assert_eq!(clips.len(), 1);
    assert_eq!(clips[0].parent_id.as_ref().unwrap().0, "e1");
    assert_eq!(clips[0].source_asset_id.as_ref().unwrap().0, "e2");
    assert!(clips[0].data_json.contains("\"source_asset_id\":\"e2\""));

    let asset = store.get_entity(&EntityId("e2".into())).unwrap().unwrap();
    assert_eq!(asset.kind, EntityKind::Asset);
    assert_eq!(asset.source_asset_id, None);
    assert!(store
        .get_entity(&EntityId("missing".into()))
        .unwrap()
        .is_none());
    assert_eq!(store.info().unwrap().revision, revision_before_reads);
    store.close().unwrap();
}

#[test]
fn backup_restore_preserves_project_identity_entities_and_undo_history() {
    let temp = tempdir().unwrap();
    let source_path = temp.path().join("source.avs");
    let backup_path = temp.path().join("source-backup.avs");
    let restored_path = temp.path().join("restored.avs");

    let mut source = Store::create(&source_path, "Backup source", config()).unwrap();
    source
        .execute(&batch(
            "backup-create-track",
            0,
            vec![Command::CreateTrackAuto {
                name: "Video".into(),
            }],
        ))
        .unwrap();
    let source_info = source.info().unwrap();
    let source_entities = source.list_entities(None).unwrap();

    let backup = source.backup_to(&backup_path).unwrap();
    assert_eq!(backup.path, std::fs::canonicalize(&backup_path).unwrap());
    assert_eq!(backup.project_id, source_info.project_id);
    assert_eq!(backup.captured_revision, source_info.revision);
    assert_eq!(backup.schema_version, 2);
    assert_eq!(
        backup.byte_length,
        std::fs::metadata(&backup_path).unwrap().len()
    );

    let restored = Store::restore_from(&backup.path, &restored_path).unwrap();
    assert_eq!(restored, std::fs::canonicalize(&restored_path).unwrap());
    let restore_sidecars = std::fs::read_dir(temp.path())
        .unwrap()
        .filter_map(std::result::Result::ok)
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            name.ends_with(".restore.tmp") || name.ends_with(".restore.tmp.lock")
        })
        .count();
    assert_eq!(
        restore_sidecars, 0,
        "restore temporary files and lock sidecars must be cleaned"
    );

    let mut restored_store = Store::open(&restored).unwrap();
    let restored_info = restored_store.info().unwrap();
    assert_eq!(restored_info.project_id, source_info.project_id);
    assert_eq!(restored_info.revision, source_info.revision);
    assert_eq!(restored_store.list_entities(None).unwrap(), source_entities);

    // Successful undo proves the journal and undo state survived the snapshot.
    restored_store
        .undo(
            1,
            1,
            "restore-undo-check",
            CommandOrigin::Ui,
            "Verify restored history",
        )
        .unwrap();
    assert!(restored_store.list_entities(None).unwrap().is_empty());
    restored_store.close().unwrap();

    let existing_bytes = std::fs::read(&restored_path).unwrap();
    let backup_bytes = std::fs::read(&backup.path).unwrap();
    let existing = Store::restore_from(&backup.path, &restored_path);
    assert!(matches!(existing, Err(CoreError::InvalidCommand(_))));
    assert_eq!(std::fs::read(&restored_path).unwrap(), existing_bytes);
    assert_eq!(std::fs::read(&backup.path).unwrap(), backup_bytes);
    source.close().unwrap();
}

#[test]
fn backup_restore_rejects_parent_path_aliases_without_changing_files() {
    let temp = tempdir().unwrap();
    let nested = temp.path().join("nested");
    std::fs::create_dir(&nested).unwrap();
    let source_path = temp.path().join("source.avs");
    let backup_path = temp.path().join("backup.avs");

    let source = Store::create(&source_path, "Path alias checks", config()).unwrap();
    let source_before = std::fs::read(&source_path).unwrap();
    let source_alias = nested.join("..").join("source.avs");
    assert!(source.backup_to(&source_alias).is_err());
    assert_eq!(std::fs::read(&source_path).unwrap(), source_before);

    source.backup_to(&backup_path).unwrap();
    let backup_before = std::fs::read(&backup_path).unwrap();
    let backup_alias = nested.join("..").join("backup.avs");
    assert!(Store::restore_from(&backup_path, &backup_alias).is_err());
    assert_eq!(std::fs::read(&backup_path).unwrap(), backup_before);
    source.close().unwrap();
}

#[cfg(unix)]
#[test]
fn backup_restore_resolves_symlinked_destination_parents_before_no_clobber_checks() {
    use std::os::unix::fs::symlink;

    let temp = tempdir().unwrap();
    let real_parent = temp.path().join("real");
    let alias_parent = temp.path().join("alias");
    std::fs::create_dir(&real_parent).unwrap();
    symlink(&real_parent, &alias_parent).unwrap();

    let source_path = real_parent.join("source.avs");
    let backup_path = real_parent.join("backup.avs");
    let source = Store::create(&source_path, "Symlink parent checks", config()).unwrap();
    let source_before = std::fs::read(&source_path).unwrap();

    assert!(source.backup_to(alias_parent.join("source.avs")).is_err());
    assert_eq!(std::fs::read(&source_path).unwrap(), source_before);

    source.backup_to(&backup_path).unwrap();
    let backup_before = std::fs::read(&backup_path).unwrap();
    assert!(Store::restore_from(&backup_path, alias_parent.join("backup.avs")).is_err());
    assert_eq!(std::fs::read(&backup_path).unwrap(), backup_before);
    source.close().unwrap();
}

#[test]
fn backup_restore_rejects_corrupt_and_invalid_sources_without_publishing() {
    let temp = tempdir().unwrap();
    let source_path = temp.path().join("source.avs");
    let backup_path = temp.path().join("valid-backup.avs");
    let corrupt_path = temp.path().join("corrupt-backup.avs");
    let restored_path = temp.path().join("must-not-exist.avs");

    let source = Store::create(&source_path, "Restore validation", config()).unwrap();
    source.backup_to(&backup_path).unwrap();
    source.close().unwrap();

    let backup_before = std::fs::read(&backup_path).unwrap();
    assert!(Store::restore_from(temp.path().join("missing.avs"), &restored_path).is_err());
    assert!(Store::restore_from(temp.path().join("wrong-extension.txt"), &restored_path).is_err());

    std::fs::write(&corrupt_path, b"not a SQLite project").unwrap();
    assert!(Store::restore_from(&corrupt_path, &restored_path).is_err());
    assert!(!restored_path.exists());

    let invalid_destination = temp.path().join("restored.txt");
    assert!(Store::restore_from(&backup_path, &invalid_destination).is_err());
    assert!(!invalid_destination.exists());

    // Failed restore attempts must not modify the known-good backup.
    assert_eq!(std::fs::read(&backup_path).unwrap(), backup_before);
    let restore_temps = std::fs::read_dir(temp.path())
        .unwrap()
        .filter_map(std::result::Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .ends_with(".restore.tmp")
        })
        .count();
    assert_eq!(restore_temps, 0);
}

#[test]
fn backup_restore_rejects_wrong_application_id_without_publishing() {
    let temp = tempdir().unwrap();
    let source_path = temp.path().join("source.avs");
    let invalid_backup_path = temp.path().join("wrong-app.avs");
    let destination = temp.path().join("restored.avs");

    Store::create(&source_path, "Restore app id", config())
        .unwrap()
        .close()
        .unwrap();
    std::fs::copy(&source_path, &invalid_backup_path).unwrap();
    Connection::open(&invalid_backup_path)
        .unwrap()
        .execute_batch("PRAGMA application_id=7")
        .unwrap();

    assert!(matches!(
        Store::restore_from(&invalid_backup_path, &destination),
        Err(CoreError::WrongApplicationId)
    ));
    assert!(!destination.exists());
    let restore_temps = std::fs::read_dir(temp.path())
        .unwrap()
        .filter_map(std::result::Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .ends_with(".restore.tmp")
        })
        .count();
    assert_eq!(restore_temps, 0);
}


#[test]
fn store_opens_project_relative_and_external_media_as_retained_handles() {
    use std::io::Read;

    let temp = tempdir().unwrap();
    let project_path = temp.path().join("retained-media.avs");
    let project_media = temp.path().join("project-media.mov");
    let external_dir = temp.path().join("external");
    std::fs::create_dir(&external_dir).unwrap();
    let external_media = external_dir.join("external-media.mov");
    std::fs::write(&project_media, b"project video").unwrap();
    std::fs::write(&external_media, b"external video").unwrap();

    let mut store = Store::create(&project_path, "Retained media handles", config()).unwrap();
    store
        .execute(&batch(
            "retained-media-asset",
            0,
            vec![Command::CreateAssetAuto {
                name: "Source media".into(),
            }],
        ))
        .unwrap();
    let asset_id = EntityId("e1".into());

    store
        .execute(&batch(
            "retained-project-relative",
            1,
            vec![Command::SetAssetLocation {
                asset_id: asset_id.clone(),
                location: MediaLocation {
                    kind: MediaLocationKind::ProjectRelative,
                    path: "project-media.mov".into(),
                },
            }],
        ))
        .unwrap();
    let mut project_file = store.open_asset_media(&asset_id).unwrap();
    let mut project_bytes = Vec::new();
    project_file.read_to_end(&mut project_bytes).unwrap();
    assert_eq!(project_bytes, b"project video");

    store
        .execute(&batch(
            "retained-external-absolute",
            2,
            vec![Command::SetAssetLocation {
                asset_id: asset_id.clone(),
                location: MediaLocation {
                    kind: MediaLocationKind::ExternalAbsolute,
                    path: external_media.to_string_lossy().into_owned(),
                },
            }],
        ))
        .unwrap();
    let mut external_file = store.open_asset_media(&asset_id).unwrap();
    let mut external_bytes = Vec::new();
    external_file.read_to_end(&mut external_bytes).unwrap();
    assert_eq!(external_bytes, b"external video");
    store.close().unwrap();
}

#[cfg(unix)]
#[test]
fn external_media_locator_rejects_symlink_escape_from_selected_parent() {
    use std::os::unix::fs::symlink;

    let temp = tempdir().unwrap();
    let selected_dir = temp.path().join("selected");
    let outside_dir = temp.path().join("outside");
    std::fs::create_dir(&selected_dir).unwrap();
    std::fs::create_dir(&outside_dir).unwrap();
    std::fs::write(outside_dir.join("secret.mov"), b"outside").unwrap();
    symlink(
        outside_dir.join("secret.mov"),
        selected_dir.join("escape.mov"),
    )
    .unwrap();

    let project_path = temp.path().join("external-symlink.avs");
    let mut store = Store::create(&project_path, "External symlink containment", config()).unwrap();
    store
        .execute(&batch(
            "external-symlink-asset",
            0,
            vec![Command::CreateAssetAuto {
                name: "External source".into(),
            }],
        ))
        .unwrap();
    let result = store.execute(&batch(
        "external-symlink-reject",
        1,
        vec![Command::SetAssetLocation {
            asset_id: EntityId("e1".into()),
            location: MediaLocation {
                kind: MediaLocationKind::ExternalAbsolute,
                path: selected_dir
                    .join("escape.mov")
                    .to_string_lossy()
                    .into_owned(),
            },
        }],
    ));
    assert!(result.is_err());
    assert_eq!(store.info().unwrap().revision, 1);
    assert_eq!(
        store.media_availability(&EntityId("e1".into())).unwrap(),
        MediaAvailability::Inaccessible
    );
    store.close().unwrap();
}
