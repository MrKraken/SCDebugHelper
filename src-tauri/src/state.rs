//! Shared app state, and the one place settings changes are applied: whichever window, tray item or command
//! changes a setting, the same code starts or stops the listener and recorder and moves the windows.

use std::sync::{Arc, Mutex};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_autostart::ManagerExt;

use crate::logtail::LogTail;
use crate::settings::{self, Settings};
use crate::telemetry::{self, Connection, StatsSlot, TelemetryHandle};

pub const SETTINGS_EVENT: &str = "settings:changed";
pub const NAV_EVENT: &str = "nav:tab";
pub const MAIN: &str = "main";
pub const MICRO: &str = "micro";

pub struct AppState {
    pub settings: Mutex<Settings>,
    pub telemetry: Mutex<Option<TelemetryHandle>>,
    pub stats: StatsSlot,
    /// Why the recorder is off although it was asked to run (e.g. a newer database schema).
    pub stats_error: Mutex<Option<String>>,
    pub log: LogTail,
}

impl AppState {
    pub fn new(settings: Settings) -> Self {
        Self {
            settings: Mutex::new(settings),
            telemetry: Mutex::new(None),
            stats: Arc::new(telemetry::Stats::default()),
            stats_error: Mutex::new(None),
            log: LogTail::default(),
        }
    }

    pub fn settings(&self) -> Settings {
        self.settings.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

#[derive(Debug, Serialize)]
pub struct StatsStatus {
    pub enabled: bool,
    /// `recording`, or `passive` when another app holds the writer lease on the same database.
    pub state: Option<sc_stats::RecorderState>,
    pub db_path: String,
    pub error: Option<String>,
    /// The schema this build writes; a database newer than this is left alone.
    pub supported_schema: i32,
}

pub fn stats_status(state: &AppState) -> StatsStatus {
    let recorder = state.stats.recorder.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let path = sc_stats::resolve_db_path(&state.settings().stats_db_path);
    StatsStatus {
        enabled: recorder.is_some(),
        state: recorder.as_ref().map(|r| r.state()),
        db_path: path.display().to_string(),
        error: state.stats_error.lock().unwrap_or_else(|e| e.into_inner()).clone(),
        supported_schema: sc_stats::db::SUPPORTED_SCHEMA,
    }
}

/// Starts, restarts or stops the recorder to match the settings.
fn configure_recorder(state: &AppState, s: &Settings) {
    let path = sc_stats::resolve_db_path(&s.stats_db_path);
    let mut error = None;
    {
        let mut slot = state.stats.recorder.lock().unwrap_or_else(|e| e.into_inner());
        let unchanged = slot.as_ref().is_some_and(|r| {
            s.stats_enabled && r.db_path() == path && r.retention_days() == s.stats_retention_days && r.ingest_log() == s.record_game_log
        });
        if !unchanged {
            // Drop first so the previous recorder closes its intervals and releases the lease.
            *slot = None;
            if s.stats_enabled {
                match sc_stats::Recorder::start(sc_stats::RecorderConfig {
                    db_path: path,
                    app: "SCDebugHelper".into(),
                    retention_days: s.stats_retention_days,
                    watch_process: true,
                    ingest_log: s.record_game_log,
                }) {
                    Ok(recorder) => *slot = Some(Arc::new(recorder)),
                    Err(e) => {
                        log::warn!("stats: {e}");
                        error = Some(e);
                    }
                }
            }
        } else {
            error = state.stats_error.lock().unwrap_or_else(|e| e.into_inner()).clone();
        }
    }
    state.stats.observe.store(s.record_telemetry, std::sync::atomic::Ordering::Relaxed);
    *state.stats_error.lock().unwrap_or_else(|e| e.into_inner()) = error;
}

fn configure_telemetry(app: &AppHandle, state: &AppState, s: &Settings) {
    let connection = Connection {
        address: s.telemetry_address.clone(),
        passphrase: s.telemetry_passphrase.clone(),
        auto_passphrase: s.telemetry_auto_passphrase,
        search_roots: s.search_root_paths(),
    };
    let mut guard = state.telemetry.lock().unwrap_or_else(|e| e.into_inner());
    if guard.as_ref().is_some_and(|h| h.matches(&connection)) {
        return;
    }
    *guard = None;
    *guard = Some(telemetry::spawn(app.clone(), connection, state.stats.clone()));
}

fn sync_autostart(app: &AppHandle, want: bool) {
    let manager = app.autolaunch();
    match manager.is_enabled() {
        Ok(on) if on == want => {}
        _ => {
            let result = if want { manager.enable() } else { manager.disable() };
            if let Err(e) = result {
                log::warn!("autostart: {e}");
            }
        }
    }
}

pub fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(MAIN) {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

pub fn open_main_tab(app: &AppHandle, tab: &str) {
    show_main(app);
    let _ = app.emit(NAV_EVENT, tab.to_string());
}

/// Moves the windows to match the settings.
fn sync_windows(app: &AppHandle, s: &Settings) {
    if let Some(w) = app.get_webview_window(MAIN) {
        let _ = w.set_always_on_top(s.pinned);
    }
    if let Some(w) = app.get_webview_window(MICRO) {
        let _ = w.set_always_on_top(s.micro_pinned);
        let visible = w.is_visible().unwrap_or(false);
        if s.micro_open && !visible {
            let _ = w.show();
        } else if !s.micro_open && visible {
            let _ = w.hide();
        }
    }
}

/// Applies a full settings object: normalizes, saves, starts/stops what depends on it, and tells every window.
pub fn apply_settings(app: &AppHandle, mut next: Settings) -> Result<Settings, String> {
    next.normalize();
    let state = app.state::<AppState>();
    let saved = settings::save(&next);
    *state.settings.lock().unwrap_or_else(|e| e.into_inner()) = next.clone();

    configure_telemetry(app, &state, &next);
    configure_recorder(&state, &next);
    sync_windows(app, &next);
    sync_autostart(app, next.run_at_boot);
    crate::tray::sync_menu(app, &next);
    let _ = app.emit(SETTINGS_EVENT, next.clone());
    saved?;
    Ok(next)
}

/// Changes part of the settings, e.g. from a tray item.
pub fn update_settings(app: &AppHandle, change: impl FnOnce(&mut Settings)) {
    let mut next = app.state::<AppState>().settings();
    change(&mut next);
    if let Err(e) = apply_settings(app, next) {
        log::warn!("settings: {e}");
    }
}
