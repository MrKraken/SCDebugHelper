//! Read-only range queries for the stats page. Durations are overlap with the requested range, in
//! milliseconds; intervals still open count up to their last heartbeat.

use crate::model::{FPS_BANDS, PATH_SEPARATOR};
use rusqlite::{Connection, OpenFlags, params};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

/// Most rows a table on the page can ask for (its selector offers 10, 25, 50 and 100).
pub const MAX_PAGE_ROWS: i64 = 100;

/// One table's rows, trimmed to what the page asked for, and how many there were before trimming.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Page<T> {
    pub rows: Vec<T>,
    pub total: i64,
}

impl<T> Default for Page<T> {
    fn default() -> Self {
        Self { rows: Vec::new(), total: 0 }
    }
}

pub(crate) fn clamp_rows(limit: i64) -> i64 {
    limit.clamp(1, MAX_PAGE_ROWS)
}

/// Runs `sql` (an ordered SELECT without LIMIT) and returns its first `limit` rows and how many rows it has in all.
pub(crate) fn paged<T, P: rusqlite::Params + Copy>(
    conn: &Connection,
    sql: &str,
    args: P,
    limit: i64,
    map: impl FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
) -> Result<Page<T>, String> {
    let total = conn.query_row(&format!("SELECT COUNT(*) FROM ({sql})"), args, |r| r.get(0)).map_err(err)?;
    let mut stmt = conn.prepare(&format!("{sql} LIMIT {}", clamp_rows(limit))).map_err(err)?;
    let rows = stmt.query_map(args, map).map_err(err)?.collect::<Result<_, _>>().map_err(err)?;
    Ok(Page { rows, total })
}

/// The tables the page lists from the database, each fetched on its own so it can be trimmed to a chosen size.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "table", rename_all = "snake_case")]
pub enum TableRequest {
    /// Downed, dead and respawn events.
    Deaths,
    /// Missions from Game.log (schema v9; tracked contracts before that).
    Contracts {
        /// Only this mission giver's contracts (blank is the unnamed giver).
        #[serde(default)]
        giver: Option<String>,
    },
    /// Telemetry tracking stints that could not be matched to one Game.log mission (schema v9).
    UnmatchedTracks,
    Blueprints,
    /// Kills, vehicle losses, missions and blueprint awards from Game.log.
    GameEvents,
    Sessions,
    /// Contracts accepted, by title, from Game.log.
    AcceptedContracts,
    /// Armour, undersuits and backpacks by time worn (schema v10).
    Armour,
    /// Weapons and tools by time in hand or time equipped (schema v10).
    Weapons {
        #[serde(default)]
        sort: crate::gear::WeaponSort,
        #[serde(default = "yes")]
        descending: bool,
    },
}

fn yes() -> bool {
    true
}

/// One page of the table `request` names, as JSON (the shape depends on the table).
pub fn table_page(path: &Path, q: &Query, request: &TableRequest, limit: i64) -> Result<serde_json::Value, String> {
    fn json<T: Serialize>(page: Result<Page<T>, String>) -> Result<serde_json::Value, String> {
        serde_json::to_value(page?).map_err(|e| e.to_string())
    }
    let empty = || json(Ok(Page::<()>::default()));
    let Some(conn) = open_read(path)? else { return empty() };
    let version = schema_version(&conn);
    let q = &with_schema(&conn, q);
    match request {
        TableRequest::Deaths => json(death_events(&conn, q, limit)),
        TableRequest::Contracts { giver } => json(contract_list(&conn, q, giver.as_deref(), limit)),
        TableRequest::UnmatchedTracks if version < 9 => empty(),
        TableRequest::UnmatchedTracks => json(unmatched_tracks(&conn, q, limit)),
        TableRequest::Armour | TableRequest::Weapons { .. } if version < 10 => empty(),
        TableRequest::Armour => json(crate::gear::armour_list(&conn, q, limit)),
        TableRequest::Weapons { sort, descending } => json(crate::gear::weapon_list(&conn, q, *sort, *descending, limit)),
        // Game.log events only exist once a recorder has upgraded the database to schema v5.
        _ if version < 5 => empty(),
        TableRequest::Blueprints => json(crate::log_query::blueprint_list(&conn, q, limit)),
        TableRequest::GameEvents => json(crate::log_query::recent_events(&conn, q, limit)),
        TableRequest::Sessions => json(crate::log_query::session_list(&conn, q, limit)),
        TableRequest::AcceptedContracts => json(crate::log_query::accepted_contracts(&conn, q, limit)),
    }
}

/// What the ship table can be ordered by.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShipSort {
    Label,
    #[default]
    Seated,
    Distance,
    TopSpeed,
    AvgSpeed,
    MaxG,
    MaxAltitude,
    Fuel,
}

impl ShipSort {
    fn compare(self, a: &ShipVehicle, b: &ShipVehicle) -> std::cmp::Ordering {
        let num = |v: &ShipVehicle| match self {
            Self::Label => 0.0,
            Self::Seated => v.seated_ms as f64,
            Self::Distance => v.distance_m,
            Self::TopSpeed => v.top_speed,
            Self::AvgSpeed => v.avg_speed,
            Self::MaxG => v.max_g,
            Self::MaxAltitude => v.max_altitude,
            Self::Fuel => v.hydrogen_used + v.quantum_fuel_used,
        };
        match self {
            Self::Label => a.label.to_lowercase().cmp(&b.label.to_lowercase()),
            _ => num(a).total_cmp(&num(b)),
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Query {
    pub from_ms: i64,
    pub to_ms: i64,
    /// Only rows recorded on this channel (e.g. `LIVE`).
    #[serde(default)]
    pub channel: Option<String>,
    /// Only rows whose channel is blank or not one of LIVE, PTU, EPTU, TECH-PREVIEW. Ignored when `channel` is set.
    #[serde(default)]
    pub channel_other: bool,
    /// Only rows on one of these channels (e.g. `PTU` and `EPTU`). Ignored when `channel` is set.
    #[serde(default)]
    pub channels: Vec<String>,
    #[serde(default)]
    pub player: Option<String>,
    /// Only rows recorded on this build branch (e.g. `sc-alpha-5.0.0`).
    #[serde(default)]
    pub branch: Option<String>,
    /// Keep rows from before a recorded wipe. By default each flagged category starts at the player's latest
    /// wipe on that backend (inside the range).
    #[serde(default)]
    pub include_pre_wipe: bool,
    /// Set by `summary` for databases older than schema v3, which have no `branch` column.
    #[serde(skip)]
    no_build_columns: bool,
    /// Set by `summary` for databases older than schema v8, which have no `wipes` table.
    #[serde(skip)]
    no_wipes: bool,
    /// Set by `summary` to build one backend's aUEC breakdown (`LIVE` or `PTU`).
    #[serde(skip)]
    backend_only: Option<&'static str>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Entry {
    pub key: String,
    pub label: String,
    pub ms: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct LocationEntry {
    /// Display names, outermost first.
    pub path: Vec<String>,
    pub ms: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct VehicleEntry {
    /// Raw vehicle name including the entity id: one per spawned instance.
    pub key: String,
    pub label: String,
    pub class: String,
    pub role: Option<String>,
    pub ms: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct EventEntry {
    pub kind: String,
    pub at_ms: i64,
    pub player: Option<String>,
    pub channel: Option<String>,
    pub location: Option<String>,
    pub vehicle: Option<String>,
    pub shard_id: Option<String>,
    pub shard_name: Option<String>,
}

/// One mission from Game.log (schema v9), or one tracked contract from an older database that has no missions yet.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ContractEntry {
    /// The log's mission id; `None` for a tracked contract no mission was matched to (before schema v9).
    pub mission_id: Option<String>,
    pub title: String,
    /// From the telemetry, when it tracked the mission; `None` otherwise (the log doesn't name givers).
    pub giver_name: Option<String>,
    pub player: Option<String>,
    pub channel: Option<String>,
    /// When the mission was first accepted (re-announcements after a reconnect don't move it).
    pub accepted_ms: i64,
    pub ended_ms: Option<i64>,
    /// `completed`, `failed`, `expired` (the game's timer), `abandoned`, `withdrawn` (by the giver), or `lost`
    /// (dropped by the game when the player left; see `cause`). `None` while open. Older databases also have
    /// `dropped` (tracking stopped without a known result).
    pub outcome: Option<String>,
    /// For `lost`: `logout`, `shard_change`, `not_carried_over` or `no_rejoin`. `kicked_inactive` for an abandon
    /// caused by an inactivity kick.
    pub cause: Option<String>,
    /// `log` (Game.log said so) or `inferred` (worked out from the player leaving); `telemetry` before schema v9.
    pub source: Option<String>,
    /// Open, but the player left: lost unless they are back in time and the game brings it back.
    pub at_risk_until_ms: Option<i64>,
    /// Objectives at the last tracked sighting; `None` when the telemetry never tracked it.
    pub objectives_completed: Option<i64>,
    pub objectives_total: Option<i64>,
    /// How long the telemetry tracked it, over all its stints; `None` when never tracked.
    pub tracked_ms: Option<i64>,
    /// Part of the tracking came from an older recording that merged several missions, so `tracked_ms` leaves it out.
    pub tracked_merged: bool,
    /// aUEC paid out when the mission completed: the balance change that followed the log's mission end (schema v6).
    pub payout: Option<i64>,
    /// Reputation the contract advertised when accepted.
    pub reputation: Option<i64>,
}

/// A telemetry tracking stint that is not linked to a mission.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct TrackEntry {
    pub contract_id: String,
    pub title: String,
    pub giver_name: String,
    pub player: Option<String>,
    pub channel: Option<String>,
    pub start_ms: i64,
    pub end_ms: i64,
    pub objectives_completed: Option<i64>,
    pub objectives_total: Option<i64>,
    /// `ambiguous` (several missions fit), `none` (none did), or `legacy` (recorded before schema v9).
    pub link: Option<String>,
    /// `merged` when an older recording merged several sightings into this row.
    pub legacy: Option<String>,
}
/// Contract outcomes for one mission giver (blank when the game gave no name).
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct GiverStats {
    pub giver_name: String,
    pub total: i64,
    pub completed: i64,
    pub expired: i64,
    pub dropped: i64,
    pub abandoned: i64,
    pub failed: i64,
    pub withdrawn: i64,
    pub lost: i64,
    pub open: i64,
    /// Average time from acceptance to completion (tracked time before schema v9).
    pub completed_avg_ms: i64,
    /// aUEC paid for the giver's completed contracts; `None` until payouts were known (schema v6).
    pub payout: Option<i64>,
}

/// Mission outcomes (schema v9). `lost` is inferred from the player leaving; the others come from Game.log.
/// `dropped` only exists in older databases, where tracked contracts stood in for missions.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct ContractStats {
    pub completed: i64,
    pub expired: i64,
    pub dropped: i64,
    pub abandoned: i64,
    pub failed: i64,
    pub withdrawn: i64,
    pub lost: i64,
    /// Lost, by cause (`logout`, `shard_change`, `not_carried_over`, `no_rejoin`).
    pub lost_causes: Vec<crate::log_query::Count>,
    /// No result yet.
    pub open: i64,
    /// Average time from acceptance to completion (tracked time before schema v9).
    pub completed_avg_ms: i64,
    /// Total time the telemetry spent tracking contracts.
    pub tracked_ms: i64,
    /// Tracking stints in range that no single mission was matched to.
    pub unmatched_tracks: i64,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Play {
    /// StarCitizen.exe was running.
    pub running_ms: i64,
    /// The player was loaded into the game (per telemetry).
    pub in_game_ms: i64,
    /// Game state `front_end` (per telemetry).
    pub front_end_ms: i64,
    /// Game state `loading` (per telemetry).
    pub loading_ms: i64,
    /// Loading intervals overlapping the range. One load split by a stream gap or midnight counts twice.
    pub loads: i64,
    /// Longest single loading interval, clipped to the range.
    pub longest_load_ms: i64,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Deaths {
    pub downed: i64,
    pub dead: i64,
    pub respawn: i64,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Summary {
    pub from_ms: i64,
    pub to_ms: i64,
    /// False when there is no database yet.
    pub recorded: bool,
    pub play: Play,
    /// Game-running time per channel key (blank key = unknown channel). Follows the channel filter.
    pub environments: Vec<Entry>,
    pub operator_modes: Vec<Entry>,
    pub quantum: Vec<Entry>,
    pub locations: Vec<LocationEntry>,
    pub vehicles: Vec<VehicleEntry>,
    pub shards: Vec<Entry>,
    pub deaths: Deaths,
    pub contract_stats: ContractStats,
    /// Contract outcomes per mission giver, most contracts first.
    pub contract_givers: Vec<GiverStats>,
    /// aUEC for the whole range. With both LIVE and PTU in view this mixes two accounts: pages should show
    /// `economy_backends` instead.
    pub economy: Economy,
    /// aUEC per backend (LIVE, PTU), each with its own balance series and breakdown.
    pub economy_backends: Vec<BackendEconomy>,
    /// Every wipe the player recorded (schema v8), newest first. The page marks the ones inside the range.
    pub wipes: Vec<crate::wipes::Wipe>,
    pub ship: Ship,
    pub foot: Foot,
    pub crime: Crime,
    pub travel: Travel,
    pub combat: Combat,
    pub survival: Survival,
    pub systems: Systems,
    pub network: Vec<ShardNetwork>,
    /// Game-client performance per build, newest first.
    pub client: Vec<ClientBuild>,
    /// Events parsed from the game's `Game.log` (kills, vehicle losses, missions, zones, sessions).
    pub game_log: crate::log_query::GameLog,
    /// Lights, LAMP, gear, warnings, hits and other cockpit and systems data.
    pub cockpit: crate::cockpit_query::Cockpit,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct MoneyEvent {
    pub at_ms: i64,
    pub delta: i64,
    pub balance: i64,
    pub location: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct BalancePoint {
    pub at_ms: i64,
    pub balance: i64,
}

/// aUEC balance changes (net flow: the telemetry carries no reason).
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Economy {
    pub changes: i64,
    pub net: i64,
    pub gained: i64,
    pub spent: i64,
    pub start_balance: Option<i64>,
    pub end_balance: Option<i64>,
    pub biggest_gain: Option<MoneyEvent>,
    pub biggest_loss: Option<MoneyEvent>,
    /// At most [`SERIES_POINTS`] points, oldest first.
    pub series: Vec<BalancePoint>,
    /// What the changes were, from Game.log and the seated-in-a-ship rule (schema v6; empty before).
    pub breakdown: crate::money_query::Breakdown,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ShipVehicle {
    pub class: String,
    pub label: String,
    pub top_speed: f64,
    /// Average speed over the time spent moving.
    pub avg_speed: f64,
    pub max_g: f64,
    pub distance_m: f64,
    /// Highest altitude reported, in metres; 0 when none was.
    pub max_altitude: f64,
    /// Fuel burned in the game's units; refuelling is not subtracted.
    pub hydrogen_used: f64,
    pub quantum_fuel_used: f64,
    /// Time seated in this vehicle (flying or landed), from the minute samples.
    pub seated_ms: i64,
}

impl ShipVehicle {
    fn new(class: String, label: String) -> Self {
        Self {
            class,
            label,
            seated_ms: 0,
            top_speed: 0.0,
            avg_speed: 0.0,
            max_g: 0.0,
            distance_m: 0.0,
            max_altitude: 0.0,
            hydrogen_used: 0.0,
            quantum_fuel_used: 0.0,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Ship {
    pub landed_ms: i64,
    pub flying_ms: i64,
    pub top_speed: f64,
    pub avg_speed: f64,
    pub max_g: f64,
    pub distance_m: f64,
    pub max_altitude: f64,
    pub hydrogen_used: f64,
    pub quantum_fuel_used: f64,
    /// Most distance first.
    pub vehicles: Vec<ShipVehicle>,
}

/// Survival conditions: time spent with each, and heart rate.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Survival {
    /// `hungry`, `thirsty`, `intoxicated`, `low_oxygen` and `no_atmosphere`; only those with time.
    pub conditions: Vec<Entry>,
    pub max_heart_rate: f64,
    pub avg_heart_rate: f64,
}

/// Weapon, power and flight-system usage.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Systems {
    pub weapons_powered_ms: i64,
    pub shields_powered_ms: i64,
    pub boost_ms: i64,
    pub gimbals_locked_ms: i64,
    pub staggered_fire_ms: i64,
    pub presets: Vec<Entry>,
    /// IFCS settings that were on, by time (`ifcs_decoupled`, `ifcs_esp`, ...).
    pub ifcs: Vec<Entry>,
    pub power_offs: i64,
    pub shield_offs: i64,
    pub weapon_offs: i64,
}

/// In-game time with the client frame rate at `from_fps` or above, up to the next band.
#[derive(Debug, Clone, Copy, Serialize, PartialEq)]
pub struct FpsBand {
    pub from_fps: u32,
    pub ms: i64,
}

/// Game-client performance on one build and channel, from the debug info.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ClientBuild {
    pub channel: Option<String>,
    pub branch: Option<String>,
    pub p4_change: Option<String>,
    /// Telemetry frames behind the averages.
    pub frames: i64,
    pub fps_avg: f64,
    pub fps_min: Option<f64>,
    pub frame_ms_avg: f64,
    pub frame_ms_max: f64,
    pub main_ms_avg: f64,
    pub render_ms_avg: f64,
    pub gpu_ms_avg: f64,
    pub vram_max_mb: f64,
    pub vram_budget_mb: f64,
    /// Every band, lowest first. Empty when no time per band was recorded (before schema v11).
    pub fps_bands: Vec<FpsBand>,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Foot {
    pub locomotion: Vec<Entry>,
    /// Where the time went: walking, EVA, then each vehicle type (`other_seat` is seated time with no vehicle).
    pub time_split: Vec<Entry>,
    pub game_modes: Vec<Entry>,
    pub menu_ms: i64,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Crime {
    /// Time per crime stat level above 0.
    pub levels: Vec<Entry>,
    pub wanted_ms: i64,
    pub peak: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Destination {
    pub name: String,
    pub jumps: i64,
    pub distance_m: i64,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Travel {
    pub jumps: i64,
    pub total_m: i64,
    /// Time in quantum travel divided by the jumps; 0 without jumps.
    pub avg_ms: i64,
    pub destinations: Vec<Destination>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct CombatVehicle {
    pub class: String,
    pub label: String,
    pub hull_lost_permille: i64,
    pub shield_collapses: i64,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Combat {
    pub hull_lost_permille: i64,
    pub shield_collapses: i64,
    pub decoys_used: i64,
    pub noise_used: i64,
    pub vehicles: Vec<CombatVehicle>,
}

/// Server performance for one shard, from the per-minute samples.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ShardNetwork {
    pub id: String,
    pub name: String,
    /// Telemetry frames behind the averages.
    pub frames: i64,
    pub fps_avg: Option<f64>,
    pub fps_min: Option<f64>,
    pub ping_avg: Option<f64>,
    pub ping_max: f64,
    pub loss_avg: f64,
    pub loss_max: f64,
    pub hitches: i64,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Identities {
    pub players: Vec<String>,
    pub channels: Vec<String>,
    /// Build branches recorded (empty until a recorder has upgraded the database to schema v3).
    pub branches: Vec<String>,
    pub first_ms: Option<i64>,
    pub last_ms: Option<i64>,
}

/// Opens the database for queries only; `None` when it doesn't exist yet.
pub(crate) fn open_read(path: &Path) -> Result<Option<Connection>, String> {
    if !path.exists() {
        return Ok(None);
    }
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    conn.busy_timeout(std::time::Duration::from_secs(5)).map_err(|e| e.to_string())?;
    conn.pragma_update(None, "query_only", true).map_err(|e| e.to_string())?;
    let version: i32 = conn.pragma_query_value(None, "user_version", |r| r.get(0)).map_err(|e| e.to_string())?;
    Ok((version >= 1).then_some(conn))
}

pub(crate) fn err(e: rusqlite::Error) -> String {
    e.to_string()
}

const OVERLAP: &str = "MIN(end_ms, ?2) - MAX(start_ms, ?1)";
/// `{N}` is the parameter holding the "other" flag (0 or 1). Keep the list in step with the TS environment buckets.
const OTHER_CHANNEL: &str =
    "({N} = 0 OR channel IS NULL OR channel = '' OR channel NOT IN ('LIVE', 'PTU', 'EPTU', 'TECH-PREVIEW'))";
const INTERVAL_FILTER: &str = "kind = ?3 AND start_ms < ?2 AND end_ms > ?1
    AND (?4 IS NULL OR channel = ?4)
    AND (?5 IS NULL OR kind = 'running' OR player = ?5)
    AND ({OTHER6}) AND ({LIST7}) AND ({BRANCH})";
/// `{N}` is the parameter holding a comma-joined channel list ('' = no list filter).
const LIST_CHANNEL: &str = "{N} = '' OR instr(',' || {N} || ',', ',' || channel || ',') > 0";

impl Query {
    /// Everything recorded between `from_ms` and `to_ms` (UTC unix milliseconds), for every player and channel.
    pub fn between(from_ms: i64, to_ms: i64) -> Self {
        Self { from_ms, to_ms, ..Default::default() }
    }

    /// 1 when the "other environments" filter applies (a specific channel wins over it).
    pub(crate) fn other(&self) -> i64 {
        i64::from(self.channel_other && self.channel.is_none())
    }

    /// The channel list as one comma-joined parameter; empty when unset or when a specific channel wins.
    pub(crate) fn list(&self) -> String {
        if self.channel.is_some() { String::new() } else { self.channels.join(",") }
    }

    /// SQL that drops `table`'s rows from before a wipe flagged `flag` (see [`crate::wipes`]); `1` when pre-wipe
    /// rows are wanted or the database has no wipes. Needs the range end as `?2`.
    pub(crate) fn wipe_clause(&self, table: &str, flag: &str) -> String {
        if self.include_pre_wipe || self.no_wipes {
            "1".to_string()
        } else {
            format!("NOT {}", crate::wipes::pre_wipe_sql(table, flag))
        }
    }

    /// SQL that is true for a `table` row from before a wipe flagged `flag`, so the page can mark it when
    /// pre-wipe rows are included; `0` otherwise. Needs the range end as `?2`.
    pub(crate) fn pre_wipe_expr(&self, table: &str, flag: &str) -> String {
        if self.include_pre_wipe && !self.no_wipes {
            crate::wipes::pre_wipe_sql(table, flag)
        } else {
            "0".to_string()
        }
    }

    /// SQL that is true for a `uec` event that is the first change after a wipe flagged for aUEC (so its delta is
    /// the wipe, not play). Refers to the `events` table; needs the range end as `?2`.
    pub(crate) fn wipe_jump_sql(&self) -> String {
        if self.no_wipes {
            return "0".to_string();
        }
        let backend = crate::wipes::backend_sql("events");
        let other = crate::wipes::backend_sql("e2");
        format!(
            "EXISTS (SELECT 1 FROM wipes w WHERE w.player = events.player AND w.backend = {backend} AND w.auec = 1
                     AND w.at_ms <= events.at_ms AND w.at_ms <= ?2
                     AND NOT EXISTS (SELECT 1 FROM events e2 WHERE e2.kind = 'uec' AND e2.player = events.player
                                     AND {other} = {backend} AND e2.at_ms >= w.at_ms
                                     AND (e2.at_ms < events.at_ms OR (e2.at_ms = events.at_ms AND e2.id < events.id))))"
        )
    }

    /// The page's event filters for `events` rows of aUEC: the usual ones, then nothing from before an aUEC wipe,
    /// and (for a per-backend breakdown) only that backend.
    pub(crate) fn money_filter(&self) -> String {
        let backend = match self.backend_only {
            Some(b) => format!("{} = '{b}'", crate::wipes::backend_sql("events")),
            None => "1".to_string(),
        };
        format!("{} AND {} AND {backend}", event_filter(self), self.wipe_clause("events", "auec"))
    }

    /// The branch condition as SQL. The value is inlined (quotes doubled) so the numbered parameters stay as they are.
    fn branch_clause(&self) -> String {
        match self.branch.as_deref().filter(|b| !b.is_empty()) {
            Some(b) if !self.no_build_columns => format!("branch = '{}'", b.replace('\'', "''").replace('\0', "")),
            _ => "1".to_string(),
        }
    }
}

fn interval_filter(q: &Query) -> String {
    INTERVAL_FILTER
        .replace("{BRANCH}", &q.branch_clause())
        .replace("{OTHER6}", &OTHER_CHANNEL.replace("{N}", "?6"))
        .replace("{LIST7}", &LIST_CHANNEL.replace("{N}", "?7"))
}

pub(crate) fn grouped(conn: &Connection, q: &Query, kind: &str) -> Result<Vec<Entry>, String> {
    let sql = format!(
        "SELECT key, MAX(label), SUM({OVERLAP}) AS ms FROM intervals WHERE {}
         GROUP BY key HAVING ms > 0 ORDER BY ms DESC",
        interval_filter(q)
    );
    let mut stmt = conn.prepare(&sql).map_err(err)?;
    let rows = stmt
        .query_map(params![q.from_ms, q.to_ms, kind, q.channel, q.player, q.other(), q.list()], |r| {
            Ok(Entry { key: r.get(0)?, label: r.get(1)?, ms: r.get(2)? })
        })
        .map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

fn total(conn: &Connection, q: &Query, kind: &str) -> Result<i64, String> {
    let sql = format!("SELECT COALESCE(SUM({OVERLAP}), 0)     FROM intervals WHERE {}", interval_filter(q));
    conn.query_row(&sql, params![q.from_ms, q.to_ms, kind, q.channel, q.player, q.other(), q.list()], |r| r.get(0)).map_err(err)
}

/// Time per game state (`front_end`, `loading`, `in_game`) plus loading-screen count and longest load.
fn game_state_play(conn: &Connection, q: &Query) -> Result<Play, String> {
    let mut play = Play::default();
    for entry in grouped(conn, q, crate::model::kind::GAME_STATE)? {
        match entry.key.as_str() {
            "front_end" => play.front_end_ms = entry.ms,
            "loading" => play.loading_ms = entry.ms,
            _ => {}
        }
    }
    let sql = format!(
        "SELECT COUNT(*), COALESCE(MAX({OVERLAP}), 0) FROM intervals WHERE {} AND key = 'loading'",
                interval_filter(q)
    );
    let (loads, longest) = conn
        .query_row(&sql, params![q.from_ms, q.to_ms, crate::model::kind::GAME_STATE, q.channel, q.player, q.other(), q.list()], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
        })
        .map_err(err)?;
    play.loads = loads;
    play.longest_load_ms = longest;
    Ok(play)
}

/// Game-running time per channel key (blank for an unknown channel), for the environment breakdown.
fn environments(conn: &Connection, q: &Query) -> Result<Vec<Entry>, String> {
    grouped(conn, q, crate::model::kind::RUNNING)
}

fn vehicles(conn: &Connection, q: &Query) -> Result<Vec<VehicleEntry>, String> {
    let sql = format!("SELECT key, label, detail, {OVERLAP} FROM intervals WHERE {}", interval_filter(q));
    let mut stmt = conn.prepare(&sql).map_err(err)?;
    let rows = stmt
        .query_map(params![q.from_ms, q.to_ms, crate::model::kind::VEHICLE, q.channel, q.player, q.other(), q.list()], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?, r.get::<_, i64>(3)?))
        })
        .map_err(err)?;

    let mut merged: HashMap<(String, Option<String>), VehicleEntry> = HashMap::new();
    for row in rows {
        let (key, label, detail, ms) = row.map_err(err)?;
        if ms <= 0 {
            continue;
        }
        let detail: serde_json::Value = detail.and_then(|d| serde_json::from_str(&d).ok()).unwrap_or_default();
        let class = detail["class"].as_str().map(str::to_string).unwrap_or_else(|| label.clone());
        let role = detail["role"].as_str().map(str::to_string);
        merged
            .entry((key.clone(), role.clone()))
            .and_modify(|e| e.ms += ms)
            .or_insert(VehicleEntry { key, label, class, role, ms });
    }
    let mut out: Vec<VehicleEntry> = merged.into_values().collect();
    out.sort_by(|a, b| b.ms.cmp(&a.ms).then_with(|| a.key.cmp(&b.key)));
    Ok(out)
}

/// Time spent walking, in EVA and in each type of vehicle. Walking and EVA come from the locomotion intervals and
/// vehicle time from the `vehicle_type` intervals, so vehicle time recorded before the type was kept only counts
/// once it has been backfilled.
fn time_split(conn: &Connection, q: &Query, locomotion: &[Entry]) -> Result<Vec<Entry>, String> {
    use crate::model::kind;
    let mut by_type: HashMap<String, i64> = HashMap::new();
    for e in grouped(conn, q, kind::VEHICLE_TYPE)? {
        *by_type.entry(e.key).or_default() += e.ms;
    }

    let ms_of = |key: &str| locomotion.iter().find(|e| e.key == key).map_or(0, |e| e.ms);
    let vehicle_ms: i64 = by_type.values().sum();
    // Seated time beyond what the vehicles account for; a minute of slack hides frame-boundary rounding.
    let other_seat = ms_of("seated") - vehicle_ms;
    let mut out = Vec::new();
    for (key, label, ms) in [
        ("on_foot", "Walking", ms_of("on_foot")),
        ("eva", "EVA", ms_of("eva")),
        ("spaceship", "Spaceship", by_type.remove("spaceship").unwrap_or(0)),
        ("ground", "Ground vehicle", by_type.remove("ground").unwrap_or(0)),
        ("gravlev", "Gravlev", by_type.remove("gravlev").unwrap_or(0)),
        ("boat", "Boat", by_type.remove("boat").unwrap_or(0)),
        ("other_seat", "Other seat", if other_seat > 60_000 { other_seat } else { 0 }),
    ] {
        if ms > 0 {
            out.push(Entry { key: key.into(), label: label.into(), ms });
        }
    }
    Ok(out)
}

fn deaths(conn: &Connection, q: &Query) -> Result<Deaths, String> {
    let filter = format!(
        "at_ms >= ?1 AND at_ms < ?2 AND (?3 IS NULL OR channel = ?3) AND (?4 IS NULL OR player = ?4) AND ({}) AND ({}) AND ({})",
        OTHER_CHANNEL.replace("{N}", "?5"),
        LIST_CHANNEL.replace("{N}", "?6"),
        q.branch_clause()
    );
    let filter = filter.as_str();
    let mut out = Deaths::default();
    let mut counts = conn
        .prepare(&format!("SELECT kind, COUNT(*) FROM events WHERE {filter} GROUP BY kind"))
        .map_err(err)?;
    let rows = counts
        .query_map(params![q.from_ms, q.to_ms, q.channel, q.player, q.other(), q.list()], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
        .map_err(err)?;
    for row in rows {
        let (kind, n) = row.map_err(err)?;
        match kind.as_str() {
            "downed" => out.downed = n,
            "dead" => out.dead = n,
            "respawn" => out.respawn = n,
            _ => {}
        }
    }
    Ok(out)
}

/// The downed, dead and respawn table, newest first.
pub(crate) fn death_events(conn: &Connection, q: &Query, limit: i64) -> Result<Page<EventEntry>, String> {
    let sql = format!(
        "SELECT kind, at_ms, player, channel, location, vehicle, shard_id, shard_name FROM events
         WHERE kind IN ('downed', 'dead', 'respawn') AND {} ORDER BY at_ms DESC, id DESC",
        event_filter(q)
    );
    paged(conn, &sql, params![q.from_ms, q.to_ms, q.channel, q.player, q.other(), q.list()], limit, |r| {
        Ok(EventEntry {
            kind: r.get(0)?,
            at_ms: r.get(1)?,
            player: r.get(2)?,
            channel: r.get(3)?,
            location: r.get(4)?,
            vehicle: r.get(5)?,
            shard_id: r.get(6)?,
            shard_name: r.get(7)?,
        })
    })
}

/// Contract rows seen in the range for the page's filters (databases before schema v9).
fn contract_filter(q: &Query) -> String {
    format!(
        "first_seen_ms < ?2 AND last_seen_ms >= ?1
               AND (?3 IS NULL OR channel = ?3) AND (?4 IS NULL OR player = ?4)
               AND ({}) AND ({}) AND ({})",
        OTHER_CHANNEL.replace("{N}", "?5"),
        LIST_CHANNEL.replace("{N}", "?6"),
        q.branch_clause()
    )
}

/// Missions accepted before the range ends and not over before it starts, for the page's filters.
fn mission_filter(q: &Query) -> String {
    format!(
        "accepted_ms < ?2 AND (ended_ms IS NULL OR ended_ms >= ?1)
               AND (?3 IS NULL OR channel = ?3) AND (?4 IS NULL OR player = ?4)
               AND ({}) AND ({}) AND ({})",
        OTHER_CHANNEL.replace("{N}", "?5"),
        LIST_CHANNEL.replace("{N}", "?6"),
        q.branch_clause()
    )
}

/// Tracking stints overlapping the range, for the page's filters.
fn track_filter(q: &Query) -> String {
    format!(
        "start_ms < ?2 AND end_ms >= ?1
               AND (?3 IS NULL OR channel = ?3) AND (?4 IS NULL OR player = ?4)
               AND ({}) AND ({}) AND ({})",
        OTHER_CHANNEL.replace("{N}", "?5"),
        LIST_CHANNEL.replace("{N}", "?6"),
        q.branch_clause()
    )
}

/// Each mission in range with what the telemetry's linked stints add (giver, progress, tracked time) and its payout.
fn missions_sql(q: &Query) -> String {
    format!(
        "SELECT m.mission_id, m.title,
                COALESCE((SELECT t.giver_name FROM contract_tracks t WHERE t.mission_id = m.mission_id AND t.giver_name <> ''
                          ORDER BY t.start_ms DESC LIMIT 1), '') AS giver,
                m.player, m.channel, m.accepted_ms, m.ended_ms, m.outcome, m.cause, m.source, m.at_risk_until_ms,
                (SELECT t.objectives_done FROM contract_tracks t WHERE t.mission_id = m.mission_id
                 ORDER BY t.end_ms DESC LIMIT 1) AS done,
                (SELECT t.objectives_total FROM contract_tracks t WHERE t.mission_id = m.mission_id
                 ORDER BY t.end_ms DESC LIMIT 1) AS total,
                (SELECT SUM(t.end_ms - t.start_ms) FROM contract_tracks t
                 WHERE t.mission_id = m.mission_id AND COALESCE(t.legacy, '') <> 'merged') AS tracked,
                EXISTS (SELECT 1 FROM contract_tracks t WHERE t.mission_id = m.mission_id AND t.legacy = 'merged') AS merged,
                (SELECT SUM(e.value) FROM events e WHERE e.kind = 'uec' AND e.category = 'contract_payout'
                        AND e.ref_id = m.mission_id) AS payout,
                m.reputation
         FROM missions m WHERE {}",
        mission_filter(q)
    )
}

/// The contracts table, newest first, optionally only one mission giver's (`Some("")` is the unnamed giver).
/// Missions from Game.log from schema v9; tracked contracts in older databases.
pub(crate) fn contract_list(
    conn: &Connection,
    q: &Query,
    giver: Option<&str>,
    limit: i64,
) -> Result<Page<ContractEntry>, String> {
    let args = params![q.from_ms, q.to_ms, q.channel, q.player, q.other(), q.list(), giver];
    if schema_version(conn) >= 9 {
        let sql = format!(
            "SELECT * FROM ({}) WHERE ?7 IS NULL OR giver = ?7 ORDER BY accepted_ms DESC, mission_id",
            missions_sql(q)
        );
        return paged(conn, &sql, args, limit, |r| {
            let outcome: Option<String> = r.get(7)?;
            let total: Option<i64> = r.get(12)?;
            let done: Option<i64> = r.get(11)?;
            let giver: String = r.get(2)?;
            Ok(ContractEntry {
                mission_id: r.get(0)?,
                title: r.get(1)?,
                giver_name: (!giver.is_empty()).then_some(giver),
                player: r.get(3)?,
                channel: r.get(4)?,
                accepted_ms: r.get(5)?,
                ended_ms: r.get(6)?,
                // A completed mission did every objective, even if tracking stopped before the last one counted.
                objectives_completed: if outcome.as_deref() == Some("completed") { total.or(done) } else { done },
                objectives_total: total,
                outcome,
                cause: r.get(8)?,
                source: r.get(9)?,
                at_risk_until_ms: r.get(10)?,
                tracked_ms: r.get(13)?,
                tracked_merged: r.get(14)?,
                payout: r.get(15)?,
                reputation: r.get(16)?,
            })
        });
    }
    let (v4, v6) = (schema_version(conn) >= 4, schema_version(conn) >= 6);
    let progress = if v4 { "objectives_done, objectives_total, outcome" } else { "NULL, NULL, NULL" };
    let (mission, payout) = if v6 {
        (
            "mission_id",
            "(SELECT SUM(e.value) FROM events e WHERE e.kind = 'uec' AND e.category = 'contract_payout'
                    AND e.ref_id = contracts.mission_id)",
        )
    } else {
        ("NULL", "NULL")
    };
    let sql = format!(
        "SELECT {mission}, title, giver_name, NULLIF(player, ''), channel, first_seen_ms, last_seen_ms, {progress},
                {payout}
         FROM contracts WHERE {} AND (?7 IS NULL OR giver_name = ?7) ORDER BY last_seen_ms DESC, rowid DESC",
        contract_filter(q)
    );
    paged(conn, &sql, args, limit, |r| {
        let first: i64 = r.get(5)?;
        let last: i64 = r.get(6)?;
        let outcome: Option<String> = r.get(9)?;
        let giver: String = r.get(2)?;
        Ok(ContractEntry {
            mission_id: r.get(0)?,
            title: r.get(1)?,
            giver_name: (!giver.is_empty()).then_some(giver),
            player: r.get(3)?,
            channel: r.get(4)?,
            accepted_ms: first,
            ended_ms: outcome.is_some().then_some(last),
            objectives_completed: r.get(7)?,
            objectives_total: r.get(8)?,
            outcome,
            cause: None,
            source: Some("telemetry".into()),
            at_risk_until_ms: None,
            tracked_ms: Some(last - first),
            tracked_merged: false,
            payout: r.get(10)?,
            reputation: None,
        })
    })
}

/// Telemetry tracking stints in range that no single mission was matched to, newest first (schema v9).
pub(crate) fn unmatched_tracks(conn: &Connection, q: &Query, limit: i64) -> Result<Page<TrackEntry>, String> {
    let sql = format!(
        "SELECT contract_id, title, giver_name, player, channel, start_ms, end_ms, objectives_done, objectives_total,
                link, legacy
         FROM contract_tracks WHERE mission_id IS NULL AND {} ORDER BY start_ms DESC, id DESC",
        track_filter(q)
    );
    paged(conn, &sql, params![q.from_ms, q.to_ms, q.channel, q.player, q.other(), q.list()], limit, |r| {
        Ok(TrackEntry {
            contract_id: r.get(0)?,
            title: r.get(1)?,
            giver_name: r.get(2)?,
            player: r.get(3)?,
            channel: r.get(4)?,
            start_ms: r.get(5)?,
            end_ms: r.get(6)?,
            objectives_completed: r.get(7)?,
            objectives_total: r.get(8)?,
            link: r.get(9)?,
            legacy: r.get(10)?,
        })
    })
}

/// Counts one outcome into the stats.
fn count_outcome(out: &mut ContractStats, outcome: &str, count: i64, completed_ms: i64) {
    match outcome {
        "completed" => {
            out.completed = count;
            out.completed_avg_ms = if count > 0 { completed_ms / count } else { 0 };
        }
        "expired" => out.expired = count,
        "dropped" => out.dropped = count,
        "abandoned" => out.abandoned = count,
        "failed" => out.failed = count,
        "withdrawn" => out.withdrawn = count,
        "lost" => out.lost = count,
        _ => out.open += count,
    }
}

fn contract_stats(conn: &Connection, q: &Query) -> Result<ContractStats, String> {
    let args = params![q.from_ms, q.to_ms, q.channel, q.player, q.other(), q.list()];
    let mut out = ContractStats::default();
    if schema_version(conn) >= 9 {
        let mut stmt = conn
            .prepare(&format!(
                "SELECT COALESCE(outcome, 'open'), COUNT(*),
                        COALESCE(SUM(CASE WHEN outcome = 'completed' THEN ended_ms - accepted_ms END), 0)
                 FROM missions WHERE {} GROUP BY 1",
                mission_filter(q)
            ))
            .map_err(err)?;
        let rows = stmt
            .query_map(args, |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)))
            .map_err(err)?;
        for row in rows {
            let (outcome, count, ms) = row.map_err(err)?;
            count_outcome(&mut out, &outcome, count, ms);
        }
        let mut stmt = conn
            .prepare(&format!(
                "SELECT COALESCE(cause, ''), COUNT(*) FROM missions WHERE outcome = 'lost' AND {}
                 GROUP BY 1 ORDER BY COUNT(*) DESC, 1",
                mission_filter(q)
            ))
            .map_err(err)?;
        out.lost_causes = stmt
            .query_map(args, |r| Ok(crate::log_query::Count { key: r.get(0)?, count: r.get(1)? }))
            .map_err(err)?
            .collect::<Result<_, _>>()
            .map_err(err)?;
        (out.tracked_ms, out.unmatched_tracks) = conn
            .query_row(
                &format!(
                    "SELECT COALESCE(SUM(CASE WHEN COALESCE(legacy, '') <> 'merged' THEN end_ms - start_ms END), 0),
                            COALESCE(SUM(mission_id IS NULL), 0)
                     FROM contract_tracks WHERE {}",
                    track_filter(q)
                ),
                args,
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(err)?;
        return Ok(out);
    }
    let mut stmt = conn
        .prepare(&format!(
            "SELECT COALESCE(outcome, 'open'), COUNT(*), COALESCE(SUM(last_seen_ms - first_seen_ms), 0)
             FROM contracts WHERE {} GROUP BY 1",
            contract_filter(q)
        ))
        .map_err(err)?;
    let rows = stmt
        .query_map(args, |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)))
        .map_err(err)?;
    for row in rows {
        let (outcome, count, ms) = row.map_err(err)?;
        out.tracked_ms += ms;
        count_outcome(&mut out, &outcome, count, ms);
    }
    Ok(out)
}

fn contract_givers(conn: &Connection, q: &Query, v6: bool) -> Result<Vec<GiverStats>, String> {
    let count = |outcome: &str| format!("COALESCE(SUM(CASE WHEN COALESCE(outcome, 'open') = '{outcome}' THEN 1 END), 0)");
    let counts = ["completed", "expired", "dropped", "abandoned", "failed", "withdrawn", "lost", "open"]
        .map(count)
        .join(", ");
    let sql = if schema_version(conn) >= 9 {
        format!(
            "SELECT giver, COUNT(*), {counts},
                    COALESCE(SUM(CASE WHEN outcome = 'completed' THEN ended_ms - accepted_ms END), 0),
                    SUM(CASE WHEN outcome = 'completed' THEN payout END)
             FROM ({}) GROUP BY giver ORDER BY COUNT(*) DESC, giver",
            missions_sql(q)
        )
    } else {
        let payout = if v6 {
            "SUM(CASE WHEN outcome = 'completed' THEN
                (SELECT SUM(e.value) FROM events e WHERE e.kind = 'uec' AND e.category = 'contract_payout'
                        AND e.ref_id = contracts.mission_id) END)"
        } else {
            "NULL"
        };
        format!(
            "SELECT giver_name, COUNT(*), {counts},
                    COALESCE(SUM(CASE WHEN outcome = 'completed' THEN last_seen_ms - first_seen_ms END), 0), {payout}
             FROM contracts WHERE {} GROUP BY giver_name ORDER BY COUNT(*) DESC, giver_name",
            contract_filter(q)
        )
    };
    let mut stmt = conn.prepare(&sql).map_err(err)?;
    let rows = stmt
        .query_map(params![q.from_ms, q.to_ms, q.channel, q.player, q.other(), q.list()], |r| {
            let completed: i64 = r.get(2)?;
            let completed_ms: i64 = r.get(10)?;
            Ok(GiverStats {
                giver_name: r.get(0)?,
                total: r.get(1)?,
                completed,
                expired: r.get(3)?,
                dropped: r.get(4)?,
                abandoned: r.get(5)?,
                failed: r.get(6)?,
                withdrawn: r.get(7)?,
                lost: r.get(8)?,
                open: r.get(9)?,
                completed_avg_ms: if completed > 0 { completed_ms / completed } else { 0 },
                payout: r.get(11)?,
            })
        })
        .map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

const SERIES_POINTS: usize = 200;

/// Event rows in the range for the page's filters; `{kind}` is substituted by the caller.
pub(crate) fn event_filter(q: &Query) -> String {
    format!(
        "at_ms >= ?1 AND at_ms < ?2 AND (?3 IS NULL OR channel = ?3) AND (?4 IS NULL OR player = ?4) AND ({}) AND ({}) AND ({})",
        OTHER_CHANNEL.replace("{N}", "?5"),
        LIST_CHANNEL.replace("{N}", "?6"),
        q.branch_clause()
    )
}

/// Sample rows overlapping the range for the page's filters. Rows count whole: they are a minute long.
pub(crate) fn sample_filter(q: &Query) -> String {
    format!(
        "start_ms < ?2 AND end_ms > ?1 AND (?3 IS NULL OR channel = ?3) AND (?4 IS NULL OR player = ?4) AND ({}) AND ({}) AND ({})",
        OTHER_CHANNEL.replace("{N}", "?5"),
        LIST_CHANNEL.replace("{N}", "?6"),
        q.branch_clause()
    )
}

fn downsample(points: Vec<BalancePoint>) -> Vec<BalancePoint> {
    if points.len() <= SERIES_POINTS {
        return points;
    }
    let step = points.len().div_ceil(SERIES_POINTS);
    let last = points.len() - 1;
    points
        .into_iter()
        .enumerate()
        .filter(|(i, _)| i % step == 0 || *i == last)
        .map(|(_, p)| p)
        .collect()
}

/// Builds an [`Economy`] from balance changes in time order.
#[derive(Default)]
struct EconomyAcc {
    out: Economy,
    series: Vec<BalancePoint>,
}

impl EconomyAcc {
    /// A `wipe_jump` is the first change after a recorded wipe: its delta is the wipe, not play, so it only
    /// sets the balance (and the starting balance when it is first).
    fn push(&mut self, at_ms: i64, delta: i64, balance: i64, location: Option<String>, wipe_jump: bool) {
        let out = &mut self.out;
        if out.start_balance.is_none() {
            out.start_balance = Some(if wipe_jump { balance } else { balance - delta });
        }
        out.end_balance = Some(balance);
        self.series.push(BalancePoint { at_ms, balance });
        if wipe_jump {
            return;
        }
        out.changes += 1;
        out.net += delta;
        let event = MoneyEvent { at_ms, delta, balance, location };
        if delta > 0 {
            out.gained += delta;
            if out.biggest_gain.as_ref().is_none_or(|b| delta > b.delta) {
                out.biggest_gain = Some(event);
            }
        } else if delta < 0 {
            out.spent += -delta;
            if out.biggest_loss.as_ref().is_none_or(|b| delta < b.delta) {
                out.biggest_loss = Some(event);
            }
        }
    }

    fn finish(mut self) -> Economy {
        self.out.series = downsample(self.series);
        self.out
    }
}

/// aUEC for one backend. LIVE and PTU are separate accounts, so they are never added together here.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct BackendEconomy {
    /// `LIVE`, `PTU`, or blank for rows recorded without a channel.
    pub backend: String,
    #[serde(flatten)]
    pub economy: Economy,
}

/// The aUEC section: the whole range together, and again per backend.
fn economy(conn: &Connection, q: &Query) -> Result<(Economy, Vec<BackendEconomy>), String> {
    let sql = format!(
        "SELECT at_ms, COALESCE(value, 0), COALESCE(detail, ''), location, channel, {} FROM events
         WHERE kind = 'uec' AND {} ORDER BY at_ms, id",
        q.wipe_jump_sql(),
        q.money_filter()
    );
    let mut stmt = conn.prepare(&sql).map_err(err)?;
    let rows = stmt
        .query_map(params![q.from_ms, q.to_ms, q.channel, q.player, q.other(), q.list()], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, bool>(5)?,
            ))
        })
        .map_err(err)?;
    let mut all = EconomyAcc::default();
    let mut by_backend: Vec<(String, EconomyAcc)> = Vec::new();
    for row in rows {
        let (at_ms, delta, detail, location, channel, jump) = row.map_err(err)?;
        let balance: i64 = detail.parse().unwrap_or(0);
        let backend = crate::wipes::backend_of(channel.as_deref()).unwrap_or_default();
        let slot = match by_backend.iter().position(|(b, _)| b == backend) {
            Some(i) => i,
            None => {
                by_backend.push((backend.to_string(), EconomyAcc::default()));
                by_backend.len() - 1
            }
        };
        by_backend[slot].1.push(at_ms, delta, balance, location.clone(), jump);
        all.push(at_ms, delta, balance, location, jump);
    }
    // LIVE, PTU, then rows without a channel.
    by_backend.sort_by_key(|(b, _)| match b.as_str() {
        "LIVE" => 0,
        "PTU" => 1,
        _ => 2,
    });
    let backends = by_backend
        .into_iter()
        .map(|(backend, acc)| BackendEconomy { backend, economy: acc.finish() })
        .collect();
    Ok((all.finish(), backends))
}

pub(crate) fn class_label(vehicle: &str) -> (String, String) {
    let class = crate::model::strip_entity_id(vehicle).to_string();
    let label = crate::model::vehicle_label(&class);
    (class, label)
}

fn ship(conn: &Connection, q: &Query, v4: bool) -> Result<Ship, String> {
    let mut out = Ship::default();
    for e in grouped(conn, q, crate::model::kind::FLIGHT)? {
        match e.key.as_str() {
            "landed" => out.landed_ms = e.ms,
            "flying" => out.flying_ms = e.ms,
            _ => {}
        }
    }
    let (mut vehicles, speed_sum, speed_n) = ship_vehicles_all(conn, q, v4)?;
    vehicles.sort_by(|a, b| b.distance_m.total_cmp(&a.distance_m).then_with(|| a.class.cmp(&b.class)));
    out.distance_m = vehicles.iter().map(|v| v.distance_m).sum();
    out.top_speed = vehicles.iter().map(|v| v.top_speed).fold(0.0, f64::max);
    out.max_g = vehicles.iter().map(|v| v.max_g).fold(0.0, f64::max);
    out.max_altitude = vehicles.iter().map(|v| v.max_altitude).fold(0.0, f64::max);
    out.hydrogen_used = vehicles.iter().map(|v| v.hydrogen_used).sum();
    out.quantum_fuel_used = vehicles.iter().map(|v| v.quantum_fuel_used).sum();
    out.avg_speed = if speed_n > 0 { speed_sum / speed_n as f64 } else { 0.0 };
    out.vehicles = vehicles;
    Ok(out)
}

/// The ship table: one page of vehicle classes ordered by `sort`, plus how many classes there are. Ordering happens
/// before trimming, so ascending gives the true bottom `limit`.
pub fn ship_vehicles(path: &Path, q: &Query, sort: ShipSort, descending: bool, limit: i64) -> Result<Page<ShipVehicle>, String> {
    let Some(conn) = open_read(path)? else { return Ok(Page::default()) };
    let version = schema_version(&conn);
    if version < 2 {
        return Ok(Page::default());
    }
    let q = &with_schema(&conn, q);
    let (mut vehicles, _, _) = ship_vehicles_all(&conn, q, version >= 4)?;
    vehicles.sort_by(|a, b| {
        let order = sort.compare(a, b);
        (if descending { order.reverse() } else { order }).then_with(|| a.class.cmp(&b.class))
    });
    let total = vehicles.len() as i64;
    vehicles.truncate(clamp_rows(limit) as usize);
    Ok(Page { rows: vehicles, total })
}

/// Every vehicle class with its totals (unordered), and the speed sum and count behind the overall average.
fn ship_vehicles_all(conn: &Connection, q: &Query, v4: bool) -> Result<(Vec<ShipVehicle>, f64, i64), String> {
    let sql = format!(
        "SELECT vehicle, SUM(distance_m), MAX(max_speed), MAX(max_g), SUM(end_ms - start_ms) FROM samples
         WHERE vehicle IS NOT NULL AND {} GROUP BY vehicle",
        sample_filter(q)
    );
    let mut stmt = conn.prepare(&sql).map_err(err)?;
    let rows = stmt
        .query_map(params![q.from_ms, q.to_ms, q.channel, q.player, q.other(), q.list()], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?, r.get::<_, f64>(2)?, r.get::<_, f64>(3)?, r.get::<_, i64>(4)?))
        })
        .map_err(err)?;
    let mut by_class: HashMap<String, ShipVehicle> = HashMap::new();
    for row in rows {
        let (vehicle, distance, speed, g, seated) = row.map_err(err)?;
        let (class, label) = class_label(&vehicle);
        let entry = by_class.entry(class.clone()).or_insert_with(|| ShipVehicle::new(class, label));
        entry.distance_m += distance;
        entry.top_speed = entry.top_speed.max(speed);
        entry.max_g = entry.max_g.max(g);
        entry.seated_ms += seated;
    }
    let (mut speed_sum, mut speed_n) = (0.0, 0_i64);
    if v4 {
        let sql = format!(
            "SELECT vehicle, SUM(speed_sum), SUM(speed_n), MAX(max_altitude), SUM(hydrogen_used), SUM(quantum_fuel_used)
             FROM samples WHERE vehicle IS NOT NULL AND {} GROUP BY vehicle",
            sample_filter(q)
        );
        let mut stmt = conn.prepare(&sql).map_err(err)?;
        let rows = stmt
            .query_map(params![q.from_ms, q.to_ms, q.channel, q.player, q.other(), q.list()], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, f64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, f64>(3)?,
                    r.get::<_, f64>(4)?,
                    r.get::<_, f64>(5)?,
                ))
            })
            .map_err(err)?;
        let mut per_class: HashMap<String, (f64, i64)> = HashMap::new();
        for row in rows {
            let (vehicle, sum, n, altitude, hydrogen, quantum) = row.map_err(err)?;
            let (class, label) = class_label(&vehicle);
            let entry = by_class.entry(class.clone()).or_insert_with(|| ShipVehicle::new(class.clone(), label));
            entry.max_altitude = entry.max_altitude.max(altitude);
            entry.hydrogen_used += hydrogen;
            entry.quantum_fuel_used += quantum;
            let acc = per_class.entry(class).or_default();
            acc.0 += sum;
            acc.1 += n;
            speed_sum += sum;
            speed_n += n;
        }
        for (class, (sum, n)) in per_class {
            if let (Some(entry), true) = (by_class.get_mut(&class), n > 0) {
                entry.avg_speed = sum / n as f64;
            }
        }
    }
    Ok((by_class.into_values().collect(), speed_sum, speed_n))
}

fn survival(conn: &Connection, q: &Query) -> Result<Survival, String> {
    let mut out = Survival::default();
    for key in crate::model::kind::CONDITIONS {
        let ms = total(conn, q, key)?;
        if ms > 0 {
            out.conditions.push(Entry { key: key.into(), label: key.replace('_', " "), ms });
        }
    }
    out.conditions.sort_by(|a, b| b.ms.cmp(&a.ms).then_with(|| a.key.cmp(&b.key)));
    let sql = format!("SELECT MAX(max_heart), SUM(heart_sum), SUM(heart_n) FROM samples WHERE {}", sample_filter(q));
    let (max, sum, n): (Option<f64>, Option<f64>, Option<i64>) = conn
        .query_row(&sql, params![q.from_ms, q.to_ms, q.channel, q.player, q.other(), q.list()], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .map_err(err)?;
    out.max_heart_rate = max.unwrap_or(0.0);
    out.avg_heart_rate = match (sum, n) {
        (Some(sum), Some(n)) if n > 0 => sum / n as f64,
        _ => 0.0,
    };
    Ok(out)
}

fn systems(conn: &Connection, q: &Query) -> Result<Systems, String> {
    use crate::model::kind;
    let mut out = Systems {
        weapons_powered_ms: total(conn, q, kind::WEAPONS_POWERED)?,
        shields_powered_ms: total(conn, q, kind::SHIELDS_POWERED)?,
        boost_ms: total(conn, q, kind::BOOST)?,
        gimbals_locked_ms: total(conn, q, kind::GIMBALS_LOCKED)?,
        staggered_fire_ms: total(conn, q, kind::STAGGERED_FIRE)?,
        presets: grouped(conn, q, kind::WEAPON_PRESET)?,
        ..Default::default()
    };
    for key in kind::IFCS {
        let ms = total(conn, q, key)?;
        if ms > 0 {
            out.ifcs.push(Entry { key: key.into(), label: key.trim_start_matches("ifcs_").replace('_', " "), ms });
        }
    }
    out.ifcs.sort_by(|a, b| b.ms.cmp(&a.ms).then_with(|| a.key.cmp(&b.key)));
    let sql = format!(
        "SELECT kind, COUNT(*) FROM events WHERE kind IN ('power_off', 'shields_off', 'weapons_off') AND {}
         GROUP BY kind",
        event_filter(q)
    );
    let mut stmt = conn.prepare(&sql).map_err(err)?;
    let rows = stmt
        .query_map(params![q.from_ms, q.to_ms, q.channel, q.player, q.other(), q.list()], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
        })
        .map_err(err)?;
    for row in rows {
        let (key, n) = row.map_err(err)?;
        match key.as_str() {
            "power_off" => out.power_offs = n,
            "shields_off" => out.shield_offs = n,
            "weapons_off" => out.weapon_offs = n,
            _ => {}
        }
    }
    Ok(out)
}

fn client(conn: &Connection, q: &Query) -> Result<Vec<ClientBuild>, String> {
    let starts: &[u32] = if schema_version(conn) >= 11 { &FPS_BANDS } else { &[] };
    let bands: String = starts.iter().map(|s| format!(", SUM({})", crate::db::fps_band_column(*s))).collect();
    let sql = format!(
        "SELECT channel, branch, p4_change, SUM(cperf_n), SUM(cfps_sum), MIN(cfps_min), SUM(frame_ms_sum),
                MAX(frame_ms_max), SUM(main_ms_sum), SUM(render_ms_sum), SUM(gpu_ms_sum), MAX(vram_max_mb),
                MAX(vram_budget_mb){bands}
         FROM samples WHERE cperf_n > 0 AND {} GROUP BY channel, branch, p4_change ORDER BY MAX(end_ms) DESC",
        sample_filter(q)
    );
    let mut stmt = conn.prepare(&sql).map_err(err)?;
    let rows = stmt
        .query_map(params![q.from_ms, q.to_ms, q.channel, q.player, q.other(), q.list()], |r| {
            let frames: i64 = r.get(3)?;
            let avg = |sum: f64| if frames > 0 { sum / frames as f64 } else { 0.0 };
            let mut fps_bands = starts
                .iter()
                .enumerate()
                .map(|(i, start)| Ok(FpsBand { from_fps: *start, ms: r.get(13 + i)? }))
                .collect::<rusqlite::Result<Vec<_>>>()?;
            if fps_bands.iter().all(|b| b.ms == 0) {
                fps_bands.clear();
            }
            Ok(ClientBuild {
                channel: r.get(0)?,
                branch: r.get(1)?,
                p4_change: r.get(2)?,
                frames,
                fps_avg: avg(r.get(4)?),
                fps_min: r.get(5)?,
                frame_ms_avg: avg(r.get(6)?),
                frame_ms_max: r.get(7)?,
                main_ms_avg: avg(r.get(8)?),
                render_ms_avg: avg(r.get(9)?),
                gpu_ms_avg: avg(r.get(10)?),
                vram_max_mb: r.get(11)?,
                vram_budget_mb: r.get(12)?,
                fps_bands,
            })
        })
        .map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

fn crime(conn: &Connection, q: &Query) -> Result<Crime, String> {
    let levels = grouped(conn, q, crate::model::kind::CRIME)?;
    let wanted_ms = levels.iter().map(|e| e.ms).sum();
    let peak = levels.iter().filter_map(|e| e.key.parse::<i64>().ok()).max().unwrap_or(0);
    let mut levels = levels;
    levels.sort_by(|a, b| a.key.parse::<i64>().unwrap_or(0).cmp(&b.key.parse::<i64>().unwrap_or(0)));
    Ok(Crime { levels, wanted_ms, peak })
}

fn travel(conn: &Connection, q: &Query, traveling_ms: i64) -> Result<Travel, String> {
    let sql = format!(
        "SELECT COALESCE(detail, ''), COUNT(*), COALESCE(SUM(value), 0) FROM events
         WHERE kind = 'jump' AND {} GROUP BY detail",
        event_filter(q)
    );
    let mut stmt = conn.prepare(&sql).map_err(err)?;
    let rows = stmt
        .query_map(params![q.from_ms, q.to_ms, q.channel, q.player, q.other(), q.list()], |r| {
            Ok(Destination {
                name: r.get::<_, String>(0)?,
                jumps: r.get(1)?,
                distance_m: r.get(2)?,
            })
        })
        .map_err(err)?;
    let mut destinations: Vec<Destination> = rows.collect::<Result<_, _>>().map_err(err)?;
    for d in &mut destinations {
        if d.name.is_empty() {
            d.name = "Unknown".into();
        }
    }
    destinations.sort_by(|a, b| b.jumps.cmp(&a.jumps).then_with(|| b.distance_m.cmp(&a.distance_m)).then_with(|| a.name.cmp(&b.name)));
    let jumps = destinations.iter().map(|d| d.jumps).sum();
    let total_m = destinations.iter().map(|d| d.distance_m).sum();
    Ok(Travel { jumps, total_m, avg_ms: if jumps > 0 { traveling_ms / jumps } else { 0 }, destinations })
}

fn combat(conn: &Connection, q: &Query) -> Result<Combat, String> {
    let sql = format!(
        "SELECT vehicle, SUM(hull_lost), SUM(shield_collapses), SUM(decoys_used), SUM(noise_used) FROM samples
         WHERE vehicle IS NOT NULL AND {} GROUP BY vehicle",
                sample_filter(q)
    );
    let mut stmt = conn.prepare(&sql).map_err(err)?;
    let rows = stmt
        .query_map(params![q.from_ms, q.to_ms, q.channel, q.player, q.other(), q.list()], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?, r.get::<_, i64>(4)?))
        })
        .map_err(err)?;
    let mut out = Combat::default();
    let mut by_class: HashMap<String, CombatVehicle> = HashMap::new();
    for row in rows {
        let (vehicle, hull, collapses, decoys, noise) = row.map_err(err)?;
        out.hull_lost_permille += hull;
        out.shield_collapses += collapses;
        out.decoys_used += decoys;
        out.noise_used += noise;
        let (class, label) = class_label(&vehicle);
        let entry = by_class.entry(class.clone()).or_insert(CombatVehicle {
            class,
            label,
            hull_lost_permille: 0,
            shield_collapses: 0,
        });
        entry.hull_lost_permille += hull;
        entry.shield_collapses += collapses;
    }
    let mut vehicles: Vec<CombatVehicle> =
        by_class.into_values().filter(|v| v.hull_lost_permille > 0 || v.shield_collapses > 0).collect();
    vehicles.sort_by(|a, b| b.hull_lost_permille.cmp(&a.hull_lost_permille).then_with(|| a.class.cmp(&b.class)));
    out.vehicles = vehicles;
    Ok(out)
}

fn network(conn: &Connection, q: &Query) -> Result<Vec<ShardNetwork>, String> {
    let sql = format!(
        "SELECT shard_id, MAX(shard_name), SUM(loss_n), SUM(fps_sum), SUM(fps_n), MIN(fps_min), SUM(ping_sum),
                SUM(ping_n), MAX(ping_max), SUM(loss_sum), MAX(loss_max), SUM(hitches)
         FROM samples WHERE shard_id IS NOT NULL AND shard_id <> '' AND {}
         GROUP BY shard_id HAVING SUM(loss_n) > 0 ORDER BY SUM(loss_n) DESC",
        sample_filter(q)
    );
    let mut stmt = conn.prepare(&sql).map_err(err)?;
    let rows = stmt
        .query_map(params![q.from_ms, q.to_ms, q.channel, q.player, q.other(), q.list()], |r| {
            let frames: i64 = r.get(2)?;
            let fps_n: i64 = r.get(4)?;
            let ping_n: i64 = r.get(7)?;
            let id: String = r.get(0)?;
            let name: Option<String> = r.get(1)?;
            Ok(ShardNetwork {
                name: name.filter(|n| !n.is_empty()).unwrap_or_else(|| id.clone()),
                id,
                frames,
                fps_avg: (fps_n > 0).then(|| r.get::<_, f64>(3).unwrap_or(0.0) / fps_n as f64),
                fps_min: r.get(5)?,
                ping_avg: (ping_n > 0).then(|| r.get::<_, f64>(6).unwrap_or(0.0) / ping_n as f64),
                ping_max: r.get(8)?,
                loss_avg: r.get::<_, f64>(9)? / frames.max(1) as f64,
                loss_max: r.get(10)?,
                hitches: r.get(11)?,
            })
        })
        .map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

fn schema_version(conn: &Connection) -> i32 {
    conn.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap_or(0)
}

/// The aUEC table for one backend (`LIVE` or `PTU`; `None` for all of them): the newest `limit` changes and the
/// total number.
pub fn money_transactions(
    path: &Path,
    q: &Query,
    backend: Option<&str>,
    limit: i64,
) -> Result<Page<crate::money_query::Transaction>, String> {
    let Some(conn) = open_read(path)? else { return Ok(Page::default()) };
    if schema_version(&conn) < 6 {
        return Ok(Page::default());
    }
    let backend_only = match backend {
        None | Some("") => None,
        Some("LIVE") => Some(crate::wipes::LIVE),
        Some("PTU") => Some(crate::wipes::PTU),
        Some(other) => return Err(format!("unknown backend {other}")),
    };
    let q = &Query { backend_only, ..with_schema(&conn, q) };
    crate::money_query::transactions(&conn, q, limit)
}

/// The query with the flags for what this (possibly older) database lacks.
pub(crate) fn with_schema(conn: &Connection, q: &Query) -> Query {
    Query { no_build_columns: schema_version(conn) < 3, no_wipes: schema_version(conn) < 8, ..q.clone() }
}

/// Summarises the recorded history for a range. An empty summary when nothing was recorded yet.
pub fn summary(path: &Path, q: &Query) -> Result<Summary, String> {
    let mut out = Summary { from_ms: q.from_ms, to_ms: q.to_ms, ..Default::default() };
    let Some(conn) = open_read(path)? else { return Ok(out) };
    let q = &with_schema(&conn, q);
    out.recorded = true;
    out.play = Play {
        running_ms: total(&conn, q, crate::model::kind::RUNNING)?,
        in_game_ms: total(&conn, q, crate::model::kind::IN_GAME)?,
        ..game_state_play(&conn, q)?
    };
    out.environments = environments(&conn, q)?;
    out.operator_modes = grouped(&conn, q, crate::model::kind::OPERATOR_MODE)?;
    out.quantum = grouped(&conn, q, crate::model::kind::QUANTUM)?;
    out.shards = grouped(&conn, q, crate::model::kind::SHARD)?;
    out.locations = grouped(&conn, q, crate::model::kind::LOCATION)?
        .into_iter()
        .map(|e| LocationEntry { path: e.label.split(PATH_SEPARATOR).map(str::to_string).collect(), ms: e.ms })
        .collect();
    out.vehicles = vehicles(&conn, q)?;
    out.deaths = deaths(&conn, q)?;
    let v4 = schema_version(&conn) >= 4;
    // Statistics added in schema v2 only exist once a recorder has upgraded the database.
    if schema_version(&conn) >= 2 {
        (out.economy, out.economy_backends) = economy(&conn, q)?;
        if schema_version(&conn) >= 6 {
            out.economy.breakdown = crate::money_query::breakdown(&conn, q)?;
            for b in &mut out.economy_backends {
                let only = match b.backend.as_str() {
                    "LIVE" => crate::wipes::LIVE,
                    "PTU" => crate::wipes::PTU,
                    _ => continue,
                };
                b.economy.breakdown = crate::money_query::breakdown(&conn, &Query { backend_only: Some(only), ..q.clone() })?;
            }
        }
        if !q.no_wipes {
            out.wipes = crate::wipes::list_wipes(&conn)?;
        }
        out.ship = ship(&conn, q, v4)?;
        let locomotion = grouped(&conn, q, crate::model::kind::LOCOMOTION)?;
        out.foot = Foot {
            time_split: time_split(&conn, q, &locomotion)?,
            locomotion,
            game_modes: grouped(&conn, q, crate::model::kind::GAME_MODE)?,
            menu_ms: total(&conn, q, crate::model::kind::MENU)?,
        };
        out.crime = crime(&conn, q)?;
        let traveling = out.quantum.iter().find(|e| e.key == "traveling").map_or(0, |e| e.ms);
        out.travel = travel(&conn, q, traveling)?;
        out.combat = combat(&conn, q)?;
        out.network = network(&conn, q)?;
    }
    if v4 {
        out.contract_stats = contract_stats(&conn, q)?;
        out.contract_givers = contract_givers(&conn, q, schema_version(&conn) >= 6)?;
        out.survival = survival(&conn, q)?;
        out.systems = systems(&conn, q)?;
        out.client = client(&conn, q)?;
    }
    // Game.log events only exist once a recorder has upgraded the database to schema v5.
    if schema_version(&conn) >= 5 {
        out.game_log = crate::log_query::game_log(&conn, q)?;
    }
    out.cockpit = crate::cockpit_query::cockpit(&conn, q, schema_version(&conn) >= 7)?;
    Ok(out)
}

/// Players, channels and the recorded time span, for the page's filters and the "All time" range.
pub fn identities(path: &Path) -> Result<Identities, String> {
    let Some(conn) = open_read(path)? else { return Ok(Identities::default()) };
    let list = |sql: &str| -> Result<Vec<String>, String> {
        let mut stmt = conn.prepare(sql).map_err(err)?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0)).map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)
    };
    let (first_ms, last_ms) = conn
        .query_row("SELECT MIN(start_ms), MAX(end_ms) FROM intervals", [], |r| {
            Ok((r.get::<_, Option<i64>>(0)?, r.get::<_, Option<i64>>(1)?))
        })
        .map_err(err)?;
    Ok(Identities {
        players: list("SELECT DISTINCT player FROM intervals WHERE player IS NOT NULL AND player <> '' ORDER BY player")?,
        channels: list("SELECT DISTINCT channel FROM intervals WHERE channel IS NOT NULL AND channel <> '' ORDER BY channel")?,
        branches: if schema_version(&conn) >= 3 {
            list("SELECT DISTINCT branch FROM intervals WHERE branch IS NOT NULL AND branch <> '' ORDER BY branch")?
        } else {
            Vec::new()
        },
        first_ms,
        last_ms,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn death_rows(path: &Path, q: &Query) -> Vec<EventEntry> {
        let conn = open_read(path).unwrap().unwrap();
        death_events(&conn, &with_schema(&conn, q), 100).unwrap().rows
    }

    fn contract_rows(path: &Path, q: &Query, giver: Option<&str>) -> Vec<ContractEntry> {
        let conn = open_read(path).unwrap().unwrap();
        contract_list(&conn, &with_schema(&conn, q), giver, 100).unwrap().rows
    }

    fn track_rows(path: &Path, q: &Query) -> Vec<TrackEntry> {
        let conn = open_read(path).unwrap().unwrap();
        unmatched_tracks(&conn, &with_schema(&conn, q), 100).unwrap().rows
    }
    use crate::db::{self, SqliteSink, tests::temp_db};
    use crate::model::{
        ActorObs, ContractObs, EventKind, Frame, GameObs, PerfObs, Place, ShardObs, SurvivalObs, VehicleObs, WeaponsObs,
        kind,
    };
    use crate::tracker::{GameProcess, Tracker};

    fn actor(player: &str, mode: &str, places: &[(&str, &str)]) -> ActorObs {
        ActorObs {
            player: player.into(),
            operator_mode: Some(mode.into()),
            crew_role: Some("pilot".into()),
            location: places.iter().map(|(i, n)| Place { id: (*i).into(), name: (*n).into() }).collect(),
            contract: Some(ContractObs { id: "c1".into(), title: "Haul".into(), giver_name: "Giver".into(), ..Default::default() }),
            ..Default::default()
        }
    }

    fn ship(name: &str, q: &str) -> VehicleObs {
        VehicleObs { name: name.into(), class_name: "DRAK_Clipper".into(), quantum_state: Some(q.into()), ..Default::default() }
    }

    /// Plays 100 s of synthetic history starting at t = 1 000 000.
    fn history(path: &Path) {
        let mut t = Tracker::new(SqliteSink::new(db::open(path).unwrap()));
        let base = 1_000_000;
        t.set_process(
            base,
            Some(&GameProcess {
                channel: Some("LIVE".into()),
                branch: Some("sc-alpha-5.0.0".into()),
                p4_change: Some("100".into()),
                ..Default::default()
            }),
        );
        let game = Some(GameObs {
            state: Some("in_game".into()),
            shard: Some(ShardObs { id: "sh1".into(), name: "Shard One".into() }),
            ..Default::default()
        });
        let area = [("stanton", "Stanton"), ("crusader", "Crusader")];
        t.apply(
            base + 10_000,
            &Frame { actor: Some(actor("Kraken", "flight", &area)), vehicle: Some(ship("DRAK_Clipper_1", "idle")), game: game.clone(), events: vec![], ..Default::default() },
        );
        t.apply(
            base + 40_000,
            &Frame { actor: Some(actor("Kraken", "flight", &area)), vehicle: Some(ship("DRAK_Clipper_1", "traveling")), ..Default::default() },
        );
        t.apply(
            base + 60_000,
            &Frame {
                actor: Some(actor("Kraken", "mining", &[("stanton", "Stanton"), ("hurston", "Hurston")])),
                vehicle: Some(ship("DRAK_Clipper_2", "idle")),
                events: vec![EventKind::Downed, EventKind::Dead],
                ..Default::default()
            },
        );
        t.apply(base + 90_000, &Frame { actor: Some(actor("Kraken", "mining", &[("stanton", "Stanton"), ("hurston", "Hurston")])), ..Default::default() });
        t.set_process(base + 100_000, None);
    }

    fn q(from: i64, to: i64) -> Query {
        Query { from_ms: from, to_ms: to, ..Default::default() }
    }

    /// Loading (10 s) → in game (50 s) → front end (10 s) → loading (5 s) → in game (15 s), inside 100 s of running.
    fn state_history(path: &Path) {
        let mut t = Tracker::new(SqliteSink::new(db::open(path).unwrap()));
        let base = 1_000_000;
        t.set_process(base, Some(&GameProcess { channel: Some("LIVE".into()), ..Default::default() }));
        let state = |s: &str| Frame { game: Some(GameObs { state: Some(s.into()), shard: None, ..Default::default() }), ..Default::default() };
        t.apply(base, &state("loading"));
        t.apply(base + 10_000, &state("in_game"));
        t.apply(base + 60_000, &state("front_end"));
        t.apply(base + 70_000, &state("loading"));
        t.apply(base + 75_000, &state("in_game"));
        t.apply(base + 90_000, &state("in_game"));
        t.set_process(base + 100_000, None);
    }

    #[test]
    fn splits_play_time_by_game_state_and_counts_loads() {
        let path = temp_db("states");
        state_history(&path);
        let s = summary(&path, &q(0, i64::MAX / 4)).unwrap();
        assert_eq!(s.play.running_ms, 100_000);
        assert_eq!(s.play.loading_ms, 15_000);
        assert_eq!(s.play.front_end_ms, 10_000);
        assert_eq!(s.play.in_game_ms, 65_000);
        assert_eq!((s.play.loads, s.play.longest_load_ms), (2, 10_000));

        let live = Query { channel: Some("LIVE".into()), ..q(0, i64::MAX / 4) };
        assert_eq!(summary(&path, &live).unwrap().play.loads, 2);
        let ptu = Query { channel: Some("PTU".into()), ..q(0, i64::MAX / 4) };
        let none = summary(&path, &ptu).unwrap().play;
        assert_eq!((none.loads, none.loading_ms, none.front_end_ms, none.longest_load_ms), (0, 0, 0, 0));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn load_stats_are_clipped_to_the_range() {
        let path = temp_db("states_range");
        state_history(&path);
        let base = 1_000_000;
        // Cuts the first load to its last 5 s and the front end to its first 5 s.
        let s = summary(&path, &q(base + 5_000, base + 65_000)).unwrap();
        assert_eq!((s.play.loading_ms, s.play.front_end_ms), (5_000, 5_000));
        assert_eq!((s.play.loads, s.play.longest_load_ms), (1, 5_000));
        // A window with no loading.
        let s = summary(&path, &q(base + 20_000, base + 50_000)).unwrap();
        assert_eq!((s.play.loads, s.play.longest_load_ms, s.play.loading_ms), (0, 0, 0));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// LIVE 100 s (20 s loading), PTU 50 s (10 s loading), a custom folder 30 s and an unknown channel 20 s.
    fn environment_history(path: &Path) {
        let mut t = Tracker::new(SqliteSink::new(db::open(path).unwrap()));
        let state = |s: &str| Frame { game: Some(GameObs { state: Some(s.into()), shard: None, ..Default::default() }), ..Default::default() };
        let mut at = 0;
        for (channel, secs, loading) in [(Some("LIVE"), 100, 20), (Some("PTU"), 50, 10), (Some("SANDBOX"), 30, 5), (None, 20, 0)] {
            let base = 1_000_000 + at;
            t.set_process(base, Some(&GameProcess { channel: channel.map(Into::into), ..Default::default() }));
            t.apply(base, &state(if loading > 0 { "loading" } else { "in_game" }));
            if loading > 0 {
                t.apply(base + loading * 1000, &state("in_game"));
            }
            t.apply(base + secs * 1000, &state("in_game"));
            t.set_process(base + secs * 1000, None);
            at += secs * 1000 + 10_000;
        }
    }

    #[test]
    fn splits_running_time_by_environment() {
        let path = temp_db("envs");
        environment_history(&path);
        let all = i64::MAX / 4;
        let s = summary(&path, &q(0, i64::MAX / 4)).unwrap();
        let ms = |k: &str| s.environments.iter().find(|e| e.key == k).map(|e| e.ms);
        assert_eq!((ms("LIVE"), ms("PTU"), ms("SANDBOX"), ms("")), (Some(100_000), Some(50_000), Some(30_000), Some(20_000)));
        assert_eq!(s.play.running_ms, 200_000);

        let ptu = summary(&path, &Query { channel: Some("PTU".into()), ..q(0, all) }).unwrap();
        assert_eq!(ptu.environments.len(), 1, "the channel filter collapses the breakdown");
        assert_eq!((ptu.play.running_ms, ptu.play.loading_ms, ptu.play.loads), (50_000, 10_000, 1));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn other_matches_blank_and_unnamed_channels_only() {
        let path = temp_db("envs_other");
        environment_history(&path);
        let all = i64::MAX / 4;
        let other = summary(&path, &Query { channel_other: true, ..q(0, all) }).unwrap();
        assert_eq!(other.play.running_ms, 50_000, "custom folder plus unknown channel");
        assert_eq!((other.play.loading_ms, other.play.loads), (5_000, 1));
        let mut keys: Vec<_> = other.environments.iter().map(|e| e.key.as_str()).collect();
        keys.sort();
        assert_eq!(keys, ["", "SANDBOX"]);

        let named = Query { channel: Some("LIVE".into()), channel_other: true, ..q(0, all) };
        assert_eq!(summary(&path, &named).unwrap().play.running_ms, 100_000, "a specific channel wins over other");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn channel_list_matches_any_listed_channel() {
        let path = temp_db("envs_list");
        environment_history(&path);
        let all = i64::MAX / 4;
        let list = |names: &[&str]| Query { channels: names.iter().map(|n| n.to_string()).collect(), ..q(0, all) };
        let both = summary(&path, &list(&["PTU", "SANDBOX"])).unwrap().play;
        assert_eq!((both.running_ms, both.loading_ms, both.loads), (80_000, 15_000, 2));
        assert_eq!(summary(&path, &list(&[])).unwrap().play.running_ms, 200_000, "an empty list is no filter");
        assert_eq!(summary(&path, &list(&["NOPE"])).unwrap().play.running_ms, 0);

        let single = Query { channel: Some("LIVE".into()), ..list(&["PTU"]) };
        assert_eq!(summary(&path, &single).unwrap().play.running_ms, 100_000, "a specific channel wins over the list");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    fn v2_frame(bal: i64, speed: f32, hull: f32, shield: f32, quantum: &str, remaining: f64) -> Frame {
        let mut a = actor("Kraken", "flight", &[]);
        a.uec_balance = Some(bal);
        a.locomotion = Some("seated".into());
        a.crime_stat = 2;
        let mut v = ship("DRAK_Clipper_1", quantum);
        v.speed = Some(speed);
        v.g_force = Some(1.5);
        v.hull = Some(hull);
        v.shield_level = shield;
        v.master_mode = Some("scm".into());
        v.landed = Some(false);
        v.quantum_remaining_m = remaining;
        v.quantum_destination = Some("Hurston".into());
        Frame {
            actor: Some(a),
            vehicle: Some(v),
            game: Some(GameObs {
                state: Some("in_game".into()),
                shard: Some(ShardObs { id: "s1".into(), name: "Shard One".into() }),
                game_mode: Some("pu".into()),
                perf: Some(crate::model::PerfObs { server_fps: 30.0, ping_ms: 50.0, loss_pct: 1.0, ..Default::default() }),
                ..Default::default()
            }),
            countermeasures: Some(vec![("decoy".into(), 8)]),
            ..Default::default()
        }
    }

    fn v2_history(path: &Path) {
        let mut t = Tracker::new(SqliteSink::new(db::open(path).unwrap()));
        let base = 1_000_000;
        t.set_process(base, Some(&GameProcess { channel: Some("LIVE".into()), ..Default::default() }));
        let s = |secs: i64| base + secs * 1000;
        t.apply(s(0), &v2_frame(1_000, 100.0, 1.0, 1.0, "idle", 0.0));
        t.apply(s(1), &v2_frame(1_000, 200.0, 1.0, 1.0, "idle", 0.0));
        t.apply(s(2), &v2_frame(1_500, 200.0, 0.9, 1.0, "idle", 0.0));
        t.apply(s(10), &v2_frame(1_100, 9_999.0, 0.9, 1.0, "traveling", 9_000_000.0));
        t.apply(s(11), &v2_frame(1_100, 9_999.0, 0.9, 1.0, "traveling", 5_000_000.0));
        t.apply(s(12), &v2_frame(1_100, 100.0, 0.9, 1.0, "cooldown", 0.0));
        t.apply(s(15), &v2_frame(1_100, 100.0, 0.9, 0.0, "idle", 0.0));
        t.finish(s(20));
        t.set_process(s(20), None);
    }

    #[test]
    fn time_split_covers_walking_eva_and_each_vehicle_type() {
        let path = temp_db("time_split");
        let mut t = Tracker::new(SqliteSink::new(db::open(&path).unwrap()));
        let base = 1_000_000;
        t.set_process(base, Some(&GameProcess { channel: Some("LIVE".into()), ..Default::default() }));
        let s = |secs: i64| base + secs * 1000;
        let frame = |loco: &str, vehicle: Option<VehicleObs>| {
            let mut a = actor("Kraken", "flight", &[]);
            a.locomotion = Some(loco.into());
            Frame { actor: Some(a), vehicle, game: Some(GameObs { state: Some("in_game".into()), ..Default::default() }), ..Default::default() }
        };
        let typed = |class: &str, ty: Option<&str>| VehicleObs {
            name: format!("{class}_1"),
            class_name: class.into(),
            vehicle_type: ty.map(String::from),
            ..ship("", "idle")
        };
        t.apply(s(0), &frame("on_foot", None));
        t.apply(s(2), &frame("seated", Some(typed("DRAK_Clipper", Some("spaceship")))));
        t.apply(s(6), &frame("seated", Some(typed("MRAI_Pulse", Some("gravlev")))));
        t.apply(s(10), &frame("eva", None));
        t.apply(s(11), &frame("seated", Some(typed("MISC_Pelican", Some("ground")))));
        t.apply(s(12), &frame("on_foot", None));
        t.finish(s(12));
        t.set_process(s(12), None);

        let split = summary(&path, &q(0, i64::MAX / 4)).unwrap().foot.time_split;
        let got: Vec<(&str, i64)> = split.iter().map(|e| (e.key.as_str(), e.ms)).collect();
        assert_eq!(got, [("on_foot", 2_000), ("eva", 1_000), ("spaceship", 4_000), ("ground", 1_000), ("gravlev", 4_000)]);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn summarises_the_v2_statistics() {
        let path = temp_db("v2");
        v2_history(&path);
        let all = i64::MAX / 4;
        let s = summary(&path, &q(0, i64::MAX / 4)).unwrap();

        let e = &s.economy;
        assert_eq!((e.changes, e.net, e.gained, e.spent), (2, 100, 500, 400));
        assert_eq!((e.start_balance, e.end_balance), (Some(1_000), Some(1_100)));
        assert_eq!(e.biggest_gain.as_ref().unwrap().delta, 500);
        assert_eq!(e.biggest_loss.as_ref().unwrap().delta, -400);
        assert_eq!(e.series.iter().map(|p| p.balance).collect::<Vec<_>>(), [1_500, 1_100]);

        assert_eq!(s.ship.top_speed, 200.0, "quantum travel speed is excluded");
        assert_eq!(s.ship.max_g, 1.5);
        assert_eq!(s.ship.distance_m, 200.0 + 200.0 + 100.0 + 100.0, "a long gap only counts for one second");
        assert!(s.ship.flying_ms > 0 && s.ship.landed_ms == 0);
        assert_eq!(s.ship.vehicles[0].label, "DRAK Clipper");

        let page = ship_vehicles(&path, &q(0, all), ShipSort::Distance, true, 10).unwrap();
        assert_eq!(page.total, s.ship.vehicles.len() as i64);
        assert_eq!(page.rows[0].label, "DRAK Clipper");
        assert!(page.rows[0].seated_ms > 0);
        let bottom = ship_vehicles(&path, &q(0, all), ShipSort::Distance, false, 1).unwrap();
        assert_eq!(bottom.rows.len(), 1);
        assert_eq!(bottom.rows[0].class, page.rows.last().unwrap().class, "ascending gives the true bottom");

        assert_eq!(s.foot.locomotion[0].key, "seated");
        assert_eq!(s.foot.game_modes[0].key, "pu");
        assert_eq!((s.crime.peak, s.crime.levels[0].key.as_str()), (2, "2"));
        assert!(s.crime.wanted_ms > 0);

        assert_eq!((s.travel.jumps, s.travel.total_m), (1, 9_000_000));
        assert_eq!(s.travel.destinations[0].name, "Hurston");
        assert!(s.travel.avg_ms > 0);

        assert_eq!((s.combat.hull_lost_permille, s.combat.shield_collapses), (100, 1));
        assert_eq!(s.combat.vehicles[0].class, "DRAK_Clipper");

        assert_eq!(s.network.len(), 1);
        let n = &s.network[0];
        assert_eq!((n.id.as_str(), n.name.as_str()), ("s1", "Shard One"));
        assert_eq!((n.fps_avg, n.fps_min, n.ping_avg, n.ping_max, n.loss_max), (Some(30.0), Some(30.0), Some(50.0), 50.0, 1.0));
        assert_eq!(n.hitches, 0);

        assert_eq!(death_rows(&path, &q(0, i64::MAX / 4)).len(), 0, "balance and jump events are not in the downed and dead list");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// A seated frame with the readings the v4 statistics are built from.
    fn v4_frame(hydrogen: f32, speed: f32, altitude: f32, weapons_powered: bool, hunger: f32, contract: Option<(u32, u32)>) -> Frame {
        let mut a = actor("K", "flight", &[]);
        a.contract = contract.map(|(done, total)| ContractObs {
            id: "c1".into(),
            title: "Haul".into(),
            giver_name: "G".into(),
            objectives_completed: done,
            objectives_total: total,
            ends_at_ms: 0,
        });
        a.survival = Some(SurvivalObs {
            hunger: Some(hunger),
            thirst: Some(0.9),
            oxygen: Some(1.0),
            heart_rate: 80.0 + speed / 10.0,
            intoxication: 0,
            breathable: Some(true),
        });
        Frame {
            actor: Some(a),
            vehicle: Some(VehicleObs {
                name: "DRAK_Clipper_1".into(),
                class_name: "DRAK_Clipper".into(),
                master_mode: Some("scm".into()),
                speed: Some(speed),
                hydrogen_fuel: Some(hydrogen),
                quantum_fuel: Some(50.0),
                altitude: Some(altitude),
                boosting: speed > 150.0,
                powerplants_on: Some(true),
                weapons_powered: Some(weapons_powered),
                shields_powered: Some(true),
                ifcs: vec![(kind::IFCS_ESP, true), (kind::IFCS_DECOUPLED, false)],
                ..Default::default()
            }),
            weapons: Some(WeaponsObs { preset: Some("Alpha".into()), gimbals_locked: true, staggered_fire: false }),
            game: Some(GameObs {
                state: Some("in_game".into()),
                shard: Some(ShardObs { id: "s1".into(), name: String::new() }),
                perf: Some(PerfObs {
                    client_fps: 60.0,
                    frame_ms: 16.0,
                    main_ms: 8.0,
                    render_ms: 6.0,
                    gpu_ms: 12.0,
                    vram_used_mb: 9_000,
                    vram_budget_mb: 15_000,
                    ..Default::default()
                }),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    fn v4_history(path: &Path) {
        let mut t = Tracker::new(SqliteSink::new(db::open(path).unwrap()));
        let base = 1_000_000;
        t.set_process(base, Some(&GameProcess { channel: Some("LIVE".into()), branch: Some("sc-alpha-4.5".into()), ..Default::default() }));
        let s = |secs: i64| base + secs * 1000;
        t.apply(s(0), &v4_frame(100.0, 100.0, 500.0, true, 0.9, Some((0, 3))));
        t.apply(s(1), &v4_frame(90.0, 200.0, 1_500.0, true, 0.9, Some((1, 3))));
        // Refuelling raises the level and is not subtracted.
        t.apply(s(2), &v4_frame(95.0, 200.0, 1_500.0, true, 0.2, Some((2, 3))));
        t.apply(s(3), &v4_frame(93.0, 200.0, 1_500.0, false, 0.2, Some((3, 3))));
        // The contract disappears with every objective done.
        t.apply(s(4), &v4_frame(93.0, 200.0, 1_500.0, false, 0.2, None));
        t.finish(s(5));
        t.set_process(s(5), None);
    }

    #[test]
    fn summarises_the_v4_statistics() {
        let path = temp_db("v4");
        v4_history(&path);
        let s = summary(&path, &q(0, i64::MAX / 4)).unwrap();

        let v = &s.ship.vehicles[0];
        assert!((v.hydrogen_used - 12.0).abs() < 1e-4, "10 burned, 2 burned, the refuel is ignored: {}", v.hydrogen_used);
        assert_eq!(v.quantum_fuel_used, 0.0);
        assert_eq!((v.max_altitude, v.top_speed), (1_500.0, 200.0));
        assert!((v.avg_speed - 180.0).abs() < 1e-6);
        assert!((s.ship.avg_speed - 180.0).abs() < 1e-6 && s.ship.max_altitude == 1_500.0);

        assert!(s.survival.conditions.iter().any(|e| e.key == "hungry" && e.ms > 0));
        assert!(!s.survival.conditions.iter().any(|e| e.key == "low_oxygen"));
        assert_eq!(s.survival.max_heart_rate, 100.0);
        assert!((s.survival.avg_heart_rate - 98.0).abs() < 1e-6);

        let sys = &s.systems;
        assert_eq!(sys.weapons_powered_ms, 3_000);
        assert_eq!((sys.weapon_offs, sys.shield_offs, sys.power_offs), (1, 0, 0));
        assert_eq!(sys.presets[0].key, "Alpha");
        assert!(sys.gimbals_locked_ms > 0 && sys.boost_ms > 0 && sys.staggered_fire_ms == 0);
        assert_eq!(sys.ifcs.iter().map(|e| e.key.as_str()).collect::<Vec<_>>(), ["ifcs_esp"]);

        // Without Game.log there are no missions: the tracked contract is listed as tracked, with no outcome guessed.
        assert_eq!(s.contract_stats.completed + s.contract_stats.open, 0);
        assert_eq!((s.contract_stats.tracked_ms, s.contract_stats.unmatched_tracks), (4_000, 1));
        let tracks = track_rows(&path, &q(0, i64::MAX / 4));
        assert_eq!((tracks[0].objectives_completed, tracks[0].objectives_total), (Some(3), Some(3)));
        assert_eq!(tracks[0].link.as_deref(), None, "not linked until missions are rebuilt");

        let b = &s.client[0];
        assert_eq!((b.channel.as_deref(), b.branch.as_deref(), b.frames), (Some("LIVE"), Some("sc-alpha-4.5"), 5));
        assert_eq!((b.fps_avg, b.fps_min, b.frame_ms_avg, b.gpu_ms_avg), (60.0, Some(60.0), 16.0, 12.0));
        assert_eq!((b.vram_max_mb, b.vram_budget_mb), (9_000.0, 15_000.0));
        assert_eq!(b.fps_bands.len(), FPS_BANDS.len());
        let spent: Vec<_> = b.fps_bands.iter().filter(|f| f.ms > 0).copied().collect();
        assert_eq!(spent, [FpsBand { from_fps: 60, ms: 4_000 }]);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// Inserts a mission and, when `giver` is given, a tracking stint linked to it.
    fn mission(conn: &Connection, id: &str, accepted: i64, ended: Option<i64>, outcome: Option<&str>, giver: Option<&str>) {
        conn.execute(
            "INSERT INTO missions (mission_id, title, accepted_ms, last_announced_ms, ended_ms, outcome, source)
             VALUES (?1, ?1, ?2, ?2, ?3, ?4, 'log')",
            params![id, accepted, ended, outcome],
        )
        .unwrap();
        if let Some(giver) = giver {
            conn.execute(
                "INSERT INTO contract_tracks (contract_id, title, giver_name, start_ms, end_ms, mission_id, link)
                 VALUES ('c', ?1, ?2, ?3, ?3 + 500, ?1, 'auto')",
                params![id, giver, accepted],
            )
            .unwrap();
        }
    }

    #[test]
    fn groups_contract_outcomes_and_payouts_by_giver() {
        let path = temp_db("givers");
        let conn = db::open(&path).unwrap();
        mission(&conn, "m-a", 1_000, Some(61_000), Some("completed"), Some("Giver A"));
        mission(&conn, "m-b", 2_000, Some(32_000), Some("completed"), Some("Giver A"));
        mission(&conn, "m-c", 3_000, Some(4_000), Some("failed"), Some("Giver A"));
        mission(&conn, "m-d", 5_000, Some(6_000), Some("expired"), Some("Giver B"));
        mission(&conn, "m-e", 7_000, None, None, Some("Giver B"));
        mission(&conn, "m-f", 9_000, Some(10_000), Some("lost"), None);
        for (mission, value) in [("m-a", 5_000_i64), ("m-b", 7_000)] {
            conn.execute(
                "INSERT INTO events (kind, at_ms, value, category, ref_id) VALUES ('uec', 1, ?1, 'contract_payout', ?2)",
                params![value, mission],
            )
            .unwrap();
        }
        drop(conn);

        let givers = summary(&path, &q(0, i64::MAX / 4)).unwrap().contract_givers;
        assert_eq!(givers.iter().map(|g| (g.giver_name.as_str(), g.total)).collect::<Vec<_>>(), [("Giver A", 3), ("Giver B", 2), ("", 1)]);
        let a = &givers[0];
        assert_eq!((a.completed, a.failed, a.completed_avg_ms, a.payout), (2, 1, 45_000, Some(12_000)));
        let b = &givers[1];
        assert_eq!((b.expired, b.open, b.completed_avg_ms, b.payout), (1, 1, 0, None));
        assert_eq!(givers[2].lost, 1, "missions the telemetry never tracked have no giver");

        let narrow = summary(&path, &q(0, 4_000)).unwrap().contract_givers;
        assert_eq!(narrow.iter().map(|g| (g.giver_name.as_str(), g.total)).collect::<Vec<_>>(), [("Giver A", 3)]);
        let later = summary(&path, &q(100_000, 200_000)).unwrap().contract_givers;
        assert_eq!(later.iter().map(|g| (g.giver_name.as_str(), g.open)).collect::<Vec<_>>(), [("Giver B", 1)], "an open mission stays in later ranges");
        let rows = contract_rows(&path, &q(0, i64::MAX / 4), Some("Giver A"));
        assert_eq!(rows.iter().map(|r| r.mission_id.as_deref().unwrap()).collect::<Vec<_>>(), ["m-c", "m-b", "m-a"]);
        assert_eq!((rows[2].payout, rows[2].tracked_ms), (Some(5_000), Some(500)));
        assert_eq!(contract_rows(&path, &q(0, i64::MAX / 4), Some("")).len(), 1, "blank is the unnamed giver");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_database_not_yet_upgraded_lists_its_tracked_contracts() {
        let path = temp_db("v8_read");
        let conn = db::open(&path).unwrap();
        conn.execute_batch(
            "INSERT INTO contracts (contract_id, title, giver_name, first_seen_ms, last_seen_ms, outcome, mission_id)
                 VALUES ('a', 'Haul', 'G', 1000, 61000, 'completed', 'm-a'), ('b', 'Haul', 'G', 2000, 3000, 'dropped', NULL);
             PRAGMA user_version = 8;",
        )
        .unwrap();
        drop(conn);
        let s = summary(&path, &q(0, i64::MAX / 4)).unwrap();
        assert_eq!((s.contract_stats.completed, s.contract_stats.dropped, s.contract_stats.tracked_ms), (1, 1, 61_000));
        let rows = contract_rows(&path, &q(0, i64::MAX / 4), None);
        assert_eq!(rows[0].mission_id.as_deref(), Some("m-a"));
        assert_eq!((rows[0].source.as_deref(), rows[0].tracked_ms), (Some("telemetry"), Some(60_000)));
        assert_eq!(rows[1].ended_ms, Some(3_000));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn an_older_database_is_upgraded_and_reads_without_the_v4_sections() {
        let path = temp_db("v3_upgrade");
        drop(db::open(&path).unwrap());
        {
            let conn = Connection::open(&path).unwrap();
            for column in ["outcome", "objectives_done", "objectives_total", "ends_at_ms"] {
                conn.execute(&format!("ALTER TABLE contracts DROP COLUMN {column}"), []).unwrap();
            }
            for column in ["hydrogen_used", "cperf_n", "heart_n"] {
                conn.execute(&format!("ALTER TABLE samples DROP COLUMN {column}"), []).unwrap();
            }
            conn.pragma_update(None, "user_version", 3).unwrap();
        }
        let s = summary(&path, &q(0, i64::MAX / 4)).unwrap();
        assert!(s.recorded && s.client.is_empty() && s.systems == Systems::default());

        // The next recorder to open the database adds the columns back and the new sections work.
        v4_history(&path);
        let s = summary(&path, &q(0, i64::MAX / 4)).unwrap();
        assert_eq!(s.contract_stats.tracked_ms, 4_000);
        assert!(s.ship.vehicles[0].hydrogen_used > 0.0);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn samples_from_before_v11_have_no_time_per_frame_rate() {
        let path = temp_db("v11_upgrade");
        v4_history(&path);
        {
            let conn = Connection::open(&path).unwrap();
            for start in FPS_BANDS {
                conn.execute(&format!("ALTER TABLE samples DROP COLUMN {}", db::fps_band_column(start)), []).unwrap();
            }
            conn.pragma_update(None, "user_version", 10).unwrap();
        }
        let client = || summary(&path, &q(0, i64::MAX / 4)).unwrap().client.remove(0);
        assert!(client().fps_bands.is_empty(), "read before the upgrade");
        drop(db::open(&path).unwrap());
        let b = client();
        assert!(b.fps_bands.is_empty(), "upgraded, but nothing recorded since");
        assert_eq!((b.frames, b.fps_avg), (5, 60.0), "the averages are kept");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn v2_statistics_follow_the_filters_and_range() {
        let path = temp_db("v2_filters");
        v2_history(&path);
        let all = i64::MAX / 4;
        let ptu = summary(&path, &Query { channel: Some("PTU".into()), ..q(0, all) }).unwrap();
        assert_eq!((ptu.economy.changes, ptu.travel.jumps, ptu.combat.shield_collapses), (0, 0, 0));
        assert!(ptu.network.is_empty() && ptu.ship.vehicles.is_empty());

        let live = summary(&path, &Query { channels: vec!["LIVE".into()], ..q(0, all) }).unwrap();
        assert_eq!(live.economy.changes, 2);
        let other = summary(&path, &Query { player: Some("Someone".into()), ..q(0, all) }).unwrap();
        assert_eq!(other.economy.changes, 0);

        // Only the first purchase window.
        let early = summary(&path, &q(1_000_000, 1_005_000)).unwrap();
        assert_eq!((early.economy.changes, early.economy.net), (1, 500));
        assert_eq!(early.travel.jumps, 0);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_v1_database_gives_empty_v2_sections() {
        let path = temp_db("v1_summary");
        drop(db::open(&path).unwrap());
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch("DROP TABLE samples; PRAGMA user_version = 1;").unwrap();
        }
        let s = summary(&path, &q(0, i64::MAX / 4)).unwrap();
        assert!(s.recorded);
        assert_eq!(s.economy, Economy::default());
        assert!(s.network.is_empty());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn long_balance_series_are_downsampled_keeping_the_last_point() {
        let points: Vec<BalancePoint> = (0..1_000).map(|i| BalancePoint { at_ms: i, balance: i * 10 }).collect();
        let out = downsample(points);
        assert!(out.len() <= SERIES_POINTS + 1);
        assert_eq!(out.last().unwrap().at_ms, 999);
        assert_eq!(out[0].at_ms, 0);
    }

    #[test]
    fn missing_database_gives_an_empty_summary() {
        let s = summary(&temp_db("missing"), &q(0, i64::MAX / 4)).unwrap();
        assert!(!s.recorded);
        assert_eq!(s.play, Play::default());
        assert_eq!(identities(&temp_db("missing2")).unwrap(), Identities::default());
    }

    #[test]
    fn summarises_a_full_range() {
        let path = temp_db("summary");
        history(&path);
        let s = summary(&path, &q(0, i64::MAX / 4)).unwrap();

        assert!(s.recorded);
        assert_eq!(s.play.running_ms, 100_000);
        assert_eq!(s.play.in_game_ms, 80_000, "in game from the first frame to the last");
        let mode = |k: &str| s.operator_modes.iter().find(|e| e.key == k).map(|e| e.ms);
        assert_eq!(mode("flight"), Some(50_000));
        assert_eq!(mode("mining"), Some(30_000));
        assert_eq!(s.quantum.iter().find(|e| e.key == "traveling").unwrap().ms, 20_000);
        assert_eq!(s.shards[0].label, "Shard One");

        let hurston = s.locations.iter().find(|l| l.path == ["Stanton", "Hurston"]).unwrap();
        assert_eq!(hurston.ms, 30_000);
        assert_eq!(s.locations[0].path, ["Stanton", "Crusader"], "sorted by time spent");

        assert_eq!(s.vehicles.len(), 2, "one entry per spawned instance");
        assert_eq!(s.vehicles[0].key, "DRAK_Clipper_1");
        assert_eq!(s.vehicles[0].class, "DRAK_Clipper");
        assert_eq!(s.vehicles[0].role.as_deref(), Some("pilot"));
        assert_eq!(s.vehicles[0].ms, 50_000);

        assert_eq!((s.deaths.downed, s.deaths.dead, s.deaths.respawn), (1, 1, 0));
        let deaths = death_rows(&path, &q(0, i64::MAX / 4));
        assert_eq!(deaths[0].location.as_deref(), Some("Stanton > Crusader"));
        assert_eq!(deaths[0].vehicle.as_deref(), Some("DRAK_Clipper_1"));
        assert!(contract_rows(&path, &q(0, i64::MAX / 4), None).is_empty(), "no Game.log, so no missions");
        let tracks = track_rows(&path, &q(0, i64::MAX / 4));
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].giver_name, "Giver");
        let page = table_page(&path, &q(0, i64::MAX / 4), &TableRequest::UnmatchedTracks, 10).unwrap();
        assert_eq!(page["total"], 1, "the dispatcher returns the page as JSON");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn ranges_clamp_intervals_to_the_selected_window() {
        let path = temp_db("range");
        history(&path);
        let base = 1_000_000;
        // Window covers 20 s of flight in the middle of the first state.
        let s = summary(&path, &q(base + 20_000, base + 40_000)).unwrap();
        assert_eq!(s.operator_modes.len(), 1);
        assert_eq!(s.operator_modes[0].ms, 20_000);
        assert_eq!(s.play.running_ms, 20_000);
        assert_eq!(s.deaths.dead, 0, "the death is outside the window");

        let s = summary(&path, &q(base + 50_000, base + 70_000)).unwrap();
        assert_eq!(s.operator_modes.iter().map(|e| e.ms).sum::<i64>(), 20_000);
        assert_eq!(s.deaths.dead, 1);

        let s = summary(&path, &q(base + 200_000, base + 300_000)).unwrap();
        assert_eq!(s.play, Play::default());
        assert!(track_rows(&path, &q(base + 200_000, base + 300_000)).is_empty() && s.vehicles.is_empty() && s.locations.is_empty());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn filters_by_channel_and_player() {
        let path = temp_db("filters");
        history(&path);
        let all = i64::MAX / 4;
        let live = Query { channel: Some("LIVE".into()), ..q(0, all) };
        assert!(summary(&path, &live).unwrap().play.running_ms > 0);
        let ptu = Query { channel: Some("PTU".into()), ..q(0, all) };
        let s = summary(&path, &ptu).unwrap();
        assert_eq!(s.play, Play::default());
        assert!(s.operator_modes.is_empty() && track_rows(&path, &ptu).is_empty());

        let other = Query { player: Some("Someone".into()), ..q(0, all) };
        let s = summary(&path, &other).unwrap();
        assert!(s.operator_modes.is_empty());
        assert_eq!(s.play.running_ms, 100_000, "game-running time is not attributed to a player");

        let ids = identities(&path).unwrap();
        assert_eq!(ids.players, ["Kraken"]);
        assert_eq!(ids.channels, ["LIVE"]);
        assert_eq!(ids.branches, ["sc-alpha-5.0.0"]);
        assert_eq!((ids.first_ms, ids.last_ms), (Some(1_000_000), Some(1_100_000)));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn filters_by_branch_across_every_table() {
        let path = temp_db("branch");
        history(&path);
        let all = i64::MAX / 4;
        let same = Query { branch: Some("sc-alpha-5.0.0".into()), ..q(0, all) };
        let s = summary(&path, &same).unwrap();
        assert_eq!(s.play.running_ms, 100_000);
        assert!(!s.operator_modes.is_empty() && !track_rows(&path, &same).is_empty() && s.deaths.dead == 1);
        assert_eq!(summary(&path, &q(0, i64::MAX / 4)).unwrap().deaths.dead, 1);

        let other = Query { branch: Some("sc-alpha-4.9'; DROP TABLE intervals; --".into()), ..q(0, all) };
        let s = summary(&path, &other).unwrap();
        assert_eq!(s.play, Play::default());
        assert!(s.operator_modes.is_empty() && track_rows(&path, &other).is_empty() && s.vehicles.is_empty());
        assert_eq!((s.deaths.dead, death_rows(&path, &other).len()), (0, 0));
        assert_eq!(summary(&path, &q(0, i64::MAX / 4)).unwrap().play.running_ms, 100_000, "the table is intact");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn branch_filter_is_ignored_on_a_pre_v3_database() {
        let path = temp_db("branch_v2");
        history(&path);
        {
            let conn = rusqlite::Connection::open(&path).unwrap();
            conn.execute_batch(
                "ALTER TABLE intervals DROP COLUMN branch; ALTER TABLE events DROP COLUMN branch;
                 ALTER TABLE samples DROP COLUMN branch; ALTER TABLE contracts DROP COLUMN branch;
                 ALTER TABLE intervals DROP COLUMN p4_change; ALTER TABLE events DROP COLUMN p4_change;
                 ALTER TABLE samples DROP COLUMN p4_change; ALTER TABLE contracts DROP COLUMN p4_change;
                 PRAGMA user_version = 2;",
            )
            .unwrap();
        }
        let all = i64::MAX / 4;
        let filtered = Query { branch: Some("anything".into()), ..q(0, all) };
        assert_eq!(summary(&path, &filtered).unwrap().play.running_ms, 100_000);
        assert!(identities(&path).unwrap().branches.is_empty());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn an_auec_wipe_resets_that_backend_only() {
        use crate::wipes::{Wipe, record_wipe};
        let path = temp_db("auec_wipe");
        let conn = db::open(&path).unwrap();
        // (channel, at_ms, delta, balance): PTU is wiped between 200 and 300; LIVE is never wiped.
        for (channel, at, delta, balance) in [
            ("PTU", 100, 5_000, 5_000),
            ("PTU", 200, 1_000, 6_000),
            ("PTU", 300, -4_000, 2_000), // the first change after the wipe: the balance reset to a fresh account
            ("PTU", 400, 500, 2_500),
            ("LIVE", 150, 7_000, 7_000),
            ("LIVE", 350, -1_000, 6_000),
        ] {
            conn.execute(
                "INSERT INTO events (kind, at_ms, player, channel, value, detail) VALUES ('uec', ?1, 'Pilot', ?2, ?3, ?4)",
                params![at, channel, delta, balance.to_string()],
            )
            .unwrap();
        }
        let wipe = Wipe { id: 0, player: "Pilot".into(), backend: "PTU".into(), at_ms: 250, auec: true, rep: false, blueprints: false };
        record_wipe(&conn, &wipe, 0).unwrap();
        drop(conn);

        let backend = |s: &Summary, name: &str| s.economy_backends.iter().find(|b| b.backend == name).unwrap().economy.clone();
        let clamped = summary(&path, &q(0, 1_000)).unwrap();
        let ptu = backend(&clamped, "PTU");
        assert_eq!((ptu.changes, ptu.gained, ptu.spent), (1, 500, 0), "only the play after the wipe; the reset is not a loss");
        assert_eq!((ptu.start_balance, ptu.end_balance), (Some(2_000), Some(2_500)));
        let live = backend(&clamped, "LIVE");
        assert_eq!((live.changes, live.gained, live.spent, live.start_balance), (2, 7_000, 1_000, Some(0)), "LIVE ignores a PTU wipe");

        let all = summary(&path, &Query { include_pre_wipe: true, ..q(0, 1_000) }).unwrap();
        let ptu = backend(&all, "PTU");
        assert_eq!((ptu.changes, ptu.gained, ptu.spent, ptu.start_balance), (3, 6_500, 0, Some(0)), "history is back, but the reset still isn't a loss");
        assert_eq!(ptu.series.len(), 4);
        assert_eq!(backend(&all, "LIVE"), live);
        assert_eq!(all.wipes.len(), 1);

        let mut before = q(0, 249);
        before.include_pre_wipe = false;
        assert_eq!(backend(&summary(&path, &before).unwrap(), "PTU").changes, 2, "a range ending before the wipe is untouched");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
