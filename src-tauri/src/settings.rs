//! App settings, kept as JSON in `%APPDATA%\SCDebugHelper\settings.json`. The backend owns them so the tray,
//! telemetry and recorder can run with every window closed; the windows read and write through commands and
//! stay in step through the `settings:changed` event.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

pub const DEFAULT_ADDRESS: &str = "127.0.0.1:2942";

/// What the main window's X button does.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CloseBehaviour {
    /// Hide the window; the tray runner keeps going (and recording, if enabled).
    #[default]
    Tray,
    /// Exit the whole app, including the tray runner and any recording.
    Quit,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    // Connection
    pub telemetry_address: String,
    pub telemetry_passphrase: String,
    pub telemetry_auto_passphrase: bool,
    /// Extra channel folders to search for the game profile when the game isn't running.
    pub search_roots: Vec<String>,

    // Recording
    pub stats_enabled: bool,
    /// Record the live gRPC telemetry (perf, state, intervals). Only matters while recording is on.
    pub record_telemetry: bool,
    /// Record events from `Game.log`. Only matters while recording is on.
    pub record_game_log: bool,
    /// Empty = the shared `%APPDATA%\StarCitizenStats\stats.db`.
    pub stats_db_path: String,
    pub stats_retention_days: u32,

    // Windows and startup
    pub run_at_boot: bool,
    /// Keep the main (debug) window above other applications.
    pub pinned: bool,
    /// Keep the micro window above other applications.
    pub micro_pinned: bool,
    /// Whether the micro-window is open. Persisted so it reopens at launch.
    pub micro_open: bool,
    /// Show the main window on a `--background` launch too.
    pub open_main_on_launch: bool,
    /// What the main window's X does: minimise to the tray, or close the app.
    pub close_behaviour: CloseBehaviour,

    /// Opt-in: ask GitHub for the latest release at launch. Off by default; no other network traffic.
    pub check_updates: bool,

    // Main window text
    /// Whole-interface zoom for the main window, in percent.
    pub ui_scale: u32,
    pub ui_font_family: String,

    // Console tail
    pub tail_visible: bool,
    pub tail_lines: u32,
    pub tail_font_family: String,
    pub tail_font_size: u32,

    // Micro-window
    pub micro_metrics: Vec<String>,
    pub micro_compact: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            telemetry_address: DEFAULT_ADDRESS.into(),
            telemetry_passphrase: String::new(),
            telemetry_auto_passphrase: true,
            search_roots: Vec::new(),
            stats_enabled: false,
            record_telemetry: true,
            record_game_log: true,
            stats_db_path: String::new(),
            stats_retention_days: 0,
            run_at_boot: false,
            pinned: false,
            micro_pinned: true,
            micro_open: false,
            open_main_on_launch: false,
            close_behaviour: CloseBehaviour::Tray,
            check_updates: false,
            ui_scale: 100,
            ui_font_family: "'Segoe UI', system-ui, sans-serif".into(),
            tail_visible: true,
            tail_lines: 10,
            tail_font_family: "Consolas, 'Cascadia Mono', monospace".into(),
            tail_font_size: 12,
            micro_metrics: ["status", "fps", "frame", "gpu", "vram", "server_fps", "ping", "loss", "shard"]
                .map(String::from)
                .to_vec(),
            micro_compact: true,
        }
    }
}

impl Settings {
    /// Fixes values that would break the app, whatever the file or the UI sent.
    pub fn normalize(&mut self) {
        self.telemetry_address = self.telemetry_address.trim().to_string();
        if self.telemetry_address.is_empty() {
            self.telemetry_address = DEFAULT_ADDRESS.into();
        }
        self.telemetry_passphrase = self.telemetry_passphrase.trim().to_string();
        self.search_roots = self
            .search_roots
            .iter()
            .map(|r| r.trim().to_string())
            .filter(|r| !r.is_empty())
            .collect();
        self.stats_db_path = self.stats_db_path.trim().to_string();
        self.ui_scale = self.ui_scale.clamp(60, 200);
        if self.ui_font_family.trim().is_empty() {
            self.ui_font_family = Settings::default().ui_font_family;
        }
        self.tail_lines = self.tail_lines.clamp(1, 200);
        self.tail_font_size = self.tail_font_size.clamp(8, 32);
        if self.tail_font_family.trim().is_empty() {
            self.tail_font_family = Settings::default().tail_font_family;
        }
    }

    pub fn search_root_paths(&self) -> Vec<PathBuf> {
        self.search_roots.iter().map(PathBuf::from).collect()
    }
}

pub fn dir() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(|p| PathBuf::from(p).join("SCDebugHelper"))
        .unwrap_or_else(|| PathBuf::from("."))
}

fn file() -> PathBuf {
    dir().join("settings.json")
}

pub fn load() -> Settings {
    let mut settings = std::fs::read_to_string(file())
        .ok()
        .and_then(|text| serde_json::from_str::<Settings>(&text).ok())
        .unwrap_or_default();
    settings.normalize();
    settings
}

pub fn save(settings: &Settings) -> Result<(), String> {
    std::fs::create_dir_all(dir()).map_err(|e| e.to_string())?;
    let text = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
    std::fs::write(file(), text).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_fields_fall_back_to_defaults() {
        let s: Settings = serde_json::from_str(r#"{"pinned": true}"#).unwrap();
        assert!(s.pinned);
        assert_eq!(s.telemetry_address, DEFAULT_ADDRESS);
        assert_eq!(s.tail_lines, 10);
    }

    #[test]
    fn close_behaviour_defaults_to_tray_and_parses() {
        assert_eq!(Settings::default().close_behaviour, CloseBehaviour::Tray);
        let s: Settings = serde_json::from_str(r#"{"close_behaviour": "quit"}"#).unwrap();
        assert_eq!(s.close_behaviour, CloseBehaviour::Quit);
    }

    #[test]
    fn normalize_repairs_values() {
        let mut s = Settings { telemetry_address: "  ".into(), tail_lines: 0, tail_font_size: 400, ..Default::default() };
        s.search_roots = vec!["  ".into(), " C:/x ".into()];
        s.normalize();
        assert_eq!(s.telemetry_address, DEFAULT_ADDRESS);
        assert_eq!(s.tail_lines, 1);
        assert_eq!(s.tail_font_size, 32);
        assert_eq!(s.search_roots, ["C:/x"]);
    }
}
