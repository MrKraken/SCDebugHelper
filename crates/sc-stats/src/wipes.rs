//! Account wipes the player records by hand (schema v8). A wipe is scoped to one player and one backend
//! (LIVE or PTU) and flags which categories it reset. Range queries use it as a break point: rows from before
//! a wipe are left out of the flagged categories unless the page asks for them.

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

pub const LIVE: &str = "LIVE";
pub const PTU: &str = "PTU";

/// The backend a channel runs on. HOTFIX shares LIVE's backend; every other channel is PTU's; a blank channel
/// has none, so no wipe applies to it. Keep in step with `backendForChannel` in `src/lib/environment.ts`.
pub fn backend_of(channel: Option<&str>) -> Option<&'static str> {
    match channel.map(|c| c.trim().to_ascii_uppercase()).as_deref() {
        None | Some("") => None,
        Some("LIVE" | "HOTFIX") => Some(LIVE),
        Some(_) => Some(PTU),
    }
}

/// SQL giving the backend of `table.channel` (NULL when blank), matching [`backend_of`].
pub(crate) fn backend_sql(table: &str) -> String {
    format!(
        "CASE WHEN TRIM(COALESCE({table}.channel, '')) = '' THEN NULL
              WHEN UPPER(TRIM({table}.channel)) IN ('LIVE', 'HOTFIX') THEN 'LIVE' ELSE 'PTU' END"
    )
}

/// SQL that is true when a wipe flagged `flag` happened after `table`'s row, for its player and backend, at or
/// before the range end (`?2`). Such a row is from before the wipe.
pub(crate) fn pre_wipe_sql(table: &str, flag: &str) -> String {
    format!(
        "EXISTS (SELECT 1 FROM wipes w WHERE w.player = {table}.player AND w.backend = {} AND w.{flag} = 1
                 AND w.at_ms > {table}.at_ms AND w.at_ms <= ?2)",
        backend_sql(table)
    )
}

/// A recorded wipe.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Wipe {
    #[serde(default)]
    pub id: i64,
    pub player: String,
    /// `LIVE` or `PTU`.
    pub backend: String,
    pub at_ms: i64,
    pub auec: bool,
    pub rep: bool,
    pub blueprints: bool,
}

/// Records a wipe. At least one category must be flagged, and the backend must be LIVE or PTU.
pub fn record_wipe(conn: &Connection, wipe: &Wipe, now_ms: i64) -> Result<i64, String> {
    let backend = wipe.backend.trim().to_ascii_uppercase();
    if backend != LIVE && backend != PTU {
        return Err(format!("backend must be {LIVE} or {PTU}, not '{}'", wipe.backend));
    }
    if wipe.player.trim().is_empty() {
        return Err("a wipe needs a player".into());
    }
    if !(wipe.auec || wipe.rep || wipe.blueprints) {
        return Err("choose at least one thing that was wiped".into());
    }
    conn.execute(
        "INSERT INTO wipes (player, backend, at_ms, auec, rep, blueprints, created_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![wipe.player.trim(), backend, wipe.at_ms, wipe.auec, wipe.rep, wipe.blueprints, now_ms],
    )
    .map_err(|e| e.to_string())?;
    Ok(conn.last_insert_rowid())
}

pub fn delete_wipe(conn: &Connection, id: i64) -> Result<(), String> {
    conn.execute("DELETE FROM wipes WHERE id = ?1", params![id]).map(|_| ()).map_err(|e| e.to_string())
}

/// Every wipe, newest first.
pub fn list_wipes(conn: &Connection) -> Result<Vec<Wipe>, String> {
    let mut stmt = conn
        .prepare("SELECT id, player, backend, at_ms, auec, rep, blueprints FROM wipes ORDER BY at_ms DESC, id DESC")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok(Wipe {
                id: r.get(0)?,
                player: r.get(1)?,
                backend: r.get(2)?,
                at_ms: r.get(3)?,
                auec: r.get(4)?,
                rep: r.get(5)?,
                blueprints: r.get(6)?,
            })
        })
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<_, _>>().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wipes_round_trip_and_are_validated() {
        let path = crate::db::tests::temp_db("wipes_store");
        let conn = crate::db::open(&path).unwrap();
        let wipe = Wipe { id: 0, player: " Pilot ".into(), backend: "ptu".into(), at_ms: 5, auec: true, rep: false, blueprints: true };
        let id = record_wipe(&conn, &wipe, 9).unwrap();
        let listed = list_wipes(&conn).unwrap();
        assert_eq!(listed, [Wipe { id, player: "Pilot".into(), backend: "PTU".into(), ..wipe.clone() }]);
        assert!(record_wipe(&conn, &Wipe { backend: "EPTU".into(), ..wipe.clone() }, 0).is_err());
        assert!(record_wipe(&conn, &Wipe { auec: false, blueprints: false, ..wipe.clone() }, 0).is_err());
        assert!(record_wipe(&conn, &Wipe { player: " ".into(), ..wipe }, 0).is_err());
        delete_wipe(&conn, id).unwrap();
        assert!(list_wipes(&conn).unwrap().is_empty());
        drop(conn);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn hotfix_shares_lives_backend() {
        assert_eq!(backend_of(Some("LIVE")), Some(LIVE));
        assert_eq!(backend_of(Some("hotfix")), Some(LIVE));
        assert_eq!(backend_of(Some("PTU")), Some(PTU));
        assert_eq!(backend_of(Some("EPTU")), Some(PTU));
        assert_eq!(backend_of(Some(" ")), None);
        assert_eq!(backend_of(None), None);
    }
}
