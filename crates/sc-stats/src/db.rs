//! SQLite storage: schema, the tracker sink, the single-writer lease, crash recovery and retention.

use crate::tracker::{ContractRow, EventRow, IntervalRow, LogContext, MetricRow, SampleRow, Sink};
use rusqlite::{Connection, OptionalExtension, params};
use sc_gamelog::LogEvent;
use std::path::{Path, PathBuf};

const SCHEMA_VERSION: i32 = 8;

/// The schema version this build writes. Databases newer than this are refused for writing (see [`open`]).
pub const SUPPORTED_SCHEMA: i32 = SCHEMA_VERSION;

/// A writer that hasn't refreshed its lease for this long is considered gone.
pub const LEASE_STALE_MS: i64 = 20_000;

const DAY_MS: i64 = 86_400_000;

/// `%APPDATA%\StarCitizenStats\stats.db`, falling back to the current directory.
pub fn default_db_path() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(|p| PathBuf::from(p).join("StarCitizenStats"))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("stats.db")
}

/// Uses `configured` when it is not blank, otherwise the shared default.
pub fn resolve_db_path(configured: &str) -> PathBuf {
    let trimmed = configured.trim();
    if trimmed.is_empty() { default_db_path() } else { PathBuf::from(trimmed) }
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn configure(conn: &Connection) -> rusqlite::Result<()> {
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    Ok(())
}

fn has_column(conn: &Connection, table: &str, column: &str) -> rusqlite::Result<bool> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let names = stmt.query_map([], |r| r.get::<_, String>(1))?;
    for name in names {
        if name? == column {
            return Ok(true);
        }
    }
    Ok(false)
}

fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    let version: i32 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if version < 1 {
        conn.execute_batch(
            "BEGIN;
             CREATE TABLE IF NOT EXISTS intervals (
                 id INTEGER PRIMARY KEY,
                 kind TEXT NOT NULL,
                 key TEXT NOT NULL,
                 label TEXT NOT NULL,
                 detail TEXT,
                 player TEXT,
                 channel TEXT,
                 start_ms INTEGER NOT NULL,
                 end_ms INTEGER NOT NULL,
                 open INTEGER NOT NULL DEFAULT 0
             );
             CREATE INDEX IF NOT EXISTS intervals_kind_start ON intervals(kind, start_ms);
             CREATE INDEX IF NOT EXISTS intervals_open ON intervals(open) WHERE open = 1;
             CREATE TABLE IF NOT EXISTS events (
                 id INTEGER PRIMARY KEY,
                 kind TEXT NOT NULL,
                 at_ms INTEGER NOT NULL,
                 player TEXT,
                 channel TEXT,
                 location TEXT,
                 vehicle TEXT,
                 shard_id TEXT,
                 shard_name TEXT
             );
             CREATE INDEX IF NOT EXISTS events_at ON events(at_ms);
             CREATE TABLE IF NOT EXISTS contracts (
                 id INTEGER PRIMARY KEY,
                 contract_id TEXT NOT NULL,
                 player TEXT NOT NULL DEFAULT '',
                 channel TEXT,
                 title TEXT NOT NULL,
                 giver_name TEXT NOT NULL,
                 first_seen_ms INTEGER NOT NULL,
                 last_seen_ms INTEGER NOT NULL,
                 UNIQUE (contract_id, player)
             );
             CREATE TABLE IF NOT EXISTS writer (
                 id INTEGER PRIMARY KEY CHECK (id = 1),
                 owner TEXT NOT NULL,
                 app TEXT NOT NULL,
                 heartbeat_ms INTEGER NOT NULL
             );
             COMMIT;",
        )?;
    }
    if version < 2 {
        // v2: numeric/detail columns for new event kinds, and per-minute samples.
        if !has_column(conn, "events", "value")? {
            conn.execute("ALTER TABLE events ADD COLUMN value INTEGER", [])?;
        }
        if !has_column(conn, "events", "detail")? {
            conn.execute("ALTER TABLE events ADD COLUMN detail TEXT", [])?;
        }
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS samples (
                 id INTEGER PRIMARY KEY,
                 start_ms INTEGER NOT NULL,
                 end_ms INTEGER NOT NULL,
                 player TEXT,
                 channel TEXT,
                 shard_id TEXT,
                 shard_name TEXT,
                 vehicle TEXT,
                 distance_m REAL NOT NULL DEFAULT 0,
                 max_speed REAL NOT NULL DEFAULT 0,
                 max_g REAL NOT NULL DEFAULT 0,
                 fps_sum REAL NOT NULL DEFAULT 0,
                 fps_n INTEGER NOT NULL DEFAULT 0,
                 fps_min REAL,
                 ping_sum REAL NOT NULL DEFAULT 0,
                 ping_n INTEGER NOT NULL DEFAULT 0,
                 ping_max REAL NOT NULL DEFAULT 0,
                 loss_sum REAL NOT NULL DEFAULT 0,
                 loss_n INTEGER NOT NULL DEFAULT 0,
                 loss_max REAL NOT NULL DEFAULT 0,
                 hitches INTEGER NOT NULL DEFAULT 0,
                 hull_lost INTEGER NOT NULL DEFAULT 0,
                 shield_collapses INTEGER NOT NULL DEFAULT 0,
                 decoys_used INTEGER NOT NULL DEFAULT 0,
                 noise_used INTEGER NOT NULL DEFAULT 0,
                 open INTEGER NOT NULL DEFAULT 0
             );
             CREATE INDEX IF NOT EXISTS samples_start ON samples(start_ms);",
        )?;
    }
    if version < 3 {
        // v3: the build (branch and P4 change from build_manifest.id) each row was recorded on.
        for table in ["intervals", "events", "samples", "contracts"] {
            for column in ["branch", "p4_change"] {
                if !has_column(conn, table, column)? {
                    conn.execute(&format!("ALTER TABLE {table} ADD COLUMN {column} TEXT"), [])?;
                }
            }
        }
    }
    if version < 4 {
        // v4: fuel, altitude, heart rate and client performance in samples; contract progress and outcome.
        for (column, ty) in SAMPLE_V4_COLUMNS {
            if !has_column(conn, "samples", column)? {
                conn.execute(&format!("ALTER TABLE samples ADD COLUMN {column} {ty}"), [])?;
            }
        }
        for (column, ty) in [("objectives_done", "INTEGER"), ("objectives_total", "INTEGER"), ("ends_at_ms", "INTEGER"), ("outcome", "TEXT")] {
            if !has_column(conn, "contracts", column)? {
                conn.execute(&format!("ALTER TABLE contracts ADD COLUMN {column} {ty}"), [])?;
            }
        }
    }
    // Never lower the version: an older app opening a newer database must not make it look unmigrated.
    if version < 5 {
        // v5: events parsed from the game's Game.log. A line is identified by (time, kind, hash) so that reading it
        // again after a restart or a change of recorder does not record it twice.
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS log_events (
                 id INTEGER PRIMARY KEY,
                 kind TEXT NOT NULL,
                 at_ms INTEGER NOT NULL,
                 player TEXT,
                 channel TEXT,
                 branch TEXT,
                 p4_change TEXT,
                 subject TEXT,
                 target TEXT,
                 item TEXT,
                 zone TEXT,
                 state TEXT,
                 ref_id TEXT,
                 detail TEXT,
                 location TEXT,
                 vehicle TEXT,
                 shard_id TEXT,
                 shard_name TEXT,
                 line_hash INTEGER NOT NULL
             );
             CREATE UNIQUE INDEX IF NOT EXISTS log_events_line ON log_events(at_ms, kind, line_hash);
             CREATE INDEX IF NOT EXISTS log_events_kind_at ON log_events(kind, at_ms);",
        )?;
    }
    if version < 6 {
        // v6: why each aUEC change happened (from Game.log, or inferred), and the log mission a contract matched.
        for (table, column) in [
            ("events", "category"),
            ("events", "source"),
            ("events", "label"),
            ("events", "ref_id"),
            ("contracts", "mission_id"),
        ] {
            if !has_column(conn, table, column)? {
                conn.execute(&format!("ALTER TABLE {table} ADD COLUMN {column} TEXT"), [])?;
            }
        }
    }
    if version < 7 {
        // v7: per-minute aggregates of continuous readings, keyed by metric name so new metrics need no schema change.
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS metrics (
                 id INTEGER PRIMARY KEY,
                 start_ms INTEGER NOT NULL,
                 end_ms INTEGER NOT NULL,
                 player TEXT,
                 channel TEXT,
                 branch TEXT,
                 p4_change TEXT,
                 metric TEXT NOT NULL,
                 vehicle TEXT,
                 n INTEGER NOT NULL DEFAULT 0,
                 sum REAL NOT NULL DEFAULT 0,
                 min REAL NOT NULL DEFAULT 0,
                 max REAL NOT NULL DEFAULT 0,
                 open INTEGER NOT NULL DEFAULT 0
             );
             CREATE INDEX IF NOT EXISTS metrics_metric_start ON metrics(metric, start_ms);",
        )?;
    }
    if version < 8 {
        // v8: account wipes the player records by hand. They break time-range stats per player and backend.
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS wipes (
                 id INTEGER PRIMARY KEY,
                 player TEXT NOT NULL,
                 backend TEXT NOT NULL,
                 at_ms INTEGER NOT NULL,
                 auec INTEGER NOT NULL DEFAULT 0,
                 rep INTEGER NOT NULL DEFAULT 0,
                 blueprints INTEGER NOT NULL DEFAULT 0,
                 created_ms INTEGER NOT NULL DEFAULT 0
             );
             CREATE INDEX IF NOT EXISTS wipes_player_backend_at ON wipes(player, backend, at_ms);",
        )?;
    }
    if version < SCHEMA_VERSION {
        conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    }
    Ok(())
}

/// Sample columns added in schema v4. Counters default to 0; the minimum frame rate may be absent.
const SAMPLE_V4_COLUMNS: [(&str, &str); 18] = [
    ("hydrogen_used", "REAL NOT NULL DEFAULT 0"),
    ("quantum_fuel_used", "REAL NOT NULL DEFAULT 0"),
    ("speed_sum", "REAL NOT NULL DEFAULT 0"),
    ("speed_n", "INTEGER NOT NULL DEFAULT 0"),
    ("max_altitude", "REAL NOT NULL DEFAULT 0"),
    ("heart_sum", "REAL NOT NULL DEFAULT 0"),
    ("heart_n", "INTEGER NOT NULL DEFAULT 0"),
    ("max_heart", "REAL NOT NULL DEFAULT 0"),
    ("cperf_n", "INTEGER NOT NULL DEFAULT 0"),
    ("cfps_sum", "REAL NOT NULL DEFAULT 0"),
    ("cfps_min", "REAL"),
    ("frame_ms_sum", "REAL NOT NULL DEFAULT 0"),
    ("frame_ms_max", "REAL NOT NULL DEFAULT 0"),
    ("main_ms_sum", "REAL NOT NULL DEFAULT 0"),
    ("render_ms_sum", "REAL NOT NULL DEFAULT 0"),
    ("gpu_ms_sum", "REAL NOT NULL DEFAULT 0"),
    ("vram_max_mb", "REAL NOT NULL DEFAULT 0"),
    ("vram_budget_mb", "REAL NOT NULL DEFAULT 0"),
];

/// Opens (creating if needed) the database for reading and writing.
pub fn open(path: &Path) -> Result<Connection, String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let conn = Connection::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    // A database written by a newer app is never touched: migrating or writing to it could break that app.
    let version: i32 = conn
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if version > SCHEMA_VERSION {
        return Err(newer_schema_message(path, version));
    }
    configure(&conn).and_then(|_| migrate(&conn)).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(conn)
}

fn newer_schema_message(path: &Path, version: i32) -> String {
    format!(
        "{} uses schema v{version}, newer than this app supports (v{SCHEMA_VERSION}). Recording is off to protect it;          history can still be viewed, or pick another database path.",
        path.display()
    )
}

pub struct SqliteSink {
    pub(crate) conn: Connection,
}

impl SqliteSink {
    pub fn new(conn: Connection) -> Self {
        Self { conn }
    }
}

impl Sink for SqliteSink {
    fn write_metric(&mut self, id: Option<i64>, m: &MetricRow, open: bool) -> Option<i64> {
        let result = match id {
            None => self
                .conn
                .execute(
                    "INSERT INTO metrics (start_ms, end_ms, player, channel, branch, p4_change, metric, vehicle, n, sum,
                         min, max, open)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                    params![
                        m.start_ms, m.end_ms, m.player, m.channel, m.branch, m.p4_change, m.metric, m.vehicle, m.n,
                        m.sum, m.min, m.max, open as i32
                    ],
                )
                .map(|_| self.conn.last_insert_rowid()),
            Some(id) => self
                .conn
                .execute(
                    "UPDATE metrics SET end_ms = ?2, n = ?3, sum = ?4, min = ?5, max = ?6, open = ?7 WHERE id = ?1",
                    params![id, m.end_ms, m.n, m.sum, m.min, m.max, open as i32],
                )
                .map(|_| id),
        };
        match result {
            Ok(id) => Some(id),
            Err(e) => {
                log::warn!("stats: could not write metric {}: {e}", m.metric);
                id
            }
        }
    }

    fn open_interval(&mut self, row: &IntervalRow) -> Option<i64> {
        let result = self.conn.execute(
            "INSERT INTO intervals (kind, key, label, detail, player, channel, branch, p4_change, start_ms, end_ms, open)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9, 1)",
            params![
                row.kind, row.key, row.label, row.detail, row.player, row.channel, row.branch, row.p4_change,
                row.start_ms
            ],
        );
        match result {
            Ok(_) => Some(self.conn.last_insert_rowid()),
            Err(e) => {
                log::warn!("stats: could not open {} interval: {e}", row.kind);
                None
            }
        }
    }

    fn update_interval(&mut self, id: i64, end_ms: i64, open: bool) {
        if let Err(e) = self.conn.execute(
            "UPDATE intervals SET end_ms = ?2, open = ?3 WHERE id = ?1",
            params![id, end_ms, open as i32],
        ) {
            log::warn!("stats: could not update interval {id}: {e}");
        }
    }

    fn record_event(&mut self, e: &EventRow) {
        if let Err(err) = self.conn.execute(
            "INSERT INTO events (kind, at_ms, player, channel, branch, p4_change, location, vehicle, shard_id, shard_name,
                 value, detail)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                e.kind.as_str(), e.at_ms, e.player, e.channel, e.branch, e.p4_change, e.location, e.vehicle,
                e.shard_id, e.shard_name, e.value, e.detail
            ],
        ) {
            log::warn!("stats: could not record event: {err}");
        }
    }

    fn write_sample(&mut self, id: Option<i64>, s: &SampleRow, open: bool) -> Option<i64> {
        use rusqlite::types::Value as V;
        let real = |v: f64| V::Real(v);
        let int = |v: i64| V::Integer(v);
        // Everything that changes as the sample grows; the identity columns are only written on insert.
        let metrics: Vec<(&str, V)> = vec![
            ("end_ms", int(s.end_ms)),
            ("distance_m", real(s.distance_m)),
            ("max_speed", real(s.max_speed)),
            ("max_g", real(s.max_g)),
            ("fps_sum", real(s.fps_sum)),
            ("fps_n", int(s.fps_n)),
            ("fps_min", s.fps_min.map_or(V::Null, real)),
            ("ping_sum", real(s.ping_sum)),
            ("ping_n", int(s.ping_n)),
            ("ping_max", real(s.ping_max)),
            ("loss_sum", real(s.loss_sum)),
            ("loss_n", int(s.loss_n)),
            ("loss_max", real(s.loss_max)),
            ("hitches", int(s.hitches)),
            ("hull_lost", int(s.hull_lost)),
            ("shield_collapses", int(s.shield_collapses)),
            ("decoys_used", int(s.decoys_used)),
            ("noise_used", int(s.noise_used)),
            ("hydrogen_used", real(s.hydrogen_used)),
            ("quantum_fuel_used", real(s.quantum_fuel_used)),
            ("speed_sum", real(s.speed_sum)),
            ("speed_n", int(s.speed_n)),
            ("max_altitude", real(s.max_altitude)),
            ("heart_sum", real(s.heart_sum)),
            ("heart_n", int(s.heart_n)),
            ("max_heart", real(s.max_heart)),
            ("cperf_n", int(s.cperf_n)),
            ("cfps_sum", real(s.cfps_sum)),
            ("cfps_min", s.cfps_min.map_or(V::Null, real)),
            ("frame_ms_sum", real(s.frame_ms_sum)),
            ("frame_ms_max", real(s.frame_ms_max)),
            ("main_ms_sum", real(s.main_ms_sum)),
            ("render_ms_sum", real(s.render_ms_sum)),
            ("gpu_ms_sum", real(s.gpu_ms_sum)),
            ("vram_max_mb", real(s.vram_max_mb)),
            ("vram_budget_mb", real(s.vram_budget_mb)),
        ];
        let text = |v: &Option<String>| v.clone().map_or(V::Null, V::Text);
        let result = match id {
            None => {
                let identity: Vec<(&str, V)> = vec![
                    ("start_ms", int(s.start_ms)),
                    ("player", text(&s.player)),
                    ("channel", text(&s.channel)),
                    ("branch", text(&s.branch)),
                    ("p4_change", text(&s.p4_change)),
                    ("shard_id", text(&s.shard_id)),
                    ("shard_name", text(&s.shard_name)),
                    ("vehicle", text(&s.vehicle)),
                ];
                let columns: Vec<(&str, V)> =
                    identity.into_iter().chain(metrics).chain([("open", int(i64::from(open)))]).collect();
                let names = columns.iter().map(|c| c.0).collect::<Vec<_>>().join(", ");
                let marks = vec!["?"; columns.len()].join(", ");
                self.conn
                    .execute(
                        &format!("INSERT INTO samples ({names}) VALUES ({marks})"),
                        rusqlite::params_from_iter(columns.into_iter().map(|c| c.1)),
                    )
                    .map(|_| self.conn.last_insert_rowid())
            }
            Some(id) => {
                let columns: Vec<(&str, V)> = metrics.into_iter().chain([("open", int(i64::from(open)))]).collect();
                let assignments = columns.iter().map(|c| format!("{} = ?", c.0)).collect::<Vec<_>>().join(", ");
                self.conn
                    .execute(
                        &format!("UPDATE samples SET {assignments} WHERE id = ?"),
                        rusqlite::params_from_iter(columns.into_iter().map(|c| c.1).chain([int(id)])),
                    )
                    .map(|_| id)
            }
        };
        match result {
            Ok(id) => Some(id),
            Err(e) => {
                log::warn!("stats: could not write sample: {e}");
                id
            }
        }
    }

    fn touch_contract(&mut self, c: &ContractRow, seen_ms: i64) {
        if let Err(e) = self.conn.execute(
            "INSERT INTO contracts (contract_id, player, channel, branch, p4_change, title, giver_name, first_seen_ms,
                 last_seen_ms, objectives_done, objectives_total, ends_at_ms, outcome)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8, ?9, ?10, ?11, ?12)
             ON CONFLICT (contract_id, player) DO UPDATE SET
                 title = excluded.title,
                 giver_name = excluded.giver_name,
                 last_seen_ms = MAX(last_seen_ms, excluded.last_seen_ms),
                 objectives_done = excluded.objectives_done,
                 objectives_total = excluded.objectives_total,
                 ends_at_ms = excluded.ends_at_ms,
                 outcome = excluded.outcome",
            params![
                c.id, c.player.clone().unwrap_or_default(), c.channel, c.branch, c.p4_change, c.title, c.giver_name,
                seen_ms, c.objectives_completed, c.objectives_total, c.ends_at_ms, c.outcome
            ],
        ) {
            log::warn!("stats: could not record contract {}: {e}", c.id);
        }
    }
}

/// Who holds the writer lease, if anyone.
pub fn lease_holder(conn: &Connection) -> rusqlite::Result<Option<(String, String, i64)>> {
    conn.query_row("SELECT owner, app, heartbeat_ms FROM writer WHERE id = 1", [], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?))
    })
    .optional()
}

/// Takes or refreshes the lease for `owner`. Must run inside the caller's write transaction.
/// Returns whether `owner` holds the lease afterwards.
pub fn claim_lease(conn: &Connection, owner: &str, app: &str, now: i64) -> rusqlite::Result<bool> {
    let held = match lease_holder(conn)? {
        None => true,
        Some((current, _, heartbeat)) => current == owner || now - heartbeat > LEASE_STALE_MS,
    };
    if held {
        conn.execute(
            "INSERT INTO writer (id, owner, app, heartbeat_ms) VALUES (1, ?1, ?2, ?3)
             ON CONFLICT (id) DO UPDATE SET owner = ?1, app = ?2, heartbeat_ms = ?3",
            params![owner, app, now],
        )?;
    }
    Ok(held)
}

pub fn release_lease(conn: &Connection, owner: &str) {
    if let Err(e) = conn.execute("DELETE FROM writer WHERE id = 1 AND owner = ?1", params![owner]) {
        log::warn!("stats: could not release the writer lease: {e}");
    }
}

/// Closes intervals left open by a crashed writer; their end is the last heartbeat.
pub fn recover_open(conn: &Connection) -> rusqlite::Result<usize> {
    Ok(conn.execute("UPDATE intervals SET open = 0 WHERE open = 1", [])?
        + conn.execute("UPDATE samples SET open = 0 WHERE open = 1", [])?
        + conn.execute("UPDATE metrics SET open = 0 WHERE open = 1", [])?)
}

/// Deletes everything older than `days`. Returns the number of rows removed.
pub fn purge_older_than(conn: &Connection, days: u32, now: i64) -> rusqlite::Result<usize> {
    if days == 0 {
        return Ok(0);
    }
    let cutoff = now - i64::from(days) * DAY_MS;
    let mut removed = conn.execute("DELETE FROM intervals WHERE end_ms < ?1 AND open = 0", params![cutoff])?;
    removed += conn.execute("DELETE FROM samples WHERE end_ms < ?1 AND open = 0", params![cutoff])?;
    removed += conn.execute("DELETE FROM metrics WHERE end_ms < ?1 AND open = 0", params![cutoff])?;
    removed += conn.execute("DELETE FROM events WHERE at_ms < ?1", params![cutoff])?;
    removed += conn.execute("DELETE FROM contracts WHERE last_seen_ms < ?1", params![cutoff])?;
    removed += conn.execute("DELETE FROM log_events WHERE at_ms < ?1", params![cutoff])?;
    Ok(removed)
}

/// Stores a Game.log event tagged with `context`. Returns false when the same line was already recorded.
pub fn record_log_event(conn: &Connection, e: &LogEvent, context: &LogContext) -> rusqlite::Result<bool> {
    let added = conn.execute(
        "INSERT OR IGNORE INTO log_events (kind, at_ms, player, channel, branch, p4_change, subject, target, item, zone,
             state, ref_id, detail, location, vehicle, shard_id, shard_name, line_hash)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)",
        params![
            e.kind, e.at_ms, context.player, context.channel, context.branch, context.p4_change, e.subject, e.target,
            e.item, e.zone, e.state, e.ref_id, e.detail, context.location, context.vehicle, context.shard_id,
            context.shard_name, e.line_hash
        ],
    )?;
    Ok(added > 0)
}

/// How a mission ended according to the log, or `None` when the log doesn't say clearly (`ENDED`, `Deactivate`).
/// The server's `MissionEnded` state wins over the client's `EndMission` completion type.
fn log_outcome(mission_end: Option<&str>, mission_result: Option<&str>) -> Option<&'static str> {
    let from_end = mission_end.and_then(|s| match s {
        "completed" => Some("completed"),
        "failed" => Some("failed"),
        "expired" => Some("expired"),
        "abandoned" | "withdrawn" => Some("abandoned"),
        _ => None,
    });
    from_end.or_else(|| {
        mission_result.and_then(|s| match s {
            "complete" => Some("completed"),
            "abandon" => Some("abandoned"),
            "fail" => Some("failed"),
            _ => None,
        })
    })
}

/// The title without its trailing `[175 Rep]`, `[BP]` and `*` markers, so the telemetry's contract title and the
/// log's notification title compare equal.
fn plain_title(title: &str) -> String {
    let mut t = title.trim().trim_end_matches('*').trim_end();
    while t.ends_with(']') {
        match t.rfind('[') {
            Some(at) => t = t[..at].trim_end(),
            None => break,
        }
    }
    t.to_string()
}

/// A contract's end in the log is logged within this long after the telemetry stopped tracking it.
const LOG_END_AFTER_MS: i64 = 120_000;
/// ... and at most this long before the telemetry first saw it tracked.
const LOG_END_BEFORE_MS: i64 = 5_000;

/// Settles contracts the telemetry left without a reliable outcome (`dropped`, or still open) using the log's mission
/// results. The telemetry's contract id is not the log's mission id, so a contract is matched by title and time: the
/// mission was accepted under that title no later than the contract was last seen, and ended within a short window
/// of when tracking stopped. A completed contract has all its objectives counted done. Returns the rows changed.
pub fn reconcile_contract_outcomes(conn: &Connection) -> rusqlite::Result<usize> {
    struct Mission {
        id: String,
        title: String,
        player: Option<String>,
        accepted_ms: i64,
        ended_ms: i64,
        outcome: &'static str,
    }
    let mut missions: Vec<Mission> = Vec::new();
    {
        let mut ends = conn.prepare(
            "SELECT ref_id, kind, state, at_ms FROM log_events
             WHERE kind IN ('mission_end', 'mission_result') AND ref_id IS NOT NULL ORDER BY at_ms",
        )?;
        let mut by_id: std::collections::HashMap<String, (Option<String>, Option<String>, i64)> = Default::default();
        for row in ends.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?, r.get::<_, i64>(3)?))
        })? {
            let (id, kind, state, at) = row?;
            let entry = by_id.entry(id).or_insert((None, None, at));
            if kind == "mission_end" { entry.0 = state } else { entry.1 = state }
            entry.2 = entry.2.min(at);
        }
        let mut accepted = conn.prepare(
            "SELECT ref_id, subject, player, MIN(at_ms) FROM log_events
             WHERE kind = 'contract_accepted' AND ref_id IS NOT NULL AND subject IS NOT NULL GROUP BY ref_id",
        )?;
        for row in accepted.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?, r.get::<_, i64>(3)?))
        })? {
            let (id, title, player, at) = row?;
            let Some((end, result, ended_ms)) = by_id.get(&id) else { continue };
            if let Some(outcome) = log_outcome(end.as_deref(), result.as_deref()) {
                missions.push(Mission {
                    id,
                    title: plain_title(&title),
                    player,
                    accepted_ms: at,
                    ended_ms: *ended_ms,
                    outcome,
                });
            }
        }
    }
    if missions.is_empty() {
        return Ok(0);
    }

    let mut contracts = conn.prepare(
        "SELECT id, title, player, first_seen_ms, last_seen_ms, outcome, objectives_total, objectives_done, mission_id
         FROM contracts ORDER BY first_seen_ms",
    )?;
    let rows = contracts
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, i64>(4)?,
                r.get::<_, Option<String>>(5)?,
                r.get::<_, Option<i64>>(6)?,
                r.get::<_, Option<i64>>(7)?,
                r.get::<_, Option<String>>(8)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    let mut claimed = vec![false; missions.len()];
    let mut changed = 0;
    for (id, title, player, first, last, outcome, total, done, mission_id) in rows {
        let title = plain_title(&title);
        let best = missions
            .iter()
            .enumerate()
            .filter(|(i, m)| {
                !claimed[*i]
                    && m.title == title
                    && m.accepted_ms <= last
                    && m.ended_ms >= first - LOG_END_BEFORE_MS
                    && m.ended_ms <= last + LOG_END_AFTER_MS
                    && m.player.as_deref().is_none_or(|p| player.is_empty() || p == player)
            })
            .min_by_key(|(_, m)| (m.ended_ms - last).abs());
        let Some((i, m)) = best else { continue };
        // Contracts already settled still own their mission, so a later contract with the same title can't take it.
        claimed[i] = true;
        if !matches!(outcome.as_deref(), None | Some("dropped")) {
            // Already settled (by the telemetry); only remember which mission it was.
            if mission_id.as_deref() != Some(m.id.as_str()) {
                conn.execute("UPDATE contracts SET mission_id = ?2 WHERE id = ?1", params![id, m.id])?;
            }
            continue;
        }
        let done_now = if m.outcome == "completed" { total.or(done) } else { done };
        if outcome.as_deref() != Some(m.outcome) || done_now != done || mission_id.as_deref() != Some(m.id.as_str()) {
            conn.execute(
                "UPDATE contracts SET outcome = ?2, objectives_done = ?3, mission_id = ?4 WHERE id = ?1",
                params![id, m.outcome, done_now, m.id],
            )?;
            changed += 1;
        }
    }
    Ok(changed)
}

/// Deletes recorded history. Intervals and samples still open (being recorded right now) are kept.
pub fn clear_history(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "DELETE FROM intervals WHERE open = 0; DELETE FROM samples WHERE open = 0; DELETE FROM metrics WHERE open = 0;
         DELETE FROM events; DELETE FROM contracts; DELETE FROM log_events;",
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::model::EventKind;

    pub fn temp_db(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sc-stats-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("stats.db")
    }

    #[test]
    fn a_newer_schema_is_refused_and_left_untouched() {
        let dir = std::env::temp_dir().join(format!("scdh-newer-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("stats.db");
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch("CREATE TABLE future (x INTEGER); PRAGMA user_version = 99;").unwrap();
        }
        let err = open(&path).unwrap_err();
        assert!(err.contains("v99"), "{err}");
        let conn = Connection::open(&path).unwrap();
        let version: i32 = conn.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
        assert_eq!(version, 99, "must not be migrated or downgraded");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn migrates_and_is_idempotent() {
        let path = temp_db("migrate");
        drop(open(&path).unwrap());
        let conn = open(&path).unwrap();
        let version: i32 = conn.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn upgrades_a_v1_database_and_stores_samples() {
        let path = temp_db("v1_upgrade");
        drop(open(&path).unwrap());
        {
            // Turn a fresh database back into a v1 one.
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(
                "DROP TABLE samples; ALTER TABLE events DROP COLUMN value; ALTER TABLE events DROP COLUMN detail;
                 INSERT INTO events (kind, at_ms) VALUES ('dead', 5);
                 PRAGMA user_version = 1;",
            )
            .unwrap();
        }
        let conn = open(&path).unwrap();
        let kept: i64 = conn.query_row("SELECT COUNT(*) FROM events", [], |r| r.get(0)).unwrap();
        assert_eq!(kept, 1, "existing rows survive");
        let version: i32 = conn.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        drop(conn);
        drop(open(&path).unwrap()); // upgrading twice is harmless

        let mut sink = SqliteSink::new(open(&path).unwrap());
        let mut sample = SampleRow { start_ms: 1_000, end_ms: 1_000, vehicle: Some("A_1".into()), ..Default::default() };
        let id = sink.write_sample(None, &sample, true);
        sample.end_ms = 5_000;
        sample.distance_m = 12.5;
        assert_eq!(sink.write_sample(id, &sample, true), id, "updates keep the row id");
        let (end, open_flag): (i64, i32) =
            sink.conn.query_row("SELECT end_ms, open FROM samples", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!((end, open_flag), (5_000, 1));
        assert_eq!(recover_open(&sink.conn).unwrap(), 1, "a crashed writer's open sample is closed");
        assert_eq!(purge_older_than(&sink.conn, 1, 1_000 + 2 * DAY_MS).unwrap(), 2, "old samples and events are purged");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn upgrades_a_v2_database_with_build_columns() {
        let path = temp_db("v2_upgrade");
        drop(open(&path).unwrap());
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(
                "ALTER TABLE intervals DROP COLUMN branch; ALTER TABLE intervals DROP COLUMN p4_change;
                 ALTER TABLE events DROP COLUMN branch; ALTER TABLE events DROP COLUMN p4_change;
                 ALTER TABLE samples DROP COLUMN branch; ALTER TABLE samples DROP COLUMN p4_change;
                 ALTER TABLE contracts DROP COLUMN branch; ALTER TABLE contracts DROP COLUMN p4_change;
                 INSERT INTO events (kind, at_ms) VALUES ('dead', 5);
                 PRAGMA user_version = 2;",
            )
            .unwrap();
        }
        let conn = open(&path).unwrap();
        for table in ["intervals", "events", "samples", "contracts"] {
            assert!(has_column(&conn, table, "branch").unwrap() && has_column(&conn, table, "p4_change").unwrap());
        }
        let kept: i64 = conn.query_row("SELECT COUNT(*) FROM events", [], |r| r.get(0)).unwrap();
        assert_eq!(kept, 1, "existing rows survive");
        let version: i32 = conn.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn upgrades_a_v4_database_and_records_log_events_once() {
        let path = temp_db("v4_upgrade");
        drop(open(&path).unwrap());
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch("DROP TABLE log_events; INSERT INTO events (kind, at_ms) VALUES ('dead', 5); PRAGMA user_version = 4;")
                .unwrap();
        }
        let conn = open(&path).unwrap();
        let version: i32 = conn.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
        assert_eq!(version, SCHEMA_VERSION);

        let event = LogEvent {
            at_ms: 2_000,
            kind: "kill",
            subject: Some("NPC".into()),
            target: Some("K".into()),
            line_hash: 42,
            ..Default::default()
        };
        let context = LogContext { player: Some("K".into()), location: Some("A > B".into()), ..Default::default() };
        assert!(record_log_event(&conn, &event, &context).unwrap());
        assert!(!record_log_event(&conn, &event, &context).unwrap(), "the same line is recorded once");
        let other = LogEvent { line_hash: 43, ..event.clone() };
        assert!(record_log_event(&conn, &other, &context).unwrap(), "a different line at the same time is kept");

        let (subject, location): (String, String) = conn
            .query_row("SELECT subject, location FROM log_events WHERE line_hash = 42", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!((subject.as_str(), location.as_str()), ("NPC", "A > B"));

        assert_eq!(purge_older_than(&conn, 1, 10 * DAY_MS).unwrap(), 3, "old log events are purged with the rest");
        assert!(record_log_event(&conn, &event, &context).unwrap());
        clear_history(&conn).unwrap();
        let left: i64 = conn.query_row("SELECT COUNT(*) FROM log_events", [], |r| r.get(0)).unwrap();
        assert_eq!(left, 0);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn log_results_settle_dropped_contracts_by_title_and_time() {
        let path = temp_db("settle");
        let conn = open(&path).unwrap();
        // Telemetry contract ids differ from the log's mission ids; these mirror a real session.
        for (id, title, first, last, outcome, done, total) in [
            ("c8ef16de", "Missing: Qadir Brandis [50 Rep]", 1_797_671_848_069_i64, 1_797_671_990_136_i64, Some("dropped"), 1, 2),
            ("48c283cc", "Ship In Distress [300 Rep] [BP]", 1_797_668_601_578, 1_797_670_503_014, Some("dropped"), 0, 1),
            ("old", "Blackbox Recovery Request [200 Rep]", 1_797_647_697_330, 1_797_648_501_103, Some("dropped"), 1, 3),
            ("open", "Split-Location Recovery [100 Rep]", 1_797_681_498_410, 1_797_683_101_265, None, 0, 4),
        ] {
            conn.execute(
                "INSERT INTO contracts (contract_id, player, title, giver_name, first_seen_ms, last_seen_ms, outcome,
                     objectives_done, objectives_total) VALUES (?1, 'K', ?2, '', ?3, ?4, ?5, ?6, ?7)",
                params![id, title, first, last, outcome, done, total],
            )
            .unwrap();
        }
        let log = |kind: &str, at: i64, ref_id: &str, subject: Option<&str>, state: Option<&str>, hash: i64| {
            let e = LogEvent {
                at_ms: at,
                kind: match kind {
                    "contract_accepted" => "contract_accepted",
                    "mission_end" => "mission_end",
                    _ => "mission_result",
                },
                subject: subject.map(str::to_string),
                state: state.map(str::to_string),
                ref_id: Some(ref_id.to_string()),
                line_hash: hash,
                ..Default::default()
            };
            record_log_event(&conn, &e, &LogContext { player: Some("K".into()), ..Default::default() }).unwrap();
        };
        log("contract_accepted", 1_797_671_276_307, "3dd0f552", Some("Missing: Qadir Brandis"), None, 1);
        log("mission_end", 1_797_671_990_030, "3dd0f552", None, Some("completed"), 2);
        log("contract_accepted", 1_797_668_601_389, "58d64f75", Some("Ship In Distress"), None, 3);
        log("mission_result", 1_797_670_502_860, "58d64f75", None, Some("abandon"), 4);
        log("contract_accepted", 1_797_681_498_000, "9dace0b2", Some("Split-Location Recovery"), None, 5);

        assert_eq!(reconcile_contract_outcomes(&conn).unwrap(), 2);
        let row = |id: &str| -> (Option<String>, i64) {
            conn.query_row("SELECT outcome, objectives_done FROM contracts WHERE contract_id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))
                .unwrap()
        };
        assert_eq!(row("c8ef16de"), (Some("completed".into()), 2), "completed counts every objective done");
        let mission: Option<String> =
            conn.query_row("SELECT mission_id FROM contracts WHERE contract_id = 'c8ef16de'", [], |r| r.get(0)).unwrap();
        assert_eq!(mission.as_deref(), Some("3dd0f552"), "the matched mission is remembered, for payouts");
        assert_eq!(row("48c283cc"), (Some("abandoned".into()), 0), "abandoned is stated, objectives untouched");
        assert_eq!(row("old").0.as_deref(), Some("dropped"), "no log result, so it stays dropped");
        assert_eq!(row("open").0, None, "a mission still running stays open");
        assert_eq!(reconcile_contract_outcomes(&conn).unwrap(), 0, "idempotent");

        // The same title accepted twice must not give one mission to two contracts.
        conn.execute(
            "INSERT INTO contracts (contract_id, player, title, giver_name, first_seen_ms, last_seen_ms, outcome,
                 objectives_done, objectives_total) VALUES ('dup', 'K', 'Missing: Qadir Brandis [50 Rep]', '', ?1, ?2, 'dropped', 0, 2)",
            params![1_797_671_850_000_i64, 1_797_671_990_200_i64],
        )
        .unwrap();
        assert_eq!(reconcile_contract_outcomes(&conn).unwrap(), 0);
        assert_eq!(row("dup").0.as_deref(), Some("dropped"));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn plain_titles_drop_markers() {
        assert_eq!(plain_title("Ship In Distress [300 Rep] [BP]"), "Ship In Distress");
        assert_eq!(plain_title("Verified Bounty: X | VLRT (Solo)\u{a0} [50/100 Rep] [BP]*"), "Verified Bounty: X | VLRT (Solo)");
        assert_eq!(plain_title("Missing: Qadir Brandis"), "Missing: Qadir Brandis");
        assert_eq!(log_outcome(Some("ended"), Some("complete")), Some("completed"));
        assert_eq!(log_outcome(Some("ended"), Some("deactivate")), None);
        assert_eq!(log_outcome(Some("withdrawn"), Some("abandon")), Some("abandoned"));
    }

    #[test]
    fn upgrades_a_v5_database_with_money_columns() {
        let path = temp_db("v5_upgrade");
        drop(open(&path).unwrap());
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(
                "ALTER TABLE events DROP COLUMN category; ALTER TABLE events DROP COLUMN source;
                 ALTER TABLE events DROP COLUMN label; ALTER TABLE events DROP COLUMN ref_id;
                 ALTER TABLE contracts DROP COLUMN mission_id;
                 INSERT INTO events (kind, at_ms, value) VALUES ('uec', 5, -10); PRAGMA user_version = 5;",
            )
            .unwrap();
        }
        let conn = open(&path).unwrap();
        for (table, column) in [("events", "category"), ("events", "source"), ("events", "label"), ("events", "ref_id"), ("contracts", "mission_id")] {
            assert!(has_column(&conn, table, column).unwrap(), "{table}.{column}");
        }
        let category: Option<String> = conn.query_row("SELECT category FROM events", [], |r| r.get(0)).unwrap();
        assert_eq!(category, None, "existing rows are classified later, by the recorder");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn metrics_round_trip_recover_purge_and_upgrade_from_v6() {
        let path = temp_db("metrics");
        let mut sink = SqliteSink::new(open(&path).unwrap());
        let mut row = MetricRow { start_ms: 1_000, end_ms: 1_000, metric: "gravity".into(), n: 1, sum: 1.0, min: 1.0, max: 1.0, ..Default::default() };
        let id = sink.write_metric(None, &row, true).unwrap();
        row.end_ms = 5_000;
        row.n = 3;
        row.sum = 2.5;
        row.min = 0.5;
        assert_eq!(sink.write_metric(Some(id), &row, true), Some(id));
        let (n, sum, min, is_open): (i64, f64, f64, i32) = sink
            .conn
            .query_row("SELECT n, sum, min, open FROM metrics WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .unwrap();
        assert_eq!((n, sum, min, is_open), (3, 2.5, 0.5, 1));
        assert_eq!(recover_open(&sink.conn).unwrap(), 1, "a crash leaves the minute open; recovery closes it");
        assert_eq!(purge_older_than(&sink.conn, 1, 10 * DAY_MS).unwrap(), 1);
        sink.write_metric(None, &row, true);
        sink.write_metric(None, &row, false);
        clear_history(&sink.conn).unwrap();
        let left: i64 = sink.conn.query_row("SELECT COUNT(*) FROM metrics", [], |r| r.get(0)).unwrap();
        assert_eq!(left, 1, "clearing keeps what is being recorded right now");
        drop(sink);

        let conn = Connection::open(&path).unwrap();
        conn.execute_batch("DROP TABLE metrics; PRAGMA user_version = 6;").unwrap();
        drop(conn);
        let conn = open(&path).unwrap();
        conn.execute("INSERT INTO metrics (start_ms, end_ms, metric) VALUES (1, 2, 'x')", []).unwrap();
        let version: i32 = conn.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn lease_is_exclusive_until_stale_or_released() {
        let path = temp_db("lease");
        let a = open(&path).unwrap();
        let b = open(&path).unwrap();
        assert!(claim_lease(&a, "a", "app", 1_000).unwrap());
        assert!(!claim_lease(&b, "b", "other-instance", 2_000).unwrap(), "fresh lease blocks the other writer");
        assert!(claim_lease(&a, "a", "app", 10_000).unwrap(), "holder refreshes");
        assert!(!claim_lease(&b, "b", "other-instance", 10_000 + LEASE_STALE_MS).unwrap());
        assert!(claim_lease(&b, "b", "other-instance", 10_001 + LEASE_STALE_MS).unwrap(), "stale lease is taken over");
        assert_eq!(lease_holder(&a).unwrap().unwrap().1, "other-instance");
        release_lease(&b, "b");
        assert!(claim_lease(&a, "a", "app", 11_000 + LEASE_STALE_MS).unwrap(), "released lease is free at once");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn sink_round_trip_recovery_and_retention() {
        let path = temp_db("sink");
        let mut sink = SqliteSink::new(open(&path).unwrap());
        let id = sink
            .open_interval(&IntervalRow {
                kind: "running",
                key: "LIVE".into(),
                label: "Game running".into(),
                detail: None,
                player: None,
                channel: Some("LIVE".into()),
                branch: Some("sc-alpha-5.0.0".into()),
                p4_change: Some("13416434".into()),
                start_ms: 1_000,
            })
            .unwrap();
        let build: (Option<String>, Option<String>) = sink
            .conn
            .query_row("SELECT branch, p4_change FROM intervals WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!(build, (Some("sc-alpha-5.0.0".into()), Some("13416434".into())));
        sink.update_interval(id, 5_000, true);
        assert_eq!(recover_open(&sink.conn).unwrap(), 1);
        let (end, open): (i64, i32) =
            sink.conn.query_row("SELECT end_ms, open FROM intervals WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!((end, open), (5_000, 0), "crash recovery keeps the last heartbeat as the end");

        sink.record_event(&EventRow {
            kind: EventKind::Downed,
            at_ms: 2_000,
            player: Some("K".into()),
            channel: None,
            branch: None,
            p4_change: None,
            location: Some("A > B".into()),
            vehicle: None,
            shard_id: None,
            shard_name: None,
            value: None,
            detail: None,
        });
        let contract = ContractRow {
            id: "c".into(),
            title: "T".into(),
            giver_name: "G".into(),
            objectives_completed: 1,
            objectives_total: 3,
            ends_at_ms: 0,
            outcome: None,
            player: Some("K".into()),
            channel: None,
            branch: None,
            p4_change: None,
        };
        sink.touch_contract(&contract, 3_000);
        sink.touch_contract(&contract, 9_000);
        sink.touch_contract(&contract, 4_000);
        let (first, last): (i64, i64) = sink
            .conn
            .query_row("SELECT first_seen_ms, last_seen_ms FROM contracts", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!((first, last), (3_000, 9_000), "last seen never moves backwards");

        assert_eq!(purge_older_than(&sink.conn, 0, 10 * DAY_MS).unwrap(), 0, "0 days keeps everything");
        assert_eq!(purge_older_than(&sink.conn, 1, 10 * DAY_MS).unwrap(), 3);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
