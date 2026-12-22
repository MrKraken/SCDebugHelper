//! Missions from Game.log: one per mission id, from its acceptance to its result.
//!
//! The game keeps open missions across a reconnect or a restart for a short while (see [`RECOVERY_GRACE_MS`]) and
//! re-announces each one that survived with another "Contract Accepted" line carrying the same mission id. Leaving
//! cleanly (a logout) ends every open mission without any log line, and so does staying away too long or landing
//! on another shard. [`derive`] replays the log to tell these apart; it is pure, so live recording, upgrades and
//! imports all produce the same result. Telemetry tracking stints are linked to missions by [`link_tracks`].

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;
use std::collections::HashMap;

/// How long the game keeps open missions after an unclean departure (crash, closed window, lost connection).
pub const RECOVERY_GRACE_MS: i64 = 15 * 60_000;
/// After rejoining, missions that survived are re-announced within this long (they can also come just before the
/// universe finishes loading).
pub const REANNOUNCE_WINDOW_MS: i64 = 60_000;
/// A mission ending this soon after an inactivity kick ended because of it.
const KICK_WINDOW_MS: i64 = 3_000;
/// The game confirms a logout dropped a mission (`PlayerLeft`) within this long of the logout.
const LEFT_WINDOW_MS: i64 = 30_000;
/// A shard reading this close to a moment describes it (the telemetry's shard can start before the log says the
/// universe has loaded).
const SHARD_NEAR_MS: i64 = 180_000;

/// Outcomes. `lost` is inferred: the game dropped the mission when the player left; the rest come from Game.log.
pub mod outcome {
    pub const COMPLETED: &str = "completed";
    pub const FAILED: &str = "failed";
    pub const EXPIRED: &str = "expired";
    pub const ABANDONED: &str = "abandoned";
    pub const WITHDRAWN: &str = "withdrawn";
    pub const LOST: &str = "lost";
}

/// Why a mission was lost, or what else is known about how it ended.
pub mod cause {
    /// The player logged out.
    pub const LOGOUT: &str = "logout";
    /// The player rejoined on a different shard.
    pub const SHARD_CHANGE: &str = "shard_change";
    /// The player rejoined in time, but the game did not bring the mission back.
    pub const NOT_CARRIED_OVER: &str = "not_carried_over";
    /// The player did not rejoin within the recovery window.
    pub const NO_REJOIN: &str = "no_rejoin";
    /// The server removed the player for inactivity (the log calls the result an abandon).
    pub const KICKED_INACTIVE: &str = "kicked_inactive";
}

/// Where the outcome came from.
pub mod source {
    pub const LOG: &str = "log";
    pub const INFERRED: &str = "inferred";
}

/// One Game.log event, as read back from `log_events`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Ev {
    pub at_ms: i64,
    pub kind: String,
    pub player: Option<String>,
    pub channel: Option<String>,
    pub branch: Option<String>,
    pub p4_change: Option<String>,
    pub subject: Option<String>,
    pub state: Option<String>,
    pub ref_id: Option<String>,
    pub detail: Option<String>,
}

/// A shard the telemetry reported the player on.
#[derive(Debug, Clone, PartialEq)]
pub struct ShardSpan {
    pub start_ms: i64,
    pub end_ms: i64,
    pub key: String,
    pub label: String,
}

impl ShardSpan {
    /// The menu runs on a local shard, and a cycling heuristic label is not a shard of its own.
    fn is_real(&self) -> bool {
        !self.key.is_empty() && self.key != "local_shard" && self.label != "heuristic_cycle"
    }
}

/// Marks the end of a log file's lines; emitted by [`rebuild`] for a log that ended without a clean quit.
pub const LOG_END: &str = "log_end";

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Mission {
    pub mission_id: String,
    pub player: Option<String>,
    pub channel: Option<String>,
    pub branch: Option<String>,
    pub p4_change: Option<String>,
    pub title: String,
    pub reputation: Option<i64>,
    pub blueprint: bool,
    /// The first time it was accepted; later announcements of the same mission are re-announcements.
    pub accepted_ms: i64,
    pub last_announced_ms: i64,
    pub ended_ms: Option<i64>,
    pub outcome: Option<String>,
    pub cause: Option<String>,
    pub source: Option<String>,
    /// Still open, but the player left: lost unless they are back (and it is re-announced) by then.
    pub at_risk_until_ms: Option<i64>,
}

impl Mission {
    fn is_open(&self) -> bool {
        self.outcome.is_none()
    }

    fn settle(&mut self, outcome: &str, cause: Option<&str>, source: &str, at: i64) {
        self.outcome = Some(outcome.to_string());
        self.cause = cause.map(str::to_string);
        self.source = Some(source.to_string());
        self.ended_ms = Some(at);
    }

    fn reopen(&mut self) {
        self.outcome = None;
        self.cause = None;
        self.source = None;
        self.ended_ms = None;
    }
}

/// How a mission ended according to the log. The server's `MissionEnded` state wins over the `EndMission`
/// completion type; `ENDED` alone says nothing. `Deactivate` is the giver withdrawing the contract.
pub(crate) fn log_outcome(mission_end: Option<&str>, mission_result: Option<&str>) -> Option<&'static str> {
    let from_end = mission_end.and_then(|s| match s {
        "completed" => Some(outcome::COMPLETED),
        "failed" => Some(outcome::FAILED),
        "expired" => Some(outcome::EXPIRED),
        "abandoned" => Some(outcome::ABANDONED),
        "withdrawn" => Some(outcome::WITHDRAWN),
        _ => None,
    });
    from_end.or_else(|| {
        mission_result.and_then(|s| match s {
            "complete" => Some(outcome::COMPLETED),
            "abandon" => Some(outcome::ABANDONED),
            "fail" => Some(outcome::FAILED),
            "deactivate" => Some(outcome::WITHDRAWN),
            _ => None,
        })
    })
}

/// The title without its trailing `[175 Rep]`, `[BP]` and `*` markers, so the telemetry's contract title and the
/// log's notification title compare equal.
pub(crate) fn plain_title(title: &str) -> String {
    let mut t = title.trim().trim_end_matches('*').trim_end();
    while t.ends_with(']') {
        match t.rfind('[') {
            Some(at) => t = t[..at].trim_end(),
            None => break,
        }
    }
    t.to_string()
}

/// The player left the universe without logging out; open missions survive if they are back in time.
struct Departure {
    at: i64,
}

/// The player is back (or moved shard); missions not re-announced since `since` were not carried over.
struct Rejoin {
    at: i64,
    since: i64,
    lost_cause: &'static str,
}

struct Replay<'a> {
    missions: Vec<Mission>,
    index: HashMap<String, usize>,
    shards: Vec<&'a ShardSpan>,
    in_pu: bool,
    departure: Option<Departure>,
    rejoin: Option<Rejoin>,
    kicked_at: Option<i64>,
    /// Per mission: the `MissionEnded` state and the `EndMission` completion type seen so far.
    ends: HashMap<String, (Option<String>, Option<String>)>,
}

impl Replay<'_> {
    /// The real shard the player was on around `at`: the one covering it, else the nearest one starting soon after
    /// or ending shortly before.
    fn shard_near(&self, at: i64) -> Option<&str> {
        if let Some(s) = self.shards.iter().find(|s| s.start_ms <= at && at <= s.end_ms) {
            return Some(&s.key);
        }
        let after = self.shards.iter().filter(|s| s.start_ms > at && s.start_ms - at <= SHARD_NEAR_MS).min_by_key(|s| s.start_ms);
        let before = self.shards.iter().filter(|s| s.end_ms < at && at - s.end_ms <= SHARD_NEAR_MS).max_by_key(|s| s.end_ms);
        after.or(before).map(|s| s.key.as_str())
    }

    fn lose_open(&mut self, accepted_by: i64, cause: &str, at: i64, keep: impl Fn(&Mission) -> bool) {
        for m in self.missions.iter_mut().filter(|m| m.is_open() && m.accepted_ms <= accepted_by && !keep(m)) {
            m.settle(outcome::LOST, Some(cause), source::INFERRED, at);
        }
    }

    /// Resolves the departure and rejoin checks whose time has passed by `now`.
    fn advance(&mut self, now: i64) {
        if let Some(at) = self.departure.as_ref().map(|d| d.at).filter(|at| now > at + RECOVERY_GRACE_MS) {
            self.departure = None;
            self.lose_open(at, cause::NO_REJOIN, at + RECOVERY_GRACE_MS, |_| false);
        }
        if let Some(r) = self.rejoin.take_if(|r| now > r.at + REANNOUNCE_WINDOW_MS) {
            self.lose_open(r.at, r.lost_cause, r.at, |m| m.last_announced_ms >= r.since);
        }
    }

    /// The player left the universe without a logout; keeps the earliest moment if they were already gone.
    fn depart(&mut self, at: i64) {
        if self.in_pu && self.departure.is_none() {
            self.departure = Some(Departure { at });
        }
        self.in_pu = false;
    }

    fn apply(&mut self, e: &Ev) {
        let at = e.at_ms;
        match e.kind.as_str() {
            sc_gamelog::kind::CONTRACT_ACCEPTED => {
                self.in_pu = true;
                let (Some(id), Some(title)) = (e.ref_id.clone(), e.subject.clone()) else { return };
                match self.index.get(&id) {
                    Some(&i) => {
                        let m = &mut self.missions[i];
                        m.last_announced_ms = at;
                        // The game brought it back, so whatever was concluded about losing it was wrong.
                        if m.outcome.as_deref() == Some(outcome::LOST) {
                            m.reopen();
                        }
                    }
                    None => {
                        let detail: Value = e.detail.as_deref().and_then(|d| serde_json::from_str(d).ok()).unwrap_or(Value::Null);
                        self.index.insert(id.clone(), self.missions.len());
                        self.missions.push(Mission {
                            mission_id: id,
                            player: e.player.clone(),
                            channel: e.channel.clone(),
                            branch: e.branch.clone(),
                            p4_change: e.p4_change.clone(),
                            title,
                            reputation: detail["reputation"].as_i64(),
                            blueprint: detail["blueprint"].as_bool().unwrap_or(false),
                            accepted_ms: at,
                            last_announced_ms: at,
                            ..Default::default()
                        });
                    }
                }
            }
            sc_gamelog::kind::MISSION_END | sc_gamelog::kind::MISSION_RESULT => {
                let Some(id) = e.ref_id.clone() else { return };
                let entry = self.ends.entry(id.clone()).or_default();
                if e.kind == sc_gamelog::kind::MISSION_END {
                    entry.0 = e.state.clone();
                } else {
                    entry.1 = e.state.clone();
                }
                let Some(result) = log_outcome(entry.0.as_deref(), entry.1.as_deref()) else { return };
                let Some(&i) = self.index.get(&id) else { return };
                let kicked = result == outcome::ABANDONED && self.kicked_at.is_some_and(|k| at >= k && at - k <= KICK_WINDOW_MS);
                let m = &mut self.missions[i];
                let ended = match (&m.source, m.ended_ms) {
                    // Both end lines of one mission: keep the first time.
                    (Some(s), Some(t)) if s == source::LOG => t.min(at),
                    _ => at,
                };
                m.settle(result, kicked.then_some(cause::KICKED_INACTIVE), source::LOG, ended);
            }
            sc_gamelog::kind::MISSION_LEFT => {
                // After a logout the game names each mission the player left; that turns the inference into a fact.
                let Some(&i) = e.ref_id.as_ref().and_then(|id| self.index.get(id)) else { return };
                let m = &mut self.missions[i];
                if m.cause.as_deref() == Some(cause::LOGOUT)
                    && m.source.as_deref() == Some(source::INFERRED)
                    && m.ended_ms.is_some_and(|t| at >= t && at - t <= LEFT_WINDOW_MS)
                {
                    m.source = Some(source::LOG.to_string());
                }
            }
            sc_gamelog::kind::SERVER_LEFT => match e.state.as_deref() {
                Some("logout") => {
                    self.lose_open(at, cause::LOGOUT, at, |_| false);
                    self.departure = None;
                    self.rejoin = None;
                    self.in_pu = false;
                }
                Some("kicked_inactive") => {
                    self.kicked_at = Some(at);
                    self.depart(at);
                }
                _ => self.depart(at),
            },
            sc_gamelog::kind::GAME_MODE => match e.state.as_deref() {
                Some("pu") => {
                    if let Some(d) = self.departure.take() {
                        let before = self.shard_near(d.at).map(str::to_string);
                        let after = self.shard_near(at).map(str::to_string);
                        let moved = matches!((&before, &after), (Some(b), Some(a)) if a != b);
                        let lost_cause = if moved { cause::SHARD_CHANGE } else { cause::NOT_CARRIED_OVER };
                        self.rejoin = Some(Rejoin { at, since: d.at, lost_cause });
                    }
                    self.in_pu = true;
                }
                _ => self.depart(at),
            },
            sc_gamelog::kind::QUIT => self.depart(at),
            LOG_END => self.depart(at),
            // A move to another shard while playing (not via the menu, which the rejoin check handles).
            "shard_change" if self.in_pu && self.departure.is_none() && self.rejoin.is_none() => {
                self.rejoin = Some(Rejoin { at, since: at - REANNOUNCE_WINDOW_MS, lost_cause: cause::SHARD_CHANGE });
            }
            _ => {}
        }
    }
}

/// Replays Game.log `events` (in time order) against the telemetry's `shards` and returns every accepted mission
/// with what is known about its end at `now`.
pub fn derive(events: &[Ev], shards: &[ShardSpan], now: i64) -> Vec<Mission> {
    let mut real: Vec<&ShardSpan> = shards.iter().filter(|s| s.is_real()).collect();
    real.sort_by_key(|s| s.start_ms);

    // Moves between real shards while playing. A move next to a load into the universe is a rejoin instead.
    let joins: Vec<i64> = events
        .iter()
        .filter(|e| e.kind == sc_gamelog::kind::GAME_MODE && e.state.as_deref() == Some("pu"))
        .map(|e| e.at_ms)
        .collect();
    let mut all: Vec<Ev> = events.to_vec();
    for pair in real.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let near_join = joins.iter().any(|j| (j - b.start_ms).abs() <= SHARD_NEAR_MS);
        if a.key != b.key && !near_join {
            all.push(Ev { at_ms: b.start_ms, kind: "shard_change".into(), ..Default::default() });
        }
    }
    all.sort_by_key(|e| e.at_ms);

    let mut replay = Replay {
        missions: Vec::new(),
        index: HashMap::new(),
        shards: real,
        in_pu: false,
        departure: None,
        rejoin: None,
        kicked_at: None,
        ends: HashMap::new(),
    };
    for e in &all {
        replay.advance(e.at_ms);
        replay.apply(e);
    }
    replay.advance(now);
    let risk = replay
        .departure
        .as_ref()
        .map(|d| d.at + RECOVERY_GRACE_MS)
        .or(replay.rejoin.as_ref().map(|r| r.at + REANNOUNCE_WINDOW_MS));
    for m in replay.missions.iter_mut().filter(|m| m.is_open()) {
        m.at_risk_until_ms = risk;
    }
    replay.missions
}

const MISSION_KINDS: &str =
    "'contract_accepted', 'mission_end', 'mission_result', 'mission_left', 'server_left', 'game_mode', 'quit'";

/// The Game.log events [`derive`] needs, plus a [`LOG_END`] for each log file that ended without a clean quit.
fn load_events(conn: &Connection) -> rusqlite::Result<Vec<Ev>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT at_ms, kind, player, channel, branch, p4_change, subject, state, ref_id, detail FROM log_events
         WHERE kind IN ({MISSION_KINDS}) ORDER BY at_ms, id"
    ))?;
    let mut events = stmt
        .query_map([], |r| {
            Ok(Ev {
                at_ms: r.get(0)?,
                kind: r.get(1)?,
                player: r.get(2)?,
                channel: r.get(3)?,
                branch: r.get(4)?,
                p4_change: r.get(5)?,
                subject: r.get(6)?,
                state: r.get(7)?,
                ref_id: r.get(8)?,
                detail: r.get(9)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    // Each log file starts with a session_start. A file whose lines stop without a quit crashed: its last line is
    // when the player left.
    let starts: Vec<i64> = conn
        .prepare("SELECT at_ms FROM log_events WHERE kind = 'session_start' ORDER BY at_ms")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut ends = Vec::new();
    for (i, &start) in starts.iter().enumerate() {
        let next = starts.get(i + 1).copied();
        let last_quit: Option<i64> = conn.query_row(
            "SELECT MAX(at_ms) FROM log_events WHERE kind = 'quit' AND at_ms >= ?1 AND (?2 IS NULL OR at_ms < ?2)",
            params![start, next],
            |r| r.get(0),
        )?;
        if last_quit.is_some() {
            continue;
        }
        let last: Option<i64> = conn.query_row(
            "SELECT MAX(at_ms) FROM log_events WHERE at_ms >= ?1 AND (?2 IS NULL OR at_ms < ?2)",
            params![start, next],
            |r| r.get(0),
        )?;
        let Some(last) = last else { continue };
        let ended = match next {
            Some(_) => true,
            // The newest log: only over once the game is seen to have stopped after it started.
            None => conn
                .query_row(
                    "SELECT 1 FROM intervals WHERE kind = 'running' AND open = 0 AND end_ms >= ?1 LIMIT 1",
                    params![last],
                    |_| Ok(()),
                )
                .optional()?
                .is_some(),
        };
        if ended {
            ends.push(Ev { at_ms: last, kind: LOG_END.into(), ..Default::default() });
        }
    }
    events.extend(ends);
    events.sort_by_key(|e| e.at_ms);
    Ok(events)
}

fn load_shards(conn: &Connection) -> rusqlite::Result<Vec<ShardSpan>> {
    conn.prepare("SELECT start_ms, end_ms, key, label FROM intervals WHERE kind = 'shard' ORDER BY start_ms")?
        .query_map([], |r| Ok(ShardSpan { start_ms: r.get(0)?, end_ms: r.get(1)?, key: r.get(2)?, label: r.get(3)? }))?
        .collect()
}

fn load_missions(conn: &Connection) -> rusqlite::Result<HashMap<String, Mission>> {
    let mut stmt = conn.prepare(
        "SELECT mission_id, player, channel, branch, p4_change, title, reputation, blueprint, accepted_ms,
                last_announced_ms, ended_ms, outcome, cause, source, at_risk_until_ms FROM missions",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(Mission {
            mission_id: r.get(0)?,
            player: r.get(1)?,
            channel: r.get(2)?,
            branch: r.get(3)?,
            p4_change: r.get(4)?,
            title: r.get(5)?,
            reputation: r.get(6)?,
            blueprint: r.get::<_, i64>(7)? != 0,
            accepted_ms: r.get(8)?,
            last_announced_ms: r.get(9)?,
            ended_ms: r.get(10)?,
            outcome: r.get(11)?,
            cause: r.get(12)?,
            source: r.get(13)?,
            at_risk_until_ms: r.get(14)?,
        })
    })?;
    rows.map(|m| m.map(|m| (m.mission_id.clone(), m))).collect()
}

/// Re-derives the `missions` table from `log_events` and writes only what changed, then re-links the telemetry's
/// tracking stints. Returns the number of missions written or removed.
pub fn rebuild(conn: &Connection, now: i64) -> rusqlite::Result<usize> {
    let derived = derive(&load_events(conn)?, &load_shards(conn)?, now);
    conn.execute_batch("SAVEPOINT missions")?;
    let result = (|| {
        let mut stored = load_missions(conn)?;
        let mut changed = 0;
        for m in &derived {
            if stored.remove(&m.mission_id).as_ref() == Some(m) {
                continue;
            }
            conn.execute(
                "INSERT INTO missions (mission_id, player, channel, branch, p4_change, title, reputation, blueprint,
                     accepted_ms, last_announced_ms, ended_ms, outcome, cause, source, at_risk_until_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
                 ON CONFLICT (mission_id) DO UPDATE SET player = ?2, channel = ?3, branch = ?4, p4_change = ?5,
                     title = ?6, reputation = ?7, blueprint = ?8, accepted_ms = ?9, last_announced_ms = ?10,
                     ended_ms = ?11, outcome = ?12, cause = ?13, source = ?14, at_risk_until_ms = ?15",
                params![
                    m.mission_id, m.player, m.channel, m.branch, m.p4_change, m.title, m.reputation, m.blueprint as i64,
                    m.accepted_ms, m.last_announced_ms, m.ended_ms, m.outcome, m.cause, m.source, m.at_risk_until_ms
                ],
            )?;
            changed += 1;
        }
        // Missions whose acceptance is no longer in the log (retention purged it, or history was cleared).
        for id in stored.keys() {
            conn.execute("DELETE FROM missions WHERE mission_id = ?1", params![id])?;
            changed += 1;
        }
        link_tracks(conn)?;
        Ok(changed)
    })();
    match result {
        Ok(n) => {
            conn.execute_batch("RELEASE missions")?;
            Ok(n)
        }
        Err(e) => {
            let _ = conn.execute_batch("ROLLBACK TO missions; RELEASE missions");
            Err(e)
        }
    }
}

/// A tracking stint and a mission are the same contract when the titles match, the player matches, and the mission
/// was running while it was tracked. The log can lag the telemetry by this much.
const LINK_SLACK_MS: i64 = 10_000;
/// When several missions with the same title fit, the one that ended as tracking stopped (within this long) wins.
const LINK_END_AFTER_MS: i64 = 120_000;

/// Links each telemetry tracking stint to its Game.log mission when exactly one mission fits; otherwise marks it
/// `ambiguous` (several fit) or `none`. Stints carried over from before schema v9 keep the link they had.
/// Returns the stints changed.
pub fn link_tracks(conn: &Connection) -> rusqlite::Result<usize> {
    struct M {
        id: String,
        title: String,
        player: Option<String>,
        accepted_ms: i64,
        ended_ms: Option<i64>,
    }
    let missions: Vec<M> = conn
        .prepare("SELECT mission_id, title, player, accepted_ms, ended_ms FROM missions")?
        .query_map([], |r| {
            Ok(M {
                id: r.get(0)?,
                title: plain_title(&r.get::<_, String>(1)?),
                player: r.get(2)?,
                accepted_ms: r.get(3)?,
                ended_ms: r.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut by_title: HashMap<&str, Vec<&M>> = HashMap::new();
    for m in &missions {
        by_title.entry(m.title.as_str()).or_default().push(m);
    }

    type Track = (i64, String, Option<String>, i64, i64, Option<String>, Option<String>);
    let tracks: Vec<Track> = conn
        .prepare("SELECT id, title, player, start_ms, end_ms, mission_id, link FROM contract_tracks WHERE legacy IS NULL")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)))?
        .collect::<rusqlite::Result<_>>()?;

    let mut changed = 0;
    for (id, title, player, start, end, mission_id, link) in tracks {
        let title = plain_title(&title);
        let fits: Vec<&M> = by_title
            .get(title.as_str())
            .into_iter()
            .flatten()
            .copied()
            .filter(|m| {
                m.accepted_ms <= start + LINK_SLACK_MS
                    && m.ended_ms.is_none_or(|e| e >= start - LINK_SLACK_MS)
                    && match (&m.player, &player) {
                        (Some(a), Some(b)) if !a.is_empty() && !b.is_empty() => a == b,
                        _ => true,
                    }
            })
            .collect();
        let chosen: Option<&M> = match fits.as_slice() {
            [] => None,
            [one] => Some(one),
            several => {
                let ending: Vec<&M> = several
                    .iter()
                    .copied()
                    .filter(|m| m.ended_ms.is_some_and(|e| e >= end - LINK_SLACK_MS && e <= end + LINK_END_AFTER_MS))
                    .collect();
                match ending.as_slice() {
                    [one] => Some(one),
                    _ => None,
                }
            }
        };
        let (want_mission, want_link) = match chosen {
            Some(m) => (Some(m.id.clone()), "auto"),
            None if fits.len() > 1 => (None, "ambiguous"),
            None => (None, "none"),
        };
        if mission_id != want_mission || link.as_deref() != Some(want_link) {
            conn.execute(
                "UPDATE contract_tracks SET mission_id = ?2, link = ?3 WHERE id = ?1",
                params![id, want_mission, want_link],
            )?;
            changed += 1;
        }
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sc_gamelog::LogParser;

    const P: &str = "MrKraken";

    /// Parses real-format log lines into events, as the recorder would store them.
    fn events(lines: &[String]) -> Vec<Ev> {
        let mut parser = LogParser::new();
        lines
            .iter()
            .flat_map(|l| parser.parse_line(l))
            .map(|e| Ev {
                at_ms: e.at_ms,
                kind: e.kind.to_string(),
                player: Some(P.into()),
                channel: Some("LIVE".into()),
                subject: e.subject,
                state: e.state,
                ref_id: e.ref_id,
                detail: e.detail,
                ..Default::default()
            })
            .collect()
    }

    fn t(time: &str) -> String {
        format!("<2026-12-19T{time}Z>")
    }
    fn ms(time: &str) -> i64 {
        sc_gamelog::parse_timestamp(&t(time)).unwrap().0
    }
    fn accepted(time: &str, id: &str, title: &str) -> String {
        format!("{} [Notice] <SHUDEvent_OnNotification> Added notification \"Contract Accepted:  {title} <EM4>[50 Rep]</EM4>: \" [1] to queue. New queue size: 1, MissionId: [{id}], ObjectiveId: [] [Team_CoreGameplayFeatures][Missions][Comms]", t(time))
    }
    fn ended(time: &str, id: &str, completion: &str, reason: &str) -> String {
        format!("{} [Notice] <EndMission> Ending mission for player. MissionId[{id}] Player[{P}] PlayerId[1] CompletionType[{completion}] Reason[{reason}] [Team_MissionFeatures][Missions]", t(time))
    }
    fn mission_state(time: &str, id: &str, state: &str) -> String {
        format!("{} [Notice] <MissionEnded> Received MissionEnded push message for: mission_id {id} - mission_state MISSION_STATE_{state} [Team_GameServices][Missions]", t(time))
    }
    fn mode(time: &str, rules: &str) -> String {
        format!("{} [Notice] <Context Establisher Done> establisher=\"CReplicationModel\" runningTime=1.0 map=\"megamap\" gamerules=\"{rules}\" sessionId=\"s\" [Team_Network]", t(time))
    }
    fn left(time: &str, reason: &str) -> String {
        format!("{} [Notice] <Channel Disconnected> cause=30016 reason=\"Remote Disconnect - {reason}\" frame=1 isRemote=1 viewState=eCVS_InGame map=\"megamap\" gamerules=\"SC_Default\" hostType=\"Replicant\" remoteAddr=192.0.2.1:1 localAddr=0.0.0.0:2 connection={{3, 1}} session=117f17d0b4b0468b node_id=n nickname=\"{P}\" playerGEID=1 uptime_secs=1.0 [Team_Network]", t(time))
    }
    fn quit(time: &str, reason: &str) -> String {
        format!("{} [Notice] <SystemQuit> CSystem::Quit invoked with - cause=30016, reason={reason}, exitCode=0, thread id=1, main thread id=1 [Team_Unknown][System]", t(time))
    }
    fn log_end(time: &str) -> Ev {
        Ev { at_ms: ms(time), kind: LOG_END.into(), ..Default::default() }
    }
    fn shard(from: &str, to: &str, key: &str) -> ShardSpan {
        ShardSpan { start_ms: ms(from), end_ms: ms(to), key: key.into(), label: key.into() }
    }

    fn find<'a>(missions: &'a [Mission], id: &str) -> &'a Mission {
        missions.iter().find(|m| m.mission_id == id).unwrap_or_else(|| panic!("no mission {id}"))
    }
    fn result(m: &Mission) -> (Option<&str>, Option<&str>, Option<&str>) {
        (m.outcome.as_deref(), m.cause.as_deref(), m.source.as_deref())
    }

    #[test]
    fn log_results_are_authoritative() {
        let ev = events(&[
            mode("10:00:00.000", "SC_Default"),
            accepted("10:01:00.000", "a", "Ship In Distress"),
            accepted("10:02:00.000", "b", "Missing: X"),
            accepted("10:03:00.000", "c", "Remove Hostile Forces"),
            accepted("10:04:00.000", "d", "Courier"),
            mission_state("10:10:00.000", "a", "COMPLETED"),
            ended("10:10:00.000", "a", "Complete", "Mission Ended"),
            ended("10:11:00.000", "b", "Abandon", "Player left"),
            mission_state("10:12:00.000", "c", "ENDED"),
            ended("10:12:00.001", "c", "Deactivate", "Mission Ended"),
            mission_state("10:13:00.000", "d", "EXPIRED"),
        ]);
        let m = derive(&ev, &[], ms("11:00:00.000"));
        assert_eq!(m.len(), 4);
        assert_eq!(result(find(&m, "a")), (Some("completed"), None, Some("log")));
        assert_eq!(find(&m, "a").ended_ms, Some(ms("10:10:00.000")));
        assert_eq!(result(find(&m, "b")), (Some("abandoned"), None, Some("log")));
        assert_eq!(result(find(&m, "c")), (Some("withdrawn"), None, Some("log")), "Deactivate is a withdrawn contract");
        assert_eq!(result(find(&m, "d")), (Some("expired"), None, Some("log")), "the game's own expiry");
        assert_eq!(find(&m, "a").reputation, Some(50));
    }

    #[test]
    fn re_announcements_are_not_new_missions() {
        let ev = events(&[
            mode("10:00:00.000", "SC_Default"),
            accepted("10:01:00.000", "a", "Recover Lost Cargo"),
            accepted("10:17:00.000", "a", "Recover Lost Cargo"),
        ]);
        let m = derive(&ev, &[], ms("10:20:00.000"));
        assert_eq!(m.len(), 1);
        assert_eq!((m[0].accepted_ms, m[0].last_announced_ms), (ms("10:01:00.000"), ms("10:17:00.000")));
        assert!(m[0].outcome.is_none() && m[0].at_risk_until_ms.is_none());
    }

    /// 19 Dec: the window was closed in the universe; the next session re-announced every open mission, which then
    /// ended in that session or was dropped by its logout.
    #[test]
    fn a_closed_window_keeps_missions_that_come_back_and_a_logout_drops_the_rest() {
        let ev = events(&[
            mode("16:41:24.001", "SC_Default"),
            accepted("19:52:19.254", "3a1b242c", "Cease and Desist"),
            accepted("19:52:25.507", "2ef68fca", "Missing: Purvis Eichman"),
            accepted("19:54:22.247", "5cbc58b1", "Remove Hostile Forces"),
            quit("22:21:26.940", "User closed the application"),
            mode("22:22:15.222", "SC_Frontend"),
            accepted("22:23:05.613", "3a1b242c", "Cease and Desist"),
            accepted("22:23:05.613", "2ef68fca", "Missing: Purvis Eichman"),
            accepted("22:23:05.614", "5cbc58b1", "Remove Hostile Forces"),
            mode("22:23:08.289", "SC_Default"),
            ended("23:30:27.359", "3a1b242c", "Abandon", "Player left"),
            mission_state("23:54:21.782", "5cbc58b1", "ENDED"),
            ended("23:54:21.782", "5cbc58b1", "Deactivate", "Mission Ended"),
            left("23:59:14.671", "Player requested disconnect"),
            format!("{} [Notice] <PlayerLeft> Received PlayerLeft push message for: mission_id 2ef68fca - player_id 1 [Team_GameServices][Missions]", t("23:59:15.623")),
            mode("23:59:18.590", "SC_Frontend"),
            quit("23:59:22.136", "Quit via console command"),
        ]);
        let shards = [shard("16:40:39.000", "22:21:26.000", "pub_110"), shard("22:22:22.000", "23:59:15.000", "pub_110")];

        // While the window was closed the open missions were at risk, not lost.
        let during = derive(&ev[..5], &shards, ms("22:22:00.000"));
        assert!(during.iter().all(|m| m.outcome.is_none()));
        assert_eq!(during[0].at_risk_until_ms, Some(ms("22:21:26.940") + RECOVERY_GRACE_MS));

        let m = derive(&ev, &shards, ms("23:59:59.000"));
        assert_eq!(m.len(), 3, "re-announced missions are the same missions");
        assert_eq!(result(find(&m, "3a1b242c")), (Some("abandoned"), None, Some("log")));
        assert_eq!(result(find(&m, "5cbc58b1")), (Some("withdrawn"), None, Some("log")));
        let lost = find(&m, "2ef68fca");
        assert_eq!(result(lost), (Some("lost"), Some("logout"), Some("log")), "the game confirmed the logout dropped it");
        assert_eq!(lost.ended_ms, Some(ms("23:59:14.671")));
        assert_eq!(lost.accepted_ms, ms("19:52:25.507"), "accepted when first accepted, not when re-announced");
    }

    #[test]
    fn missions_not_brought_back_after_rejoining_are_lost() {
        let ev = events(&[
            mode("10:00:00.000", "SC_Default"),
            accepted("10:01:00.000", "kept", "A"),
            accepted("10:02:00.000", "gone", "B"),
            quit("10:05:00.000", "User closed the application"),
            mode("10:07:00.000", "SC_Frontend"),
            mode("10:08:00.000", "SC_Default"),
            accepted("10:08:10.000", "kept", "A"),
        ]);
        let same = [shard("09:59:00.000", "10:05:00.000", "s1"), shard("10:07:50.000", "11:00:00.000", "s1")];
        let pending = derive(&ev, &same, ms("10:08:30.000"));
        assert!(find(&pending, "gone").outcome.is_none(), "still inside the re-announce window");
        assert_eq!(find(&pending, "gone").at_risk_until_ms, Some(ms("10:08:00.000") + REANNOUNCE_WINDOW_MS));

        let m = derive(&ev, &same, ms("10:20:00.000"));
        assert!(find(&m, "kept").outcome.is_none());
        assert_eq!(find(&m, "gone").source.as_deref(), Some("inferred"), "no line from the game says so");
        assert_eq!(result(find(&m, "gone")), (Some("lost"), Some("not_carried_over"), Some("inferred")));

        let moved = [shard("09:59:00.000", "10:05:00.000", "s1"), shard("10:07:50.000", "11:00:00.000", "s2")];
        let m = derive(&ev, &moved, ms("10:20:00.000"));
        assert_eq!(result(find(&m, "gone")), (Some("lost"), Some("shard_change"), Some("inferred")));
        assert!(find(&m, "kept").outcome.is_none(), "re-announced on the new shard, so Game.log wins");
    }

    #[test]
    fn a_crash_without_a_rejoin_loses_missions_after_the_grace_period() {
        let ev = {
            let mut ev = events(&[mode("10:00:00.000", "SC_Default"), accepted("10:01:00.000", "a", "A")]);
            ev.push(log_end("10:30:00.000"));
            ev
        };
        let at_risk = derive(&ev, &[], ms("10:40:00.000"));
        assert!(at_risk[0].outcome.is_none());
        assert_eq!(at_risk[0].at_risk_until_ms, Some(ms("10:45:00.000")));
        let m = derive(&ev, &[], ms("10:46:00.000"));
        assert_eq!(result(&m[0]), (Some("lost"), Some("no_rejoin"), Some("inferred")));
        assert_eq!(m[0].ended_ms, Some(ms("10:45:00.000")));

        // Back within the window and re-announced: still open.
        let mut back = ev.clone();
        back.extend(events(&[mode("10:40:00.000", "SC_Default"), accepted("10:40:05.000", "a", "A")]));
        let m = derive(&back, &[], ms("11:30:00.000"));
        assert!(m[0].outcome.is_none());
        // Back too late: lost, even though the player joined again.
        let mut late = ev;
        late.extend(events(&[mode("10:50:00.000", "SC_Default")]));
        let m = derive(&late, &[], ms("11:30:00.000"));
        assert_eq!(result(&m[0]), (Some("lost"), Some("no_rejoin"), Some("inferred")));
    }

    #[test]
    fn an_inactivity_kick_is_named() {
        let ev = events(&[
            mode("00:00:00.000", "SC_Default"),
            accepted("00:02:39.017", "a", "Return Missing Box"),
            accepted("00:02:42.911", "b", "Return Missing Box"),
            ended("00:20:00.000", "b", "Abandon", "Player left"),
            left("00:34:56.055", "player inactive"),
            ended("00:34:56.234", "a", "Abandon", "Player left"),
        ]);
        let m = derive(&ev, &[], ms("02:00:00.000"));
        assert_eq!(result(find(&m, "a")), (Some("abandoned"), Some("kicked_inactive"), Some("log")));
        assert_eq!(result(find(&m, "b")), (Some("abandoned"), None, Some("log")), "an abandon before the kick is the player's");
    }

    #[test]
    fn moving_shard_while_playing_loses_missions_that_are_not_brought_back() {
        let ev = events(&[mode("10:00:00.000", "SC_Default"), accepted("10:01:00.000", "a", "A"), accepted("10:02:00.000", "b", "B")]);
        let mut with_reannounce = ev.clone();
        with_reannounce.extend(events(&[accepted("10:30:10.000", "b", "B")]));
        with_reannounce.sort_by_key(|e| e.at_ms);
        let shards = [shard("09:59:00.000", "10:30:00.000", "s1"), shard("10:30:00.000", "11:00:00.000", "s2")];
        let m = derive(&with_reannounce, &shards, ms("10:40:00.000"));
        assert_eq!(result(find(&m, "a")), (Some("lost"), Some("shard_change"), Some("inferred")));
        assert!(find(&m, "b").outcome.is_none());

        let menu = [
            shard("09:59:00.000", "10:30:00.000", "s1"),
            ShardSpan { start_ms: ms("10:30:00.000"), end_ms: ms("10:30:05.000"), key: "s1".into(), label: "heuristic_cycle".into() },
            shard("10:30:05.000", "10:31:00.000", "local_shard"),
            shard("10:31:00.000", "11:00:00.000", "s1"),
        ];
        let m = derive(&ev, &menu, ms("10:40:00.000"));
        assert!(m.iter().all(|m| m.outcome.is_none()), "the menu's local shard and heuristic labels are not moves");
    }

    #[test]
    fn stints_link_only_to_a_single_fitting_mission() {
        let path = crate::db::tests::temp_db("link");
        let conn = crate::db::open(&path).unwrap();
        for (id, accepted, ended) in [("box1", 1_000_i64, Some(350_000_i64)), ("box2", 2_000, Some(900_000)), ("cargo", 3_000, None)] {
            let title = if id == "cargo" { "Recover Lost Cargo" } else { "Return Missing Box" };
            conn.execute(
                "INSERT INTO missions (mission_id, title, player, accepted_ms, last_announced_ms, ended_ms) VALUES (?1, ?2, 'K', ?3, ?3, ?4)",
                params![id, title, accepted, ended],
            )
            .unwrap();
        }
        for (contract, title, start, end) in [
            ("t1", "Return Missing Box [100/175 Rep]", 5_000_i64, 20_000_i64), // both boxes running, neither ends with it
            ("t2", "Return Missing Box [100/175 Rep]", 300_000, 349_000),      // box1 ended as tracking stopped
            ("t3", "Recover Lost Cargo [100/400 Rep] [BP]*", 4_000, 9_000),
            ("t4", "Something Else", 4_000, 9_000),
        ] {
            conn.execute(
                "INSERT INTO contract_tracks (contract_id, title, player, start_ms, end_ms) VALUES (?1, ?2, 'K', ?3, ?4)",
                params![contract, title, start, end],
            )
            .unwrap();
        }
        assert_eq!(link_tracks(&conn).unwrap(), 4);
        let link = |c: &str| -> (Option<String>, String) {
            conn.query_row("SELECT mission_id, link FROM contract_tracks WHERE contract_id = ?1", [c], |r| Ok((r.get(0)?, r.get(1)?))).unwrap()
        };
        assert_eq!(link("t1"), (None, "ambiguous".into()), "two identical missions at once: no guess");
        assert_eq!(link("t2"), (Some("box1".into()), "auto".into()));
        assert_eq!(link("t3"), (Some("cargo".into()), "auto".into()));
        assert_eq!(link("t4"), (None, "none".into()));
        assert_eq!(link_tracks(&conn).unwrap(), 0, "idempotent");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn plain_titles_drop_markers() {
        assert_eq!(plain_title("Ship In Distress [300 Rep] [BP]"), "Ship In Distress");
        assert_eq!(plain_title("Verified Bounty: X | VLRT (Solo)\u{a0} [50/100 Rep] [BP]*"), "Verified Bounty: X | VLRT (Solo)");
        assert_eq!(plain_title("Missing: Qadir Brandis"), "Missing: Qadir Brandis");
        assert_eq!(log_outcome(Some("ended"), Some("complete")), Some("completed"));
        assert_eq!(log_outcome(Some("ended"), Some("deactivate")), Some("withdrawn"));
        assert_eq!(log_outcome(Some("ended"), None), None);
        assert_eq!(log_outcome(Some("withdrawn"), Some("abandon")), Some("withdrawn"));
    }
}
