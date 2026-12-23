use serde::Serialize;
use tauri::{AppHandle, State};

use crate::logtail::{Line, ProcessInfo};
use crate::settings::Settings;
use crate::state::{self, AppState, StatsStatus};
use crate::telemetry::Snapshot;

type Result<T> = std::result::Result<T, String>;

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> Settings {
    state.settings()
}

/// Saves and applies the settings, returning what was actually stored (after normalizing).
#[tauri::command]
pub fn save_settings(app: AppHandle, settings: Settings) -> Result<Settings> {
    state::apply_settings(&app, settings)
}

#[tauri::command]
pub fn get_snapshot(state: State<'_, AppState>) -> Option<Snapshot> {
    state.telemetry.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|h| h.snapshot())
}

#[tauri::command]
pub fn get_process(state: State<'_, AppState>) -> ProcessInfo {
    state.log.process()
}

#[tauri::command]
pub fn get_log_lines(state: State<'_, AppState>) -> Vec<Line> {
    state.log.lines()
}

#[tauri::command]
pub fn set_pinned(app: AppHandle, pinned: bool) {
    state::update_settings(&app, |s| s.pinned = pinned);
}

#[tauri::command]
pub fn set_micro_open(app: AppHandle, open: bool) {
    state::update_settings(&app, |s| s.micro_open = open);
}

#[tauri::command]
pub fn open_main(app: AppHandle, tab: Option<String>) {
    match tab {
        Some(tab) => state::open_main_tab(&app, &tab),
        None => state::show_main(&app),
    }
}

#[tauri::command]
pub fn default_db_path() -> String {
    sc_stats::default_db_path().display().to_string()
}

// ── Statistics ───────────────────────────────────────────────────────────────

#[tauri::command]
pub fn get_stats_status(state: State<'_, AppState>) -> StatsStatus {
    state::stats_status(&state)
}

#[tauri::command]
pub async fn get_stats_summary(state: State<'_, AppState>, query: sc_stats::query::Query) -> Result<sc_stats::query::Summary> {
    let path = sc_stats::resolve_db_path(&state.settings().stats_db_path);
    tauri::async_runtime::spawn_blocking(move || sc_stats::query::summary(&path, &query))
        .await
        .map_err(|e| e.to_string())?
}

/// One page of the ship table, ordered by `sort` before it is trimmed to `limit` rows.
#[tauri::command]
pub async fn get_stats_ship_vehicles(
    state: State<'_, AppState>,
    query: sc_stats::query::Query,
    sort: sc_stats::query::ShipSort,
    descending: bool,
    limit: i64,
) -> Result<sc_stats::query::Page<sc_stats::query::ShipVehicle>> {
    let path = sc_stats::resolve_db_path(&state.settings().stats_db_path);
    tauri::async_runtime::spawn_blocking(move || sc_stats::query::ship_vehicles(&path, &query, sort, descending, limit))
        .await
        .map_err(|e| e.to_string())?
}

/// One page of a history table (downed and dead, contracts, Game.log lists), as `{ rows, total }`.
#[tauri::command]
pub async fn get_stats_table(
    state: State<'_, AppState>,
    query: sc_stats::query::Query,
    request: sc_stats::query::TableRequest,
    limit: i64,
) -> Result<serde_json::Value> {
    let path = sc_stats::resolve_db_path(&state.settings().stats_db_path);
    tauri::async_runtime::spawn_blocking(move || sc_stats::query::table_page(&path, &query, &request, limit))
        .await
        .map_err(|e| e.to_string())?
}

/// The newest `limit` aUEC changes for one backend (`LIVE` or `PTU`).
#[tauri::command]
pub async fn get_stats_money_transactions(
    state: State<'_, AppState>,
    query: sc_stats::query::Query,
    backend: Option<String>,
    limit: i64,
) -> Result<sc_stats::query::Page<sc_stats::money_query::Transaction>> {
    let path = sc_stats::resolve_db_path(&state.settings().stats_db_path);
    tauri::async_runtime::spawn_blocking(move || sc_stats::query::money_transactions(&path, &query, backend.as_deref(), limit))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn get_stats_identities(state: State<'_, AppState>) -> Result<sc_stats::query::Identities> {
    let path = sc_stats::resolve_db_path(&state.settings().stats_db_path);
    tauri::async_runtime::spawn_blocking(move || sc_stats::query::identities(&path))
        .await
        .map_err(|e| e.to_string())?
}

/// Reads blueprint awards from the rotated logs (`<channel folder>\LogBackups`) of the configured and default
/// installs into the stats database. The channel is the install folder's name.
#[tauri::command]
pub async fn import_log_backups(state: State<'_, AppState>) -> Result<sc_stats::import::ImportResult> {
    let settings = state.settings();
    let path = sc_stats::resolve_db_path(&settings.stats_db_path);
    let roots = sc_passphrase::candidate_roots(None, &settings.search_root_paths());
    let retention = settings.stats_retention_days;
    tauri::async_runtime::spawn_blocking(move || {
        let mut total = sc_stats::import::ImportResult::default();
        for root in roots {
            let folder = root.join("LogBackups");
            let Some(channel) = root.file_name().map(|n| n.to_string_lossy().to_ascii_uppercase()) else { continue };
            if !folder.is_dir() {
                continue;
            }
            total.add(&sc_stats::import::import_log_backups(&path, &folder, &channel, retention, now_ms())?);
        }
        Ok(total)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Records an account wipe (what was reset, for whom, on which backend, and when).
#[tauri::command]
pub async fn record_wipe(state: State<'_, AppState>, wipe: sc_stats::wipes::Wipe) -> Result<i64> {
    let path = sc_stats::resolve_db_path(&state.settings().stats_db_path);
    tauri::async_runtime::spawn_blocking(move || {
        let conn = sc_stats::db::open(&path)?;
        sc_stats::wipes::record_wipe(&conn, &wipe, now_ms())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn delete_wipe(state: State<'_, AppState>, id: i64) -> Result<()> {
    let path = sc_stats::resolve_db_path(&state.settings().stats_db_path);
    tauri::async_runtime::spawn_blocking(move || {
        let conn = sc_stats::db::open(&path)?;
        sc_stats::wipes::delete_wipe(&conn, id)
    })
    .await
    .map_err(|e| e.to_string())?
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// Deletes recorded history. Intervals open right now are kept.
#[tauri::command]
pub async fn clear_stats(state: State<'_, AppState>) -> Result<()> {
    let recorder = state.stats.recorder.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if let Some(recorder) = recorder {
        return recorder.clear_history();
    }
    let path = sc_stats::resolve_db_path(&state.settings().stats_db_path);
    if !path.exists() {
        return Ok(());
    }
    let conn = sc_stats::db::open(&path)?;
    sc_stats::db::clear_history(&conn).map_err(|e| e.to_string())
}

// ── Updates ──────────────────────────────────────────────────────────────────

/// A user-initiated check; works whether or not the startup check is enabled.
#[tauri::command]
pub async fn check_for_updates(app: AppHandle) -> Result<Option<crate::updater::UpdateInfo>> {
    crate::updater::check(&app).await
}

#[tauri::command]
pub fn get_update_info(state: State<'_, crate::updater::UpdateState>) -> Option<crate::updater::UpdateInfo> {
    state.get()
}

#[tauri::command]
pub fn open_release_page(app: AppHandle) -> Result<()> {
    crate::updater::open_release_page(&app)
}

/// Used by the UI to show where the settings file lives.
#[derive(Serialize)]
pub struct Paths {
    pub settings_dir: String,
}

#[tauri::command]
pub fn get_paths() -> Paths {
    Paths { settings_dir: crate::settings::dir().display().to_string() }
}
