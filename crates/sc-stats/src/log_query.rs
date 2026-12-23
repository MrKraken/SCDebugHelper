//! The Game.log section of the stats summary: kills, vehicle losses, missions, zones and sessions, read from
//! `log_events` (schema v5).

use crate::query::{Page, Query, err, event_filter, paged};
use rusqlite::{Connection, params};
use serde::Serialize;

const TOP: i64 = 15;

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
}

/// One blueprint award.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct BlueprintEntry {
    pub at_ms: i64,
    pub name: String,
    /// The game channel (`LIVE`, `PTU`, ...) it was received on.
    pub channel: Option<String>,
    pub player: Option<String>,
    /// Received before a recorded blueprint wipe. Only present when pre-wipe data was asked for.
    pub pre_wipe: bool,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct LogBlueprints {
    /// Awards in the range (the table itself is fetched a page at a time).
    pub total: i64,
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
    /// Game sessions started in the range.
    pub session_count: i64,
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

/// The game announces a mission again (same mission id) when it survives a reconnect; only the first announcement in
/// the range is an acceptance.
const FIRST_ACCEPT: &str = "kind = 'contract_accepted' AND (ref_id IS NULL OR id = (SELECT MIN(f.id) FROM log_events f
     WHERE f.kind = 'contract_accepted' AND f.ref_id = log_events.ref_id AND f.at_ms >= ?1 AND f.at_ms < ?2))";

fn missions(conn: &Connection, q: &Query) -> Result<LogMissions, String> {
    Ok(LogMissions {
        accepted: scalar(conn, q, "COUNT(*)", FIRST_ACCEPT)?,
        reputation: scalar(conn, q, "SUM(json_extract(detail, '$.reputation'))", FIRST_ACCEPT)?,
        ended: counts(conn, q, "state", "kind = 'mission_end'")?,
    })
}

/// Contracts accepted, by title, most accepted first. Re-announcements of a mission are not counted again.
pub(crate) fn accepted_contracts(conn: &Connection, q: &Query, limit: i64) -> Result<Page<LogContract>, String> {
    let sql = format!(
        "SELECT subject, COUNT(*), COALESCE(SUM(json_extract(detail, '$.reputation')), 0) FROM log_events
         WHERE {FIRST_ACCEPT} AND subject IS NOT NULL AND {} GROUP BY subject
         ORDER BY COUNT(*) DESC, subject",
        event_filter(q)
    );
    paged(conn, &sql, params![q.from_ms, q.to_ms, q.channel, q.player, q.other(), q.list()], limit, |r| {
        Ok(LogContract { title: r.get(0)?, accepted: r.get(1)?, reputation: r.get(2)? })
    })
}

/// Blueprint awards, newest first. Rows from before a wipe are marked when pre-wipe data was asked for.
pub(crate) fn blueprint_list(conn: &Connection, q: &Query, limit: i64) -> Result<Page<BlueprintEntry>, String> {
    let sql = format!(
        "SELECT at_ms, subject, channel, player, {} FROM log_events
         WHERE kind = 'blueprint_received' AND subject IS NOT NULL AND {} AND {}
         ORDER BY at_ms DESC, id DESC",
        q.pre_wipe_expr("log_events", "blueprints"),
        event_filter(q),
        q.wipe_clause("log_events", "blueprints")
    );
    paged(conn, &sql, params![q.from_ms, q.to_ms, q.channel, q.player, q.other(), q.list()], limit, |r| {
        Ok(BlueprintEntry { at_ms: r.get(0)?, name: r.get(1)?, channel: r.get(2)?, player: r.get(3)?, pre_wipe: r.get(4)? })
    })
}

/// Game sessions started, newest first.
pub(crate) fn session_list(conn: &Connection, q: &Query, limit: i64) -> Result<Page<LogSession>, String> {
    let sql = format!(
        "SELECT at_ms, subject, state FROM log_events WHERE kind = 'session_start' AND {} ORDER BY at_ms DESC, id DESC",
        event_filter(q)
    );
    paged(conn, &sql, params![q.from_ms, q.to_ms, q.channel, q.player, q.other(), q.list()], limit, |r| {
        Ok(LogSession { at_ms: r.get(0)?, build: r.get(1)?, environment: r.get(2)? })
    })
}

/// The player's kills and deaths, vehicle losses, missions and blueprint awards, newest first.
pub(crate) fn recent_events(conn: &Connection, q: &Query, limit: i64) -> Result<Page<LogEventEntry>, String> {
    let sql = format!(
        "SELECT at_ms, kind, subject, target, item, zone, state, channel FROM log_events
         WHERE (kind IN ('vehicle_destroyed', 'mission_end', 'contract_accepted')
                OR (kind = 'blueprint_received' AND {})
                OR (kind = 'kill' AND (target = player OR subject = player))) AND {}
         ORDER BY at_ms DESC, id DESC",
        q.wipe_clause("log_events", "blueprints"),
        event_filter(q)
    );
    paged(conn, &sql, params![q.from_ms, q.to_ms, q.channel, q.player, q.other(), q.list()], limit, |r| {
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
}

/// Summarises the Game.log events for the page's filters and range.
pub(crate) fn game_log(conn: &Connection, q: &Query) -> Result<GameLog, String> {
    Ok(GameLog {
        kills: kills(conn, q)?,
        deaths: deaths(conn, q)?,
        vehicles: vehicles(conn, q)?,
        missions: missions(conn, q)?,
        blueprints: LogBlueprints {
            total: scalar(
                conn,
                q,
                "COUNT(*)",
                &format!("kind = 'blueprint_received' AND subject IS NOT NULL AND {}", q.wipe_clause("log_events", "blueprints")),
            )?,
        },
        zones: counts(conn, q, "subject", "kind = 'zone_change' AND state = 'entered'")?,
        insurance_claims: scalar(conn, q, "COUNT(*)", "kind = 'insurance_claim'")?,
        disconnects: scalar(conn, q, "COUNT(*)", "kind = 'disconnect'")?,
        session_count: scalar(conn, q, "COUNT(*)", "kind = 'session_start'")?,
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
        let all = blueprint_list(&read, &range(Some("Pilot")), 100).unwrap();
        let names: Vec<_> = all.rows.iter().map(|b| b.name.as_str()).collect();
        assert_eq!(names, ["Gallant Rifle", "Testudo Legs", "Testudo Legs"], "newest first, repeats kept");
        assert_eq!(all.rows[0].channel.as_deref(), Some("PTU"));
        assert_eq!(game_log(&read, &range(Some("Pilot"))).unwrap().blueprints.total, 3);
        assert_eq!(recent_events(&read, &range(Some("Pilot")), 100).unwrap().rows[0].channel.as_deref(), Some("PTU"));
        let trimmed = blueprint_list(&read, &range(Some("Pilot")), 2).unwrap();
        assert_eq!((trimmed.rows.len(), trimmed.total), (2, 3), "the total counts what the limit left out");

        let mut q = range(Some("Pilot"));
        q.channel = Some("LIVE".into());
        assert_eq!(blueprint_list(&read, &q, 100).unwrap().rows.len(), 2);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_blueprint_wipe_only_breaks_its_own_backend() {
        use crate::wipes::{Wipe, record_wipe};
        let path = temp_db("log_blueprint_wipe");
        let conn = db::open(&path).unwrap();
        let line = |name: &str, t: &str| {
            format!("<2026-12-19T{t}Z> [Notice] <SHUDEvent_OnNotification> Added notification \"Received Blueprint: {name}: \" [45] to queue. New queue size: 1, MissionId: [00000000-0000-0000-0000-000000000000], ObjectiveId: [] [Team]")
        };
        let mut parser = LogParser::new();
        let mut at = |channel: &str, name: &str, t: &str| {
            let context = LogContext { player: Some("Pilot".into()), channel: Some(channel.into()), ..Default::default() };
            for e in parser.parse_line(&line(name, t)) {
                db::record_log_event(&conn, &e, &context).unwrap();
                return e.at_ms;
            }
            unreachable!()
        };
        let before = at("PTU", "Old PTU", "09:00:00.000");
        at("LIVE", "Live Before", "09:01:00.000");
        let wipe_at = before + 90_000;
        at("PTU", "New PTU", "09:03:00.000");
        record_wipe(
            &conn,
            &Wipe { id: 0, player: "Pilot".into(), backend: "PTU".into(), at_ms: wipe_at, auec: false, rep: false, blueprints: true },
            0,
        )
        .unwrap();
        drop(conn);

        let read = crate::query::open_read(&path).unwrap().unwrap();
        let names = |q: &Query| {
            blueprint_list(&read, q, 100).unwrap().rows.iter().map(|b| (b.name.clone(), b.pre_wipe)).collect::<Vec<_>>()
        };
        let clamped = names(&range(Some("Pilot")));
        assert_eq!(clamped, [("New PTU".to_string(), false), ("Live Before".to_string(), false)], "PTU history before the wipe is gone; LIVE is untouched");

        let mut all = range(Some("Pilot"));
        all.include_pre_wipe = true;
        let shown = names(&all);
        assert_eq!(
            shown,
            [("New PTU".to_string(), false), ("Live Before".to_string(), false), ("Old PTU".to_string(), true)],
            "pre-wipe rows come back, flagged"
        );

        let mut ended_before = range(Some("Pilot"));
        ended_before.to_ms = wipe_at - 1;
        assert!(names(&ended_before).iter().any(|(n, _)| n == "Old PTU"), "a range that ends before the wipe still shows it");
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

        let read = crate::query::open_read(&path).unwrap().unwrap();
        let g = game_log(&read, &range(Some("Pilot"))).unwrap();
        assert_eq!((g.kills.total, g.kills.npc, g.kills.creature, g.kills.player), (3, 1, 1, 1), "NPC-on-NPC and the death are not my kills");
        assert_eq!(g.kills.weapons[0], Count { key: "rifle".into(), count: 2 });
        assert_eq!(g.deaths.total, 1);
        assert_eq!(g.deaths.killers[0].key, "PU_Human_Enemy_GroundCombat_NPC_ASD_grunt");
        assert_eq!(g.vehicles.total, 1, "two destroy levels are one vehicle");
        assert_eq!(g.vehicles.causes, [Count { key: "Combat".into(), count: 1 }]);
        assert_eq!((g.missions.accepted, g.missions.reputation), (1, 300));
        assert_eq!(g.missions.ended, [Count { key: "completed".into(), count: 1 }]);
        assert_eq!(accepted_contracts(&read, &range(Some("Pilot")), 10).unwrap().rows[0].title, "Ship In Distress");
        assert_eq!(g.zones, [Count { key: "Armistice Zone".into(), count: 1 }]);
        assert_eq!(g.insurance_claims, 1);
        assert_eq!(g.session_count, 1);
        let sessions = session_list(&read, &range(Some("Pilot")), 10).unwrap();
        assert_eq!((sessions.rows[0].build.as_deref(), sessions.rows[0].environment.as_deref()), (Some("5.0.205.33738"), Some("PUB")));
        let recent = recent_events(&read, &range(Some("Pilot")), 100).unwrap().rows;
        assert!(recent.len() >= 6 && recent[0].at_ms >= recent[1].at_ms, "newest first");

        let nobody = game_log(&crate::query::open_read(&path).unwrap().unwrap(), &range(Some("Nobody"))).unwrap();
        assert_eq!(nobody, GameLog::default());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
