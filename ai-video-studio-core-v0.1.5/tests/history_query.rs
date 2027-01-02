use avs_core::{Command, CommandBatch, CommandOrigin, ProjectConfig, Store};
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
