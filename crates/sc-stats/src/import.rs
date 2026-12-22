//! Imports blueprint awards from the game's rotated logs (`<channel>\LogBackups\*.log`), so history from before
//! recording was on shows up. Re-importing is safe: events are unique per (time, kind, line).

use crate::db;
use crate::tracker::LogContext;
use sc_gamelog::{LogParser, kind};
use serde::Serialize;
use std::path::Path;

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct ImportResult {
    /// Log files read.
    pub files: u32,
    /// Awards found in them (including ones already recorded).
    pub events: u32,
    /// Files that could not be read.
    pub skipped: u32,
}

impl ImportResult {
    pub fn add(&mut self, other: &ImportResult) {
        self.files += other.files;
        self.events += other.events;
        self.skipped += other.skipped;
    }
}

const DAY_MS: i64 = 86_400_000;

/// Reads every `*.log` in `folder` and records its blueprint awards under `channel`. Events older than
/// `retention_days` (0 = keep everything) are skipped, as the live recorder would purge them.
pub fn import_log_backups(
    db_path: &Path,
    folder: &Path,
    channel: &str,
    retention_days: u32,
    now_ms: i64,
) -> Result<ImportResult, String> {
    let conn = db::open(db_path)?;
    let oldest = (retention_days > 0).then(|| now_ms - i64::from(retention_days) * DAY_MS);
    let mut result = ImportResult::default();
    let entries = std::fs::read_dir(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    for path in entries.filter_map(Result::ok).map(|e| e.path()) {
        if !path.extension().is_some_and(|x| x.eq_ignore_ascii_case("log")) {
            continue;
        }
        let Ok(bytes) = std::fs::read(&path) else {
            result.skipped += 1;
            continue;
        };
        result.files += 1;
        let text = String::from_utf8_lossy(&bytes);
        let mut parser = LogParser::new();
        let mut character: Option<String> = None;
        let mut awards = Vec::new();
        for event in text.lines().flat_map(|l| parser.parse_line(l)) {
            if event.kind == kind::LOGIN_CHARACTER && event.state.as_deref() == Some("current") {
                character = event.subject.clone();
            } else if event.kind == kind::BLUEPRINT_RECEIVED && oldest.is_none_or(|t| event.at_ms >= t) {
                awards.push((event, character.clone()));
            }
        }
        if awards.is_empty() {
            continue;
        }
        conn.execute_batch("BEGIN").map_err(|e| e.to_string())?;
        for (event, player) in &awards {
            let context = LogContext { player: player.clone(), channel: Some(channel.to_string()), ..Default::default() };
            db::record_log_event(&conn, event, &context).map_err(|e| e.to_string())?;
        }
        conn.execute_batch("COMMIT").map_err(|e| e.to_string())?;
        result.events += awards.len() as u32;
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::tests::temp_db;

    fn award(name: &str, time: &str) -> String {
        format!("<2026-12-19T{time}Z> [Notice] <SHUDEvent_OnNotification> Added notification \"Received Blueprint: {name}: \" [45] to queue. New queue size: 1, MissionId: [00000000-0000-0000-0000-000000000000], ObjectiveId: [] [Team]")
    }

    #[test]
    fn imports_awards_once_per_channel() {
        let db_path = temp_db("import");
        let dir = db_path.parent().unwrap().join("LogBackups");
        std::fs::create_dir_all(&dir).unwrap();
        let a = format!("{}\n{}\nnot a log line\n", award("Testudo Legs", "09:00:00.000"), award("Gallant Rifle", "09:01:00.000"));
        std::fs::write(dir.join("Game Build(1) 19 Dec.log"), &a).unwrap();
        std::fs::write(dir.join("Game Build(2) copy.log"), &a).unwrap();
        std::fs::write(dir.join("notes.txt"), "ignored").unwrap();

        let first = import_log_backups(&db_path, &dir, "PTU", 0, i64::MAX / 2).unwrap();
        assert_eq!((first.files, first.events, first.skipped), (2, 4, 0));
        import_log_backups(&db_path, &dir, "PTU", 0, i64::MAX / 2).unwrap();

        let mut q = crate::query::Query::default();
        q.to_ms = i64::MAX / 2;
        q.channel = Some("PTU".into());
        let g = crate::log_query::game_log(&crate::query::open_read(&db_path).unwrap().unwrap(), &q).unwrap();
        assert_eq!(g.blueprints.received.len(), 2, "duplicate files and re-imports record each award once");
        let none = import_log_backups(&db_path, &dir, "PTU", 1, 1_000_000_000_000_000).unwrap();
        assert_eq!(none.events, 0, "outside retention");
        let _ = std::fs::remove_dir_all(db_path.parent().unwrap());
    }
}
