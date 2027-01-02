use avs_core::{Command, CommandBatch, CommandOrigin, EntityKind, ProjectConfig, Store};
use tempfile::tempdir;

fn config() -> ProjectConfig {
    ProjectConfig {
        fps_num: 30_000,
        fps_den: 1_001,
        sample_rate: 48_000,
    }
}

fn edit(transaction_id: &str, expected_revision: i64, track_name: &str) -> CommandBatch {
    CommandBatch {
        transaction_id: transaction_id.to_owned(),
        expected_revision,
        origin: CommandOrigin::Ui,
        label: "Create track".to_owned(),
        commands: vec![Command::CreateTrackAuto {
            name: track_name.to_owned(),
        }],
    }
}

#[test]
fn history_queries_return_the_next_valid_undo_and_redo_targets() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("history.avs");
    let mut store = Store::create(&path, "History", config()).unwrap();

    assert_eq!(store.next_undo_revision().unwrap(), None);
    assert_eq!(store.next_redo_revision().unwrap(), None);

    store.execute(&edit("edit-1", 0, "Video 1")).unwrap();
    assert_eq!(store.next_undo_revision().unwrap(), Some(1));
    assert_eq!(store.next_redo_revision().unwrap(), None);

    store
        .undo(1, 1, "undo-1", CommandOrigin::Ui, "Undo create track")
        .unwrap();
    assert_eq!(store.next_undo_revision().unwrap(), None);
    assert_eq!(store.next_redo_revision().unwrap(), Some(1));

    store
        .redo(1, 2, "redo-1", CommandOrigin::Ui, "Redo create track")
        .unwrap();
    assert_eq!(store.next_undo_revision().unwrap(), Some(1));
    assert_eq!(store.next_redo_revision().unwrap(), None);
    assert_eq!(store.info().unwrap().revision, 3);
}

#[test]
fn a_new_edit_after_undo_discards_the_redo_target() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("history-branch.avs");
    let mut store = Store::create(&path, "History branch", config()).unwrap();

    store.execute(&edit("edit-1", 0, "Video 1")).unwrap();
    store
        .undo(1, 1, "undo-1", CommandOrigin::Ui, "Undo create track")
        .unwrap();
    assert_eq!(store.next_redo_revision().unwrap(), Some(1));

    store.execute(&edit("edit-2", 2, "Video 2")).unwrap();
    assert_eq!(store.next_undo_revision().unwrap(), Some(3));
    assert_eq!(store.next_redo_revision().unwrap(), None);
    assert_eq!(store.info().unwrap().revision, 3);
}

#[test]
fn deterministic_history_sequences_match_a_simple_undo_redo_model() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("history-model.avs");
    let mut store = Store::create(&path, "History model", config()).unwrap();

    // The model stores the original edit revision for each retained state.
    // cursor identifies the currently applied state.
    let mut edit_revisions = Vec::<i64>::new();
    let mut cursor = 0_usize;
    let mut expected_tracks = 0_usize;
    let mut random = 0x5eed_u64;

    for step in 0..300_u64 {
        random = random
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        let operation = (random >> 32) % 4;

        match operation {
            0 | 1 => {
                let revision = store.info().unwrap().revision;
                store
                    .execute(&CommandBatch {
                        transaction_id: format!("model-edit-{step}"),
                        expected_revision: revision,
                        origin: CommandOrigin::Ui,
                        label: "Modelled track creation".into(),
                        commands: vec![Command::CreateTrackAuto {
                            name: format!("Track {step}"),
                        }],
                    })
                    .unwrap();
                edit_revisions.truncate(cursor);
                edit_revisions.push(revision + 1);
                cursor += 1;
                expected_tracks += 1;
            }
            2 if cursor > 0 => {
                let target = edit_revisions[cursor - 1];
                let revision = store.info().unwrap().revision;
                store
                    .undo(
                        target,
                        revision,
                        &format!("model-undo-{step}"),
                        CommandOrigin::Ui,
                        "Modelled undo",
                    )
                    .unwrap();
                cursor -= 1;
                expected_tracks -= 1;
            }
            3 if cursor < edit_revisions.len() => {
                let target = edit_revisions[cursor];
                let revision = store.info().unwrap().revision;
                store
                    .redo(
                        target,
                        revision,
                        &format!("model-redo-{step}"),
                        CommandOrigin::Ui,
                        "Modelled redo",
                    )
                    .unwrap();
                cursor += 1;
                expected_tracks += 1;
            }
            _ => {}
        }

        assert_eq!(
            store.next_undo_revision().unwrap(),
            cursor.checked_sub(1).map(|index| edit_revisions[index]),
            "undo target mismatch after operation {step}"
        );
        assert_eq!(
            store.next_redo_revision().unwrap(),
            edit_revisions.get(cursor).copied(),
            "redo target mismatch after operation {step}"
        );
        assert_eq!(
            store.list_entities(Some(EntityKind::Track)).unwrap().len(),
            expected_tracks,
            "track count mismatch after operation {step}"
        );
    }

    store.close().unwrap();
}
