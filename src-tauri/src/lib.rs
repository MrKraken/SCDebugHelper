mod commands;
mod logtail;
mod settings;
mod state;
mod telemetry;
mod tray;
mod updater;

use tauri::{Manager, WindowEvent};
use tauri_plugin_autostart::MacosLauncher;
use tauri_plugin_window_state::StateFlags;

use settings::CloseBehaviour;
use state::{AppState, MAIN, MICRO};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let background = std::env::args().any(|a| a == "--background");

    tauri::Builder::default()
        // First, so a second launch is caught before anything else starts.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| state::show_main(app)))
        .plugin(
            tauri_plugin_log::Builder::new()
                .level(if cfg!(debug_assertions) { log::LevelFilter::Debug } else { log::LevelFilter::Info })
                .build(),
        )
        .plugin(tauri_plugin_autostart::init(MacosLauncher::LaunchAgent, Some(vec!["--background"])))
        .plugin(tauri_plugin_window_state::Builder::default().with_state_flags(StateFlags::POSITION | StateFlags::SIZE).build())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_opener::init())
        .manage(AppState::new(settings::load()))
        .manage(updater::UpdateState::default())
        .invoke_handler(tauri::generate_handler![
            commands::get_settings,
            commands::save_settings,
            commands::get_snapshot,
            commands::get_process,
            commands::get_log_lines,
            commands::set_pinned,
            commands::set_micro_open,
            commands::open_main,
            commands::default_db_path,
            commands::get_paths,
            commands::get_stats_status,
            commands::get_stats_summary,
            commands::get_stats_ship_vehicles,
            commands::get_stats_money_transactions,
            commands::get_stats_table,
            commands::get_stats_identities,
            commands::clear_stats,
            commands::import_log_backups,
            commands::record_wipe,
            commands::delete_wipe,
            commands::check_for_updates,
            commands::get_update_info,
            commands::open_release_page,
        ])
        .on_window_event(|window, event| {
            // Closing a window hides it; the app lives in the tray and keeps recording.
            if let WindowEvent::CloseRequested { api, .. } = event {
                let app = window.app_handle();
                if window.label() == MAIN && app.state::<AppState>().settings().close_behaviour == CloseBehaviour::Quit {
                    // Exits the tray runner too, which stops telemetry and recording.
                    api.prevent_close();
                    app.exit(0);
                    return;
                }
                api.prevent_close();
                let _ = window.hide();
                if window.label() == MICRO {
                    state::update_settings(window.app_handle(), |s| s.micro_open = false);
                }
            }
        })
        .setup(move |app| {
            let handle = app.handle().clone();
            let initial = app.state::<AppState>().settings();
            tray::build(&handle, &initial)?;
            app.state::<AppState>().log.start(handle.clone());
            // Starts the telemetry listener, the recorder and the micro-window from the saved settings.
            state::apply_settings(&handle, initial.clone())?;
            if !background || initial.open_main_on_launch {
                state::show_main(&handle);
            }
            updater::spawn_startup_check(&handle, &initial);
            if let Some(w) = app.get_webview_window(MAIN) {
                let _ = w.set_always_on_top(initial.pinned);
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running SC Debug Helper");
}
