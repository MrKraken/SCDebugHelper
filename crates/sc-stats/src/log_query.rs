//! The Game.log section of the stats summary: kills, vehicle losses, missions, zones and sessions, read from
//! `log_events` (schema v5).

use crate::query::{Query, err, event_filter};
use rusqlite::{Connection, params};
use serde::Serialize;

const TOP: i64 = 15;
const RECENT: i64 = 40;
const SESSIONS: i64 = 10;

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Count {
    pub key: String,
    pub count: i64,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct LogKills {
    /// Kills by the player, not counting their own deaths.
    pub total: i64,
    pub npc: i64,
    pub creature: i64,
    pub player: i64,
    /// By NPC archetype, creature or handle.
    pub victims: Vec<Count>,
    pub weapons: Vec<Count>,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct LogDeaths {
    pub total: i64,
    /// By whoever or whatever killed the player.
    pub killers: Vec<Count>,
    /// By damage type (`Bullet`, `Crash`, `Suicide`, ...).
    pub damage: Vec<Count>,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct LogVehicles {
    /// Vehicles that advanced a destroy level.
    pub total: i64,
    /// By cause (`Collision`, `SelfDestruct`, ...).
    pub causes: Vec<Count>,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct LogContract {
    pub title: String,
    pub accepted: i64,
    pub reputation: i64,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct LogMissions {
    pub accepted: i64,
    /// Reputation the accepted contracts advertised.
    pub reputation: i64,
    /// Missions that ended, by state (`completed`, `failed`, `abandoned`, ...).
    pub ended: Vec<Count>,
    pub contracts: Vec<LogContract>,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct LogBlueprints {
    pub total: i64,
    /// By blueprint name, most awarded first.
    pub items: Vec<Count>,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct LogSession {
    pub at_ms: i64,
    pub build: Option<String>,
    pub environment: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct LogEventEntry {
    pub at_ms: i64,
    pub kind: String,
    pub subject: Option<String>,
    pub target: Option<String>,
    pub item: Option<String>,
    pub zone: Option<String>,
    pub state: Option<String>,
    /// The game channel (`LIVE`, `PTU`, ...) the event was recorded under.
    pub channel: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct GameLog {
    pub kills: LogKills,
    pub deaths: LogDeaths,
    pub vehicles: LogVehicles,
    pub missions: LogMissions,
    pub blueprints: LogBlueprints,
    /// Zones entered (armistice, jurisdictions, private property), most visited first.
    pub zones: Vec<Count>,
    pub insurance_claims: i64,
    pub disconnects: i64,
    /// Newest first.
    pub sessions: Vec<LogSession>,
    /// Newest first.
    pub recent: Vec<LogEventEntry>,
}

fn counts(conn: &Connection, q: &Query, select: &str, extra: &str) -> Result<Vec<Count>, String> {
    let sql = format!(
        "SELECT {select} AS k, COUNT(*) AS n FROM log_events WHERE {extra} AND {} AND {select} IS NOT NULL
         GROUP BY k ORDER BY n DESC, k LIMIT {TOP}",
        event_filter(q)
    );
    let mut stmt = conn.prepare(&sql).map_err(err)?;
    let rows = stmt
        .query_map(params![q.from_ms, q.to_ms, q.channel, q.player, q.other(), q.list()], |r| {
            Ok(Count { key: r.get(0)?, count: r.get(1)? })
        })
        .map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

fn scalar(conn: &Connection, q: &Query, select: &str, extra: &str) -> Result<i64, String> {
    let sql = format!("SELECT COALESCE({select}, 0) FROM log_events WHERE {extra} AND {}", event_filter(q));
    conn.query_row(&sql, params![q.from_ms, q.to_ms, q.channel, q.player, q.other(), q.list()], |r| r.get(0)).map_err(err)
}

const MY_KILLS: &str = "kind = 'kill' AND target = player AND subject <> player";
const MY_DEATHS: &str = "kind = 'kill' AND subject = player";

fn kills(conn: &Connection, q: &Query) -> Result<LogKills, String> {
    let victim_kind = |kind: &str| {
        scalar(conn, q, "COUNT(*)", &format!("{MY_KILLS} AND json_extract(detail, '$.victim_kind') = '{kind}'"))
    };
    Ok(LogKills {
        total: scalar(conn, q, "COUNT(*)", MY_KILLS)?,
        npc: victim_kind("npc")?,
        creature: victim_kind("creature")?,
        player: victim_kind("player")?,
        victims: counts(conn, q, "subject", MY_KILLS)?,
        weapons: counts(conn, q, "item", MY_KILLS)?,
    })
}

fn deaths(conn: &Connection, q: &Query) -> Result<LogDeaths, String> {
    Ok(LogDeaths {
        total: scalar(conn, q, "COUNT(*)", MY_DEATHS)?,
        killers: counts(conn, q, "target", MY_DEATHS)?,
        damage: counts(conn, q, "state", MY_DEATHS)?,
    })
}

fn vehicles(conn: &Connection, q: &Query) -> Result<LogVehicles, String> {
    let sql = format!(
        "SELECT state, COUNT(DISTINCT ref_id) AS n FROM log_events WHERE kind = 'vehicle_destroyed' AND {}
         GROUP BY state ORDER BY n DESC, state LIMIT {TOP}",
        event_filter(q)
    );
    let mut stmt = conn.prepare(&sql).map_err(err)?;
    let rows = stmt
        .query_map(params![q.from_ms, q.to_ms, q.channel, q.player, q.other(), q.list()], |r| {
            Ok(Count { key: r.get::<_, Option<String>>(0)?.unwrap_or_default(), count: r.get(1)? })
        })
        .map_err(err)?;
    Ok(LogVehicles {
        total: scalar(conn, q, "COUNT(DISTINCT ref_id)", "kind = 'vehicle_destroyed'")?,
        causes: rows.collect::<Result<_, _>>().map_err(err)?,
    })
}

fn missions(conn: &Connection, q: &Query) -> Result<LogMissions, String> {
    let sql = format!(
        "SELECT subject, COUNT(*), COALESCE(SUM(json_extract(detail, '$.reputation')), 0) FROM log_events
         WHERE kind = 'contract_accepted' AND subject IS NOT NULL AND {} GROUP BY subject
         ORDER BY COUNT(*) DESC, subject LIMIT {TOP}",
        event_filter(q)
    );
    let mut stmt = conn.prepare(&sql).map_err(err)?;
    let rows = stmt
        .query_map(params![q.from_ms, q.to_ms, q.channel, q.player, q.other(), q.list()], |r| {
            Ok(LogContract { title: r.get(0)?, accepted: r.get(1)?, reputation: r.get(2)? })
        })
        .map_err(err)?;
    Ok(LogMissions {
        accepted: scalar(conn, q, "COUNT(*)", "kind = 'contract_accepted'")?,
        reputation: scalar(conn, q, "SUM(json_extract(detail, '$.reputation'))", "kind = 'contract_accepted'")?,
        ended: counts(conn, q, "state", "kind = 'mission_end'")?,
        contracts: rows.collect::<Result<_, _>>().map_err(err)?,
    })
}

fn blueprints(conn: &Connection, q: &Query) -> Result<LogBlueprints, String> {
    const BP: &str = "kind = 'blueprint_received'";
    Ok(LogBlueprints { total: scalar(conn, q, "COUNT(*)", BP)?, items: counts(conn, q, "subject", BP)? })
}

fn sessions(conn: &Connection, q: &Query) -> Result<Vec<LogSession>, String> {
    let sql = format!(
        "SELECT at_ms, subject, state FROM log_events WHERE kind = 'session_start' AND {} ORDER BY at_ms DESC LIMIT {SESSIONS}",
        event_filter(q)
    );
    let mut stmt = conn.prepare(&sql).map_err(err)?;
    let rows = stmt
        .query_map(params![q.from_ms, q.to_ms, q.channel, q.player, q.other(), q.list()], |r| {
            Ok(LogSession { at_ms: r.get(0)?, build: r.get(1)?, environment: r.get(2)? })
        })
        .map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

fn recent(conn: &Connection, q: &Query) -> Result<Vec<LogEventEntry>, String> {
    let sql = format!(
        "SELECT at_ms, kind, subject, target, item, zone, state, channel FROM log_events
         WHERE (kind IN ('vehicle_destroyed', 'mission_end', 'contract_accepted',
                         'blueprint_received')
                OR (kind = 'kill' AND (target = player OR subject = player))) AND {}
         ORDER BY at_ms DESC, id DESC LIMIT {RECENT}",
        event_filter(q)
    );
    let mut stmt = conn.prepare(&sql).map_err(err)?;
    let rows = stmt
        .query_map(params![q.from_ms, q.to_ms, q.channel, q.player, q.other(), q.list()], |r| {
            Ok(LogEventEntry {
                at_ms: r.get(0)?,
                kind: r.get(1)?,
                subject: r.get(2)?,
                target: r.get(3)?,
                item: r.get(4)?,
                zone: r.get(5)?,
                state: r.get(6)?,
                channel: r.get(7)?,
            })
        })
        .map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

/// Summarises the Game.log events for the page's filters and range.
pub(crate) fn game_log(conn: &Connection, q: &Query) -> Result<GameLog, String> {
    Ok(GameLog {
        kills: kills(conn, q)?,
        deaths: deaths(conn, q)?,
        vehicles: vehicles(conn, q)?,
        missions: missions(conn, q)?,
        blueprints: blueprints(conn, q)?,
        zones: counts(conn, q, "subject", "kind = 'zone_change' AND state = 'entered'")?,
        insurance_claims: scalar(conn, q, "COUNT(*)", "kind = 'insurance_claim'")?,
        disconnects: scalar(conn, q, "COUNT(*)", "kind = 'disconnect'")?,
        sessions: sessions(conn, q)?,
        recent: recent(conn, q)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use crate::db::tests::temp_db;
    use crate::tracker::LogContext;
    use sc_gamelog::{LogEvent, LogParser};

    fn range(player: Option<&str>) -> Query {
        let mut q = Query::default();
        q.to_ms = i64::MAX / 2;
        q.player = player.map(str::to_string);
        q
    }

    #[test]
    fn blueprint_awards_are_counted_per_channel() {
        let path = temp_db("log_blueprints");
        let conn = db::open(&path).unwrap();
        let line = |name: &str, t: &str| {
            format!("<2026-12-19T{t}Z> [Notice] <SHUDEvent_OnNotification> Added notification \"Received Blueprint: {name}: \" [45] to queue. New queue size: 1, MissionId: [00000000-0000-0000-0000-000000000000], ObjectiveId: [] [Team]")
        };
        let mut parser = LogParser::new();
        let record = |channel: &str, l: String, parser: &mut LogParser| {
            let context = LogContext { player: Some("Pilot".into()), channel: Some(channel.into()), ..Default::default() };
            for e in parser.parse_line(&l) {
                db::record_log_event(&conn, &e, &context).unwrap();
            }
        };
        record("LIVE", line("Testudo Legs", "09:00:00.000"), &mut parser);
        record("LIVE", line("Testudo Legs", "09:05:00.000"), &mut parser);
        record("PTU", line("Gallant Rifle", "09:06:00.000"), &mut parser);
        drop(conn);

        let read = crate::query::open_read(&path).unwrap().unwrap();
        let all = game_log(&read, &range(Some("Pilot"))).unwrap();
        assert_eq!(all.blueprints.total, 3);
        assert_eq!(all.blueprints.items[0], Count { key: "Testudo Legs".into(), count: 2 });
        assert_eq!(all.recent[0].channel.as_deref(), Some("PTU"));

        let mut q = range(Some("Pilot"));
        q.channel = Some("LIVE".into());
        let live = game_log(&read, &q).unwrap();
        assert_eq!(live.blueprints.total, 2);
        assert_eq!(live.blueprints.items.len(), 1);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn summarises_game_log_events_for_the_player() {
        let path = temp_db("log_summary");
        let conn = db::open(&path).unwrap();
        let lines = [
            "<2026-12-19T08:09:38.115Z> Log started on Sat Dec 19 08:09:38 2026",
            "<2026-12-19T08:09:38.115Z> FileVersion: 5.0.205.33738",
            "<2026-12-19T08:09:38.115Z> [Trace] Environment:   PUB",
            "<2026-12-19T08:09:38.117Z> ======",
            "<2026-12-19T09:00:01.000Z> [Notice] <Actor Death> CActor::Kill: 'PU_Human_Enemy_GroundCombat_NPC_ASD_grunt_55' [55] in zone 'Z' killed by 'Pilot' [7] using 'rifle_1' [Class rifle] with damage type 'Bullet' from direction x: 0.1, y: 0.2, z: 0.3 [Team]",
            "<2026-12-19T09:00:02.000Z> [Notice] <Actor Death> CActor::Kill: 'vlk_adult_56' [56] in zone 'Z' killed by 'Pilot' [7] using 'rifle_1' [Class rifle] with damage type 'Bullet' from direction x: 0.1, y: 0.2, z: 0.3 [Team]",
            "<2026-12-19T09:00:03.000Z> [Notice] <Actor Death> CActor::Kill: 'Rival' [8] in zone 'Z' killed by 'Pilot' [7] using 'pistol_1' [Class pistol] with damage type 'Bullet' from direction x: 0.1, y: 0.2, z: 0.3 [Team]",
            "<2026-12-19T09:00:04.000Z> [Notice] <Actor Death> CActor::Kill: 'Pilot' [7] in zone 'Z' killed by 'PU_Human_Enemy_GroundCombat_NPC_ASD_grunt_57' [57] using 'rifle_2' [Class rifle] with damage type 'Bullet' from direction x: 0.1, y: 0.2, z: 0.3 [Team]",
            "<2026-12-19T09:00:05.000Z> [Notice] <Actor Death> CActor::Kill: 'PU_Human_Enemy_GroundCombat_NPC_ASD_grunt_58' [58] in zone 'Z' killed by 'PU_Human_Enemy_GroundCombat_NPC_Ninetails_grunt_59' [59] using 'rifle_2' [Class rifle] with damage type 'Bullet' from direction x: 0.1, y: 0.2, z: 0.3 [Team]",
            "<2026-12-19T09:01:00.000Z> [Notice] <Vehicle Destruction> CVehicle::OnAdvanceDestroyLevel: Vehicle 'AEGS_Avenger_100' [100] in zone 'Z' [pos x: 1.0, y: 2.0, z: 3.0 vel x: 0.0, y: 0.0, z: 0.0] driven by 'Pilot' [7] advanced from destroy level 0 to 1 caused by 'Rival' [8] with 'Combat' [Team]",
            "<2026-12-19T09:01:05.000Z> [Notice] <Vehicle Destruction> CVehicle::OnAdvanceDestroyLevel: Vehicle 'AEGS_Avenger_100' [100] in zone 'Z' [pos x: 1.0, y: 2.0, z: 3.0 vel x: 0.0, y: 0.0, z: 0.0] driven by 'Pilot' [7] advanced from destroy level 1 to 2 caused by 'Rival' [8] with 'Combat' [Team]",
            "<2026-12-19T09:02:00.000Z> [Notice] <SHUDEvent_OnNotification> Added notification \"Contract Accepted:  Ship In Distress <EM4>[300 Rep] [BP]</EM4>: \" [0] to queue. New queue size: 1, MissionId: [58d64f75-3d6d-47da-8296-a6e63060020e], ObjectiveId: [] [Team]",
            "<2026-12-19T09:03:00.000Z> [Notice] <MissionEnded> Received MissionEnded push message for: mission_id 58d64f75-3d6d-47da-8296-a6e63060020e - mission_state MISSION_STATE_COMPLETED [Team]",
            "<2026-12-19T09:04:00.000Z> [Notice] <SHUDEvent_OnNotification> Added notification \"Entering Armistice Zone - Combat Prohibited: \" [2] to queue. New queue size: 1, MissionId: [00000000-0000-0000-0000-000000000000], ObjectiveId: [] [Team]",
            "<2026-12-19T09:05:00.000Z> [Notice] <CWallet::ProcessClaimToNextStep> New Insurance Claim Request - entitlementURN: urn:x, requestId : 1 [Team]",
        ];
        let mut parser = LogParser::new();
        let events: Vec<LogEvent> = lines.iter().flat_map(|l| parser.parse_line(l)).collect();
        let context = LogContext { player: Some("Pilot".into()), channel: Some("LIVE".into()), ..Default::default() };
        for e in &events {
            db::record_log_event(&conn, e, &context).unwrap();
        }
        let other = LogContext { player: Some("Other".into()), channel: Some("LIVE".into()), ..Default::default() };
        let stray = events.iter().find(|e| e.kind == "kill").unwrap();
        db::record_log_event(&conn, &LogEvent { line_hash: 1, ..stray.clone() }, &other).unwrap();
        drop(conn);

        let g = game_log(&crate::query::open_read(&path).unwrap().unwrap(), &range(Some("Pilot"))).unwrap();
        assert_eq!((g.kills.total, g.kills.npc, g.kills.creature, g.kills.player), (3, 1, 1, 1), "NPC-on-NPC and the death are not my kills");
        assert_eq!(g.kills.weapons[0], Count { key: "rifle".into(), count: 2 });
        assert_eq!(g.deaths.total, 1);
        assert_eq!(g.deaths.killers[0].key, "PU_Human_Enemy_GroundCombat_NPC_ASD_grunt");
        assert_eq!(g.vehicles.total, 1, "two destroy levels are one vehicle");
        assert_eq!(g.vehicles.causes, [Count { key: "Combat".into(), count: 1 }]);
        assert_eq!((g.missions.accepted, g.missions.reputation), (1, 300));
        assert_eq!(g.missions.ended, [Count { key: "completed".into(), count: 1 }]);
        assert_eq!(g.missions.contracts[0].title, "Ship In Distress");
        assert_eq!(g.zones, [Count { key: "Armistice Zone".into(), count: 1 }]);
        assert_eq!(g.insurance_claims, 1);
        assert_eq!(g.sessions.len(), 1);
        assert_eq!((g.sessions[0].build.as_deref(), g.sessions[0].environment.as_deref()), (Some("5.0.205.33738"), Some("PUB")));
        assert!(g.recent.len() >= 6 && g.recent[0].at_ms >= g.recent[1].at_ms, "newest first");

        let nobody = game_log(&crate::query::open_read(&path).unwrap().unwrap(), &range(Some("Nobody"))).unwrap();
        assert_eq!(nobody, GameLog::default());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
