//! The cockpit and systems part of the stats summary: time in each recorded state (lights, LAMP, gear, warning
//! panel, power, ...), warning and gear events, hits, and the per-minute readings in `metrics` (schema v7).

use crate::log_query::Count;
use crate::model::kind;
use crate::query::{Entry, Query, err, event_filter, grouped, sample_filter};
use rusqlite::{Connection, params};
use serde::Serialize;

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct StateGroup {
    /// The interval kind, e.g. `lights`, `gear` or `ann_misl`.
    pub kind: String,
    /// Time per state (`on` for flags), longest first.
    pub entries: Vec<Entry>,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct ShieldFace {
    pub face: String,
    pub count: i64,
    pub permille: i64,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Hits {
    pub hull_count: i64,
    /// Hull lost over all hits, in permille of one hull.
    pub hull_permille: i64,
    pub shields: Vec<ShieldFace>,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct MetricSummary {
    pub metric: String,
    /// Frames the average is over.
    pub n: i64,
    pub avg: f64,
    pub min: f64,
    pub max: f64,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Cockpit {
    /// Only the kinds that have time in the range.
    pub states: Vec<StateGroup>,
    /// Times a warning-panel light went into alert, by `<annunciator>:<severity>` (e.g. `misl:major`).
    pub warnings: Vec<Count>,
    pub gear_deploys: i64,
    pub gear_retracts: i64,
    pub hits: Hits,
    pub metrics: Vec<MetricSummary>,
}

fn count(conn: &Connection, q: &Query, kind: &str) -> Result<(i64, i64), String> {
    conn.query_row(
        &format!("SELECT COUNT(*), COALESCE(SUM(value), 0) FROM events WHERE kind = '{kind}' AND {}", event_filter(q)),
        params![q.from_ms, q.to_ms, q.channel, q.player, q.other(), q.list()],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .map_err(err)
}

fn by_detail(conn: &Connection, q: &Query, kind: &str) -> Result<Vec<(String, i64, i64)>, String> {
    let mut stmt = conn
        .prepare(&format!(
            "SELECT COALESCE(detail, ''), COUNT(*), COALESCE(SUM(value), 0) FROM events
             WHERE kind = '{kind}' AND {} GROUP BY 1 ORDER BY 2 DESC, 1",
            event_filter(q)
        ))
        .map_err(err)?;
    let rows = stmt
        .query_map(params![q.from_ms, q.to_ms, q.channel, q.player, q.other(), q.list()], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .map_err(err)?;
    rows.collect::<Result<_, _>>().map_err(err)
}

/// Summarises the cockpit and systems data. `metrics` needs schema v7.
pub(crate) fn cockpit(conn: &Connection, q: &Query, has_metrics: bool) -> Result<Cockpit, String> {
    let mut out = Cockpit::default();
    for k in kind::VEHICLE_STATES.into_iter().chain(kind::ACTOR_STATES).chain(kind::DEVICE_STATES) {
        let entries = grouped(conn, q, k)?;
        if !entries.is_empty() {
            out.states.push(StateGroup { kind: k.to_string(), entries });
        }
    }
    out.warnings = by_detail(conn, q, "warning")?.into_iter().map(|(key, count, _)| Count { key, count }).collect();
    out.gear_deploys = count(conn, q, "gear_deploy")?.0;
    out.gear_retracts = count(conn, q, "gear_retract")?.0;
    let (hull_count, hull_permille) = count(conn, q, "hull_hit")?;
    out.hits = Hits {
        hull_count,
        hull_permille,
        shields: by_detail(conn, q, "shield_hit")?
            .into_iter()
            .map(|(face, count, permille)| ShieldFace { face, count, permille })
            .collect(),
    };
    if has_metrics {
        let mut stmt = conn
            .prepare(&format!(
                "SELECT metric, SUM(n), SUM(sum) / MAX(SUM(n), 1), MIN(min), MAX(max) FROM metrics WHERE {}
                 GROUP BY metric HAVING SUM(n) > 0 ORDER BY metric",
                sample_filter(q)
            ))
            .map_err(err)?;
        let rows = stmt
            .query_map(params![q.from_ms, q.to_ms, q.channel, q.player, q.other(), q.list()], |r| {
                Ok(MetricSummary { metric: r.get(0)?, n: r.get(1)?, avg: r.get(2)?, min: r.get(3)?, max: r.get(4)? })
            })
            .map_err(err)?;
        out.metrics = rows.collect::<Result<_, _>>().map_err(err)?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{self, tests::temp_db};

    #[test]
    fn summarises_states_warnings_hits_and_metrics() {
        let path = temp_db("cockpit_query");
        let conn = db::open(&path).unwrap();
        for (kind, key, start, end) in [
            ("lights", "on", 0_i64, 60_000_i64),
            ("lights", "on", 100_000, 130_000),
            ("gear", "deployed", 0, 10_000),
            ("gear", "retracted", 10_000, 50_000),
            ("ann_misl", "major_flashing", 20_000, 25_000),
        ] {
            conn.execute(
                "INSERT INTO intervals (kind, key, label, player, start_ms, end_ms, open) VALUES (?1, ?2, ?2, 'K', ?3, ?4, 0)",
                params![kind, key, start, end],
            )
            .unwrap();
        }
        for (kind, at, value, detail) in [
            ("warning", 20_000_i64, None, "misl:major"),
            ("warning", 30_000, None, "misl:major"),
            ("warning", 40_000, None, "hit:minor"),
            ("gear_deploy", 1_000, None, ""),
            ("gear_retract", 9_000, None, ""),
            ("hull_hit", 5_000, Some(30_i64), "{\"frames\":2}"),
            ("hull_hit", 6_000, Some(70), "{\"frames\":1}"),
            ("shield_hit", 5_000, Some(200), "front"),
            ("shield_hit", 6_000, Some(100), "front"),
            ("shield_hit", 7_000, Some(50), "left"),
        ] {
            conn.execute(
                "INSERT INTO events (kind, at_ms, player, value, detail) VALUES (?1, ?2, 'K', ?3, ?4)",
                params![kind, at, value, detail],
            )
            .unwrap();
        }
        for (metric, start, n, sum, min, max) in [("body_temperature", 0_i64, 60_i64, 2_220.0_f64, 36.0_f64, 38.0_f64), ("body_temperature", 60_000, 60, 2_280.0, 37.0, 39.0)] {
            conn.execute(
                "INSERT INTO metrics (start_ms, end_ms, player, metric, n, sum, min, max) VALUES (?1, ?1 + 59000, 'K', ?2, ?3, ?4, ?5, ?6)",
                params![start, metric, n, sum, min, max],
            )
            .unwrap();
        }
        drop(conn);

        let mut q = Query::default();
        q.to_ms = 200_000;
        let conn = crate::query::open_read(&path).unwrap().unwrap();
        let c = cockpit(&conn, &q, true).unwrap();
        let lights = c.states.iter().find(|s| s.kind == "lights").unwrap();
        assert_eq!(lights.entries[0].ms, 90_000);
        let gear = c.states.iter().find(|s| s.kind == "gear").unwrap();
        assert_eq!((gear.entries[0].key.as_str(), gear.entries[0].ms), ("retracted", 40_000));
        assert!(c.states.iter().all(|s| s.kind != "lamp"), "kinds without time are left out");
        assert_eq!(c.warnings, [Count { key: "misl:major".into(), count: 2 }, Count { key: "hit:minor".into(), count: 1 }]);
        assert_eq!((c.gear_deploys, c.gear_retracts), (1, 1));
        assert_eq!((c.hits.hull_count, c.hits.hull_permille), (2, 100));
        assert_eq!(c.hits.shields[0], ShieldFace { face: "front".into(), count: 2, permille: 300 });
        assert_eq!(c.metrics.len(), 1);
        assert_eq!((c.metrics[0].n, c.metrics[0].min, c.metrics[0].max), (120, 36.0, 39.0));
        assert!((c.metrics[0].avg - 37.5).abs() < 1e-9);

        let without = cockpit(&conn, &q, false).unwrap();
        assert!(without.metrics.is_empty());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
