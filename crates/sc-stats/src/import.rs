//! Imports from the game's rotated logs (`<channel>\LogBackups\*.log`), so history from before recording was on
//! shows up: blueprint awards from every log, and missions (with the session lines that tell when they were lost)
//! from logs no older than the first game session the database recorded itself. Re-importing is safe: events are
//! unique per (time, kind, line).

use crate::db;
use crate::tracker::LogContext;
use sc_gamelog::{LogParser, kind};
use serde::Serialize;
use std::path::Path;

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct ImportResult {
    /// Log files read.
    pub files: u32,
    /// Blueprint awards found in them (including ones already recorded).
    pub events: u32,
    /// Missions accepted in them (including ones already recorded).
    pub missions: u32,
    /// Files that could not be read.
    pub skipped: u32,
}

impl ImportResult {
    pub fn add(&mut self, other: &ImportResult) {
        self.files += other.files;
        self.events += other.events;
        self.missions += other.missions;
        self.skipped += other.skipped;
    }
}

const DAY_MS: i64 = 86_400_000;

/// The log lines that make up mission history: acceptances and results, and when the player joined, left or quit.
const MISSION_KINDS: [&str; 10] = [
    kind::CONTRACT_ACCEPTED,
    kind::MISSION_END,
    kind::MISSION_RESULT,
    kind::MISSION_LEFT,
    kind::MISSION_OBJECTIVE,
    kind::OBJECTIVE_NEW,
    kind::SERVER_LEFT,
    kind::GAME_MODE,
    kind::QUIT,
    kind::SESSION_START,
];

/// Reads every `*.log` in `folder` and records its blueprint awards and mission history under `channel`. Events
/// older than `retention_days` (0 = keep everything) are skipped, as the live recorder would purge them. Missions
/// come only from logs that start no earlier than the first game session already recorded, so an import fills the
/// gaps in the recorded period without reaching back into old builds; with no session recorded yet, every log counts.
pub fn import_log_backups(
    db_path: &Path,
    folder: &Path,
    channel: &str,
    retention_days: u32,
    now_ms: i64,
) -> Result<ImportResult, String> {
    let conn = db::open(db_path)?;
    let oldest = (retention_days > 0).then(|| now_ms - i64::from(retention_days) * DAY_MS);
    let missions_since: Option<i64> = conn
        .query_row("SELECT MIN(at_ms) FROM log_events WHERE kind = 'session_start'", [], |r| r.get(0))
        .map_err(|e| e.to_string())?;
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
        let mut started: Option<i64> = None;
        let mut awards = Vec::new();
        let mut history = Vec::new();
        for event in text.lines().flat_map(|l| parser.parse_line(l)) {
            started.get_or_insert(event.at_ms);
            if oldest.is_some_and(|t| event.at_ms < t) {
                continue;
            }
            if event.kind == kind::LOGIN_CHARACTER && event.state.as_deref() == Some("current") {
                character = event.subject.clone();
            } else if event.kind == kind::BLUEPRINT_RECEIVED {
                awards.push((event, character.clone()));
            } else if MISSION_KINDS.contains(&event.kind) {
                history.push((event, character.clone()));
            }
        }
        if started.is_some_and(|s| missions_since.is_some_and(|since| s < since)) {
            history.clear();
        }
        if awards.is_empty() && history.is_empty() {
            continue;
        }
        conn.execute_batch("BEGIN").map_err(|e| e.to_string())?;
        for (event, player) in awards.iter().chain(&history) {
            let context = LogContext { player: player.clone(), channel: Some(channel.to_string()), ..Default::default() };
            db::record_log_event(&conn, event, &context).map_err(|e| e.to_string())?;
        }
        conn.execute_batch("COMMIT").map_err(|e| e.to_string())?;
        result.events += awards.len() as u32;
        result.missions += history.iter().filter(|(e, _)| e.kind == kind::CONTRACT_ACCEPTED).count() as u32;
    }
    // The projection is deterministic, so rebuilding here while a recorder also does is harmless.
    if result.missions > 0 {
        crate::missions::rebuild(&conn, now_ms).map_err(|e| e.to_string())?;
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
        assert_eq!(g.blueprints.total, 2, "duplicate files and re-imports record each award once");
        let none = import_log_backups(&db_path, &dir, "PTU", 1, 1_000_000_000_000_000).unwrap();
        assert_eq!(none.events, 0, "outside retention");
        let _ = std::fs::remove_dir_all(db_path.parent().unwrap());
    }

    fn header(day: &str) -> String {
        format!("<2026-12-{day}T10:00:00.000Z> Log started on X\n<2026-12-{day}T10:00:00.000Z> FileVersion: 1\n<2026-12-{day}T10:00:00.001Z> ===")
    }

    fn session(day: &str, id: &str, logout: bool) -> String {
        let mut lines = vec![
            header(day),
            format!("<2026-12-{day}T10:01:00.000Z> [Notice] <Context Establisher Done> establisher=\"CReplicationModel\" runningTime=1 map=\"megamap\" gamerules=\"SC_Default\" sessionId=\"s\" [Team]"),
            format!("<2026-12-{day}T10:02:00.000Z> [Notice] <SHUDEvent_OnNotification> Added notification \"Contract Accepted:  Courier <EM4>[50 Rep]</EM4>: \" [1] to queue. New queue size: 1, MissionId: [{id}], ObjectiveId: [] [Team]"),
        ];
        if logout {
            lines.push(format!("<2026-12-{day}T10:30:00.000Z> [Notice] <Channel Disconnected> cause=30016 reason=\"Remote Disconnect - Player requested disconnect\" frame=1 isRemote=1 viewState=eCVS_InGame map=\"megamap\" gamerules=\"SC_Default\" hostType=\"Replicant\" remoteAddr=192.0.2.1:1 localAddr=0.0.0.0:2 connection={{3, 1}} session=x node_id=n nickname=\"P\" playerGEID=1 uptime_secs=1.0 [Team]"));
        }
        lines.push(format!("<2026-12-{day}T10:31:00.000Z> [Notice] <SystemQuit> CSystem::Quit invoked with - cause=30016, reason=Quit via console command, exitCode=0, thread id=1, main thread id=1 [Team]"));
        lines.join("\n")
    }

    #[test]
    fn imports_missions_from_logs_since_the_first_recorded_session() {
        let db_path = temp_db("import_missions");
        let dir = db_path.parent().unwrap().join("LogBackups");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("old.log"), session("18", "11111111-0000-0000-0000-000000000001", true)).unwrap();
        std::fs::write(dir.join("missed.log"), session("20", "22222222-0000-0000-0000-000000000002", true)).unwrap();
        {
            // The database's own recording starts on the 19th.
            let conn = db::open(&db_path).unwrap();
            let start = sc_gamelog::parse_timestamp("<2026-12-19T09:00:00.000Z>").unwrap().0;
            conn.execute("INSERT INTO log_events (kind, at_ms, line_hash) VALUES ('session_start', ?1, 7)", [start]).unwrap();
        }
        let r = import_log_backups(&db_path, &dir, "LIVE", 0, i64::MAX / 4).unwrap();
        assert_eq!((r.files, r.missions), (2, 1), "the log from before recording started is left out");
        let conn = db::open(&db_path).unwrap();
        let (id, outcome, cause, channel): (String, String, String, String) = conn
            .query_row("SELECT mission_id, outcome, cause, channel FROM missions", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .unwrap();
        assert_eq!(id, "22222222-0000-0000-0000-000000000002");
        assert_eq!((outcome.as_str(), cause.as_str(), channel.as_str()), ("lost", "logout", "LIVE"));
        let again = import_log_backups(&db_path, &dir, "LIVE", 0, i64::MAX / 4).unwrap();
        assert_eq!(again.missions, 1);
        let count: i64 = conn.query_row("SELECT COUNT(*) FROM missions", [], |r| r.get(0)).unwrap();
        assert_eq!(count, 1, "re-importing adds nothing");
        let _ = std::fs::remove_dir_all(db_path.parent().unwrap());
    }
}
