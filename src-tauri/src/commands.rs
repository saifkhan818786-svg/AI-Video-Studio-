use avs_core::time::{frames_to_ticks, ticks_to_frame_floor, FrameRate, Ticks};
use avs_core::{
    Command, CommandBatch, CommandOrigin, CommandReceipt, EntityDraft, EntityId, EntityKind,
    EntitySnapshot, MediaAvailability, MediaLocation, MediaLocationKind, ProjectConfig, Store,
};
use serde::Serialize;
use serde_json::Value;
use std::{
    path::Path,
    sync::{Mutex, MutexGuard},
};
use tauri::State;
use uuid::Uuid;

#[derive(Default)]
pub struct AppState {
    project: Mutex<Option<Store>>,
}

impl AppState {
    pub fn close_on_exit(&self) {
        if let Ok(mut guard) = self.project.lock() {
            if let Some(store) = guard.take() {
                let _ = store.close();
            }
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectInfoDto {
    project_id: String,
    name: String,
    revision: i64,
    next_id: i64,
    clean_shutdown: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectConfigDto {
    fps_num: u32,
    fps_den: u32,
    sample_rate: u32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EntityDto {
    id: String,
    kind: String,
    parent_id: Option<String>,
    source_asset_id: Option<String>,
    data: Value,
    name: Option<String>,
    start_frame: Option<i64>,
    source_in_frame: Option<i64>,
    source_out_frame: Option<i64>,
    media_status: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSnapshotDto {
    info: ProjectInfoDto,
    config: ProjectConfigDto,
    entities: Vec<EntityDto>,
    undo_target: Option<i64>,
    redo_target: Option<i64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandReceiptDto {
    transaction_id: String,
    revision: i64,
    affected_entities: Vec<String>,
    replayed: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupReceiptDto {
    path: String,
    project_id: String,
    captured_revision: i64,
    schema_version: i64,
    byte_length: u64,
}

fn project_lock<'a>(
    state: &'a State<'_, AppState>,
) -> Result<MutexGuard<'a, Option<Store>>, String> {
    state
        .project
        .lock()
        .map_err(|_| "project state lock is poisoned".to_owned())
}

fn require_store(guard: &mut Option<Store>) -> Result<&mut Store, String> {
    guard
        .as_mut()
        .ok_or_else(|| "No project is open".to_owned())
}

fn snapshot(store: &Store) -> Result<ProjectSnapshotDto, String> {
    let info = store.info().map_err(|e| e.to_string())?;
    let config = store.config().map_err(|e| e.to_string())?;
    let rate = FrameRate::new(config.fps_num, config.fps_den).map_err(|e| e.to_string())?;
    let entities = store
        .list_entities(None)
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|entity| entity_dto(store, entity, rate))
        .collect::<Result<Vec<_>, _>>()?;

    Ok(ProjectSnapshotDto {
        info: ProjectInfoDto {
            project_id: info.project_id,
            name: info.name,
            revision: info.revision,
            next_id: info.next_id,
            clean_shutdown: info.clean_shutdown,
        },
        config: ProjectConfigDto {
            fps_num: config.fps_num,
            fps_den: config.fps_den,
            sample_rate: config.sample_rate,
        },
        entities,
        undo_target: store.next_undo_revision().map_err(|e| e.to_string())?,
        redo_target: store.next_redo_revision().map_err(|e| e.to_string())?,
    })
}

fn entity_dto(store: &Store, entity: EntitySnapshot, rate: FrameRate) -> Result<EntityDto, String> {
    let data: Value = serde_json::from_str(&entity.data_json).map_err(|e| e.to_string())?;
    let read_frame = |key: &str| -> Result<Option<i64>, String> {
        match data.get(key).and_then(Value::as_i64) {
            Some(ticks) => {
                let ticks = Ticks::new(ticks).map_err(|e| e.to_string())?;
                Ok(Some(ticks_to_frame_floor(ticks, rate)))
            }
            None => Ok(None),
        }
    };
    let media_status = if entity.kind == EntityKind::Asset {
        Some(
            match store
                .media_availability(&entity.id)
                .map_err(|e| e.to_string())?
            {
                MediaAvailability::Online => "online",
                MediaAvailability::Missing => "missing",
                MediaAvailability::Inaccessible => "inaccessible",
                MediaAvailability::Unresolved => "unresolved",
            }
            .to_owned(),
        )
    } else {
        None
    };

    Ok(EntityDto {
        id: entity.id.0,
        kind: match entity.kind {
            EntityKind::Asset => "asset",
            EntityKind::Track => "track",
            EntityKind::Clip => "clip",
        }
        .to_owned(),
        parent_id: entity.parent_id.map(|id| id.0),
        source_asset_id: entity.source_asset_id.map(|id| id.0),
        name: data.get("name").and_then(Value::as_str).map(str::to_owned),
        start_frame: read_frame("start_ticks")?,
        source_in_frame: read_frame("source_in_ticks")?,
        source_out_frame: read_frame("source_out_ticks")?,
        data,
        media_status,
    })
}

fn receipt_dto(receipt: CommandReceipt) -> CommandReceiptDto {
    CommandReceiptDto {
        transaction_id: receipt.transaction_id,
        revision: receipt.revision,
        affected_entities: receipt
            .affected_entities
            .into_iter()
            .map(|id| id.0)
            .collect(),
        replayed: receipt.replayed,
    }
}

fn execute(
    store: &mut Store,
    label: &str,
    commands: Vec<Command>,
) -> Result<CommandReceiptDto, String> {
    let info = store.info().map_err(|e| e.to_string())?;
    let batch = CommandBatch {
        transaction_id: Uuid::new_v4().to_string(),
        expected_revision: info.revision,
        origin: CommandOrigin::Ui,
        label: label.to_owned(),
        commands,
    };
    store
        .execute(&batch)
        .map(receipt_dto)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn create_project(
    state: State<'_, AppState>,
    path: String,
    name: String,
    fps_num: u32,
    fps_den: u32,
    sample_rate: u32,
) -> Result<ProjectSnapshotDto, String> {
    let mut guard = project_lock(&state)?;
    if guard.is_some() {
        return Err("Close the current project before creating another".into());
    }
    let store = Store::create(
        Path::new(&path),
        &name,
        ProjectConfig {
            fps_num,
            fps_den,
            sample_rate,
        },
    )
    .map_err(|e| e.to_string())?;
    *guard = Some(store);
    snapshot(guard.as_ref().expect("project was just created"))
}

#[tauri::command]
pub fn open_project(
    state: State<'_, AppState>,
    path: String,
) -> Result<ProjectSnapshotDto, String> {
    let mut guard = project_lock(&state)?;
    if guard.is_some() {
        return Err("Close the current project before opening another".into());
    }
    *guard = Some(Store::open(Path::new(&path)).map_err(|e| e.to_string())?);
    snapshot(guard.as_ref().expect("project was just opened"))
}

#[tauri::command]
pub fn close_project(state: State<'_, AppState>) -> Result<(), String> {
    let mut guard = project_lock(&state)?;
    if let Some(store) = guard.take() {
        store.close().map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub fn project_snapshot(state: State<'_, AppState>) -> Result<ProjectSnapshotDto, String> {
    let mut guard = project_lock(&state)?;
    snapshot(require_store(&mut guard)?)
}

#[tauri::command]
pub fn save_project(state: State<'_, AppState>) -> Result<ProjectInfoDto, String> {
    let mut guard = project_lock(&state)?;
    let store = require_store(&mut guard)?;
    store.save().map_err(|e| e.to_string())?;
    let info = store.info().map_err(|e| e.to_string())?;
    Ok(ProjectInfoDto {
        project_id: info.project_id,
        name: info.name,
        revision: info.revision,
        next_id: info.next_id,
        clean_shutdown: info.clean_shutdown,
    })
}

#[tauri::command]
pub fn create_track(state: State<'_, AppState>, name: String) -> Result<CommandReceiptDto, String> {
    let mut guard = project_lock(&state)?;
    execute(
        require_store(&mut guard)?,
        "Create track",
        vec![Command::CreateTrackAuto { name }],
    )
}

#[tauri::command]
pub fn rename_track(
    state: State<'_, AppState>,
    track_id: String,
    name: String,
) -> Result<CommandReceiptDto, String> {
    let mut guard = project_lock(&state)?;
    execute(
        require_store(&mut guard)?,
        "Rename track",
        vec![Command::RenameTrack {
            track_id: EntityId(track_id),
            name,
        }],
    )
}

#[tauri::command]
pub fn import_media(state: State<'_, AppState>, path: String) -> Result<CommandReceiptDto, String> {
    let name = Path::new(&path)
        .file_name()
        .and_then(|value| value.to_str())
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| "Selected media file has no valid filename".to_owned())?
        .to_owned();
    let id = EntityId(Uuid::new_v4().simple().to_string());
    let asset = EntityDraft {
        id: id.clone(),
        name,
    };
    let location = MediaLocation {
        kind: MediaLocationKind::ExternalAbsolute,
        path,
    };
    let mut guard = project_lock(&state)?;
    execute(
        require_store(&mut guard)?,
        "Import media",
        vec![
            Command::CreateAsset { asset },
            Command::SetAssetLocation {
                asset_id: id,
                location,
            },
        ],
    )
}

#[tauri::command]
pub fn relink_media(
    state: State<'_, AppState>,
    asset_id: String,
    path: String,
) -> Result<CommandReceiptDto, String> {
    let mut guard = project_lock(&state)?;
    execute(
        require_store(&mut guard)?,
        "Relink media",
        vec![Command::SetAssetLocation {
            asset_id: EntityId(asset_id),
            location: MediaLocation {
                kind: MediaLocationKind::ExternalAbsolute,
                path,
            },
        }],
    )
}

#[tauri::command]
pub fn create_clip(
    state: State<'_, AppState>,
    track_id: String,
    asset_id: String,
    start_frame: i64,
    source_in_frame: i64,
    source_out_frame: i64,
) -> Result<CommandReceiptDto, String> {
    let mut guard = project_lock(&state)?;
    let store = require_store(&mut guard)?;
    let config = store.config().map_err(|e| e.to_string())?;
    let rate = FrameRate::new(config.fps_num, config.fps_den).map_err(|e| e.to_string())?;
    let command = Command::CreateClipAuto {
        track_id: EntityId(track_id),
        asset_id: EntityId(asset_id),
        start_ticks: frames_to_ticks(start_frame, rate)
            .map_err(|e| e.to_string())?
            .get(),
        source_in_ticks: frames_to_ticks(source_in_frame, rate)
            .map_err(|e| e.to_string())?
            .get(),
        source_out_ticks: frames_to_ticks(source_out_frame, rate)
            .map_err(|e| e.to_string())?
            .get(),
    };
    execute(store, "Add clip to timeline", vec![command])
}

#[tauri::command]
pub fn move_clip(
    state: State<'_, AppState>,
    clip_id: String,
    track_id: String,
    start_frame: i64,
) -> Result<CommandReceiptDto, String> {
    let mut guard = project_lock(&state)?;
    let store = require_store(&mut guard)?;
    let config = store.config().map_err(|e| e.to_string())?;
    let rate = FrameRate::new(config.fps_num, config.fps_den).map_err(|e| e.to_string())?;
    let command = Command::MoveClip {
        clip_id: EntityId(clip_id),
        track_id: EntityId(track_id),
        start_ticks: frames_to_ticks(start_frame, rate)
            .map_err(|e| e.to_string())?
            .get(),
    };
    execute(store, "Move clip", vec![command])
}

#[tauri::command]
pub fn trim_clip(
    state: State<'_, AppState>,
    clip_id: String,
    source_in_frame: i64,
    source_out_frame: i64,
) -> Result<CommandReceiptDto, String> {
    let mut guard = project_lock(&state)?;
    let store = require_store(&mut guard)?;
    let config = store.config().map_err(|e| e.to_string())?;
    let rate = FrameRate::new(config.fps_num, config.fps_den).map_err(|e| e.to_string())?;
    let command = Command::TrimClip {
        clip_id: EntityId(clip_id),
        source_in_ticks: frames_to_ticks(source_in_frame, rate)
            .map_err(|e| e.to_string())?
            .get(),
        source_out_ticks: frames_to_ticks(source_out_frame, rate)
            .map_err(|e| e.to_string())?
            .get(),
    };
    execute(store, "Trim clip", vec![command])
}

#[tauri::command]
pub fn split_clip(
    state: State<'_, AppState>,
    clip_id: String,
    split_at_frame: i64,
) -> Result<CommandReceiptDto, String> {
    let mut guard = project_lock(&state)?;
    let store = require_store(&mut guard)?;
    let config = store.config().map_err(|e| e.to_string())?;
    let rate = FrameRate::new(config.fps_num, config.fps_den).map_err(|e| e.to_string())?;
    let command = Command::SplitClip {
        clip_id: EntityId(clip_id),
        split_at_ticks: frames_to_ticks(split_at_frame, rate)
            .map_err(|e| e.to_string())?
            .get(),
    };
    execute(store, "Split clip", vec![command])
}

#[tauri::command]
pub fn delete_entity(
    state: State<'_, AppState>,
    entity_id: String,
) -> Result<CommandReceiptDto, String> {
    let mut guard = project_lock(&state)?;
    execute(
        require_store(&mut guard)?,
        "Delete entity",
        vec![Command::DeleteEntity {
            entity_id: EntityId(entity_id),
        }],
    )
}

#[tauri::command]
pub fn undo_project(state: State<'_, AppState>) -> Result<CommandReceiptDto, String> {
    let mut guard = project_lock(&state)?;
    let store = require_store(&mut guard)?;
    let target = store
        .next_undo_revision()
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "Nothing to undo".to_owned())?;
    let expected = store.info().map_err(|e| e.to_string())?.revision;
    store
        .undo(
            target,
            expected,
            &Uuid::new_v4().to_string(),
            CommandOrigin::Ui,
            "Undo",
        )
        .map(receipt_dto)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn redo_project(state: State<'_, AppState>) -> Result<CommandReceiptDto, String> {
    let mut guard = project_lock(&state)?;
    let store = require_store(&mut guard)?;
    let target = store
        .next_redo_revision()
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "Nothing to redo".to_owned())?;
    let expected = store.info().map_err(|e| e.to_string())?.revision;
    store
        .redo(
            target,
            expected,
            &Uuid::new_v4().to_string(),
            CommandOrigin::Ui,
            "Redo",
        )
        .map(receipt_dto)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn backup_project(
    state: State<'_, AppState>,
    destination: String,
) -> Result<BackupReceiptDto, String> {
    let mut guard = project_lock(&state)?;
    let receipt = require_store(&mut guard)?
        .backup_to(Path::new(&destination))
        .map_err(|e| e.to_string())?;
    Ok(BackupReceiptDto {
        path: receipt.path.to_string_lossy().into_owned(),
        project_id: receipt.project_id,
        captured_revision: receipt.captured_revision,
        schema_version: receipt.schema_version,
        byte_length: receipt.byte_length,
    })
}

#[tauri::command]
pub fn restore_project(
    state: State<'_, AppState>,
    backup: String,
    destination: String,
) -> Result<ProjectSnapshotDto, String> {
    let mut guard = project_lock(&state)?;
    if guard.is_some() {
        return Err("Close the current project before restoring a backup".into());
    }
    Store::restore_from(Path::new(&backup), Path::new(&destination)).map_err(|e| e.to_string())?;
    *guard = Some(Store::open(Path::new(&destination)).map_err(|e| e.to_string())?);
    snapshot(guard.as_ref().expect("restored project was just opened"))
}

#[tauri::command]
pub fn media_availability(state: State<'_, AppState>, asset_id: String) -> Result<String, String> {
    let mut guard = project_lock(&state)?;
    let status = require_store(&mut guard)?
        .media_availability(&EntityId(asset_id))
        .map_err(|e| e.to_string())?;
    Ok(match status {
        MediaAvailability::Online => "online",
        MediaAvailability::Missing => "missing",
        MediaAvailability::Inaccessible => "inaccessible",
        MediaAvailability::Unresolved => "unresolved",
    }
    .to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use avs_core::time::frames_to_ticks;

    #[test]
    fn snapshot_exposes_database_config_and_frame_positions_from_rust_core() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("adapter.avs");
        let config = ProjectConfig {
            fps_num: 25,
            fps_den: 1,
            sample_rate: 48_000,
        };
        let mut store = Store::create(&path, "Adapter Test", config).unwrap();

        let track = execute(
            &mut store,
            "Create track",
            vec![Command::CreateTrackAuto { name: "V1".into() }],
        )
        .unwrap()
        .affected_entities
        .remove(0);
        let asset = execute(
            &mut store,
            "Create asset",
            vec![Command::CreateAssetAuto {
                name: "source.mp4".into(),
            }],
        )
        .unwrap()
        .affected_entities
        .remove(0);
        let rate = FrameRate::new(25, 1).unwrap();
        execute(
            &mut store,
            "Create clip",
            vec![Command::CreateClipAuto {
                track_id: EntityId(track),
                asset_id: EntityId(asset),
                start_ticks: frames_to_ticks(50, rate).unwrap().get(),
                source_in_ticks: frames_to_ticks(10, rate).unwrap().get(),
                source_out_ticks: frames_to_ticks(110, rate).unwrap().get(),
            }],
        )
        .unwrap();

        let result = snapshot(&store).unwrap();
        assert_eq!(result.config.fps_num, 25);
        assert_eq!(result.config.fps_den, 1);
        assert_eq!(result.info.revision, 3);
        let clip = result
            .entities
            .iter()
            .find(|entity| entity.kind == "clip")
            .unwrap();
        assert_eq!(clip.start_frame, Some(50));
        assert_eq!(clip.source_in_frame, Some(10));
        assert_eq!(clip.source_out_frame, Some(110));
        assert_eq!(result.undo_target, Some(3));
        assert_eq!(result.redo_target, None);
        store.close().unwrap();
    }

    #[test]
    fn track_rename_undo_redo_and_reopen_round_trip_through_project_snapshot() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("track-round-trip.avs");
        let mut store = Store::create(
            &path,
            "Track Round Trip",
            ProjectConfig {
                fps_num: 25,
                fps_den: 1,
                sample_rate: 48_000,
            },
        )
        .unwrap();

        let track_id = execute(
            &mut store,
            "Create track",
            vec![Command::CreateTrackAuto {
                name: "Video 1".into(),
            }],
        )
        .unwrap()
        .affected_entities
        .remove(0);

        execute(
            &mut store,
            "Rename track",
            vec![Command::RenameTrack {
                track_id: EntityId(track_id.clone()),
                name: "Main Video".into(),
            }],
        )
        .unwrap();
        let renamed = snapshot(&store).unwrap();
        assert_eq!(
            renamed
                .entities
                .iter()
                .find(|entity| entity.id == track_id)
                .unwrap()
                .name
                .as_deref(),
            Some("Main Video")
        );

        let undo_target = store.next_undo_revision().unwrap().unwrap();
        let expected_revision = store.info().unwrap().revision;
        store
            .undo(
                undo_target,
                expected_revision,
                &Uuid::new_v4().to_string(),
                CommandOrigin::Ui,
                "Undo track rename",
            )
            .unwrap();
        let undone = snapshot(&store).unwrap();
        assert_eq!(
            undone
                .entities
                .iter()
                .find(|entity| entity.id == track_id)
                .unwrap()
                .name
                .as_deref(),
            Some("Video 1")
        );

        let redo_target = store.next_redo_revision().unwrap().unwrap();
        let expected_revision = store.info().unwrap().revision;
        store
            .redo(
                redo_target,
                expected_revision,
                &Uuid::new_v4().to_string(),
                CommandOrigin::Ui,
                "Redo track rename",
            )
            .unwrap();
        store.save().unwrap();
        store.close().unwrap();

        let mut reopened = Store::open(&path).unwrap();
        let restored = snapshot(&reopened).unwrap();
        assert_eq!(
            restored
                .entities
                .iter()
                .find(|entity| entity.id == track_id)
                .unwrap()
                .name
                .as_deref(),
            Some("Main Video")
        );
        reopened.close().unwrap();
    }

    #[test]
    fn deleting_a_clip_is_journaled_and_can_be_undone() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("delete-clip.avs");
        let mut store = Store::create(
            &path,
            "Delete Clip",
            ProjectConfig {
                fps_num: 25,
                fps_den: 1,
                sample_rate: 48_000,
            },
        )
        .unwrap();
        let track_id = execute(
            &mut store,
            "Create track",
            vec![Command::CreateTrackAuto {
                name: "Video 1".into(),
            }],
        )
        .unwrap()
        .affected_entities
        .remove(0);
        let asset_id = execute(
            &mut store,
            "Create asset",
            vec![Command::CreateAssetAuto {
                name: "source.mp4".into(),
            }],
        )
        .unwrap()
        .affected_entities
        .remove(0);
        let rate = FrameRate::new(25, 1).unwrap();
        let clip_id = execute(
            &mut store,
            "Create clip",
            vec![Command::CreateClipAuto {
                track_id: EntityId(track_id),
                asset_id: EntityId(asset_id),
                start_ticks: frames_to_ticks(0, rate).unwrap().get(),
                source_in_ticks: frames_to_ticks(0, rate).unwrap().get(),
                source_out_ticks: frames_to_ticks(100, rate).unwrap().get(),
            }],
        )
        .unwrap()
        .affected_entities
        .remove(0);

        execute(
            &mut store,
            "Delete clip",
            vec![Command::DeleteEntity {
                entity_id: EntityId(clip_id.clone()),
            }],
        )
        .unwrap();
        assert!(!snapshot(&store)
            .unwrap()
            .entities
            .iter()
            .any(|entity| entity.id == clip_id));

        let undo_target = store.next_undo_revision().unwrap().unwrap();
        let expected_revision = store.info().unwrap().revision;
        store
            .undo(
                undo_target,
                expected_revision,
                &Uuid::new_v4().to_string(),
                CommandOrigin::Ui,
                "Undo clip deletion",
            )
            .unwrap();
        assert!(snapshot(&store)
            .unwrap()
            .entities
            .iter()
            .any(|entity| entity.id == clip_id));
        store.close().unwrap();
    }

    #[test]
    fn imported_external_media_is_reported_online_then_missing() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("media-project.avs");
        let media_path = directory.path().join("source.mp4");
        std::fs::write(&media_path, b"test media locator").unwrap();
        let mut store = Store::create(
            &path,
            "Media Link Test",
            ProjectConfig {
                fps_num: 25,
                fps_den: 1,
                sample_rate: 48_000,
            },
        )
        .unwrap();

        let asset_id = execute(
            &mut store,
            "Create asset",
            vec![Command::CreateAssetAuto {
                name: "source.mp4".into(),
            }],
        )
        .unwrap()
        .affected_entities
        .remove(0);
        execute(
            &mut store,
            "Link external media",
            vec![Command::SetAssetLocation {
                asset_id: EntityId(asset_id.clone()),
                location: MediaLocation {
                    kind: MediaLocationKind::ExternalAbsolute,
                    path: media_path.to_string_lossy().into_owned(),
                },
            }],
        )
        .unwrap();

        let online = snapshot(&store).unwrap();
        let asset = online
            .entities
            .iter()
            .find(|entity| entity.id == asset_id)
            .unwrap();
        assert_eq!(asset.media_status.as_deref(), Some("online"));

        std::fs::remove_file(&media_path).unwrap();
        let missing = snapshot(&store).unwrap();
        let asset = missing
            .entities
            .iter()
            .find(|entity| entity.id == asset_id)
            .unwrap();
        assert_eq!(asset.media_status.as_deref(), Some("missing"));

        let relinked_path = directory.path().join("relinked-source.mp4");
        std::fs::write(&relinked_path, b"relinked test media").unwrap();
        execute(
            &mut store,
            "Relink external media",
            vec![Command::SetAssetLocation {
                asset_id: EntityId(asset_id.clone()),
                location: MediaLocation {
                    kind: MediaLocationKind::ExternalAbsolute,
                    path: relinked_path.to_string_lossy().into_owned(),
                },
            }],
        )
        .unwrap();
        let relinked = snapshot(&store).unwrap();
        let asset = relinked
            .entities
            .iter()
            .find(|entity| entity.id == asset_id)
            .unwrap();
        assert_eq!(asset.media_status.as_deref(), Some("online"));
        store.close().unwrap();
    }
}
