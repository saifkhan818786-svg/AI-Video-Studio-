mod commands;

use commands::AppState;
use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState::default())
        .invoke_handler(tauri::generate_handler![
            commands::create_project,
            commands::open_project,
            commands::close_project,
            commands::project_snapshot,
            commands::save_project,
            commands::create_track,
            commands::rename_track,
            commands::import_media,
            commands::relink_media,
            commands::create_clip,
            commands::move_clip,
            commands::trim_clip,
            commands::split_clip,
            commands::delete_entity,
            commands::undo_project,
            commands::redo_project,
            commands::backup_project,
            commands::restore_project,
            commands::media_availability
        ])
        .on_window_event(|window, event| {
            if matches!(event, tauri::WindowEvent::CloseRequested { .. }) {
                window.state::<AppState>().close_on_exit();
            }
        })
        .run(tauri::generate_context!())
        .expect("error while running AI Video Studio");
}
