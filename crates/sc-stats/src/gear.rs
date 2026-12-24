//! How long the player wore, holstered or held each item, worked out from Game.log's attachment lines (schema v10).
//!
//! The log says when an item goes into a slot but not when it leaves one, so a stretch ends when the item turns up in
//! another slot, another item takes the slot, the item is stored, the character loads again, or the player leaves the
//! persistent universe. An item that was dropped keeps counting until one of those happens. That mostly affects food
//! and carried boxes, which the weapon list leaves out: it only has items that were holstered at some point.

use crate::db;
use crate::query::{Page, Query, paged, sample_filter};
use crate::tracker::LogContext;
use rusqlite::{Connection, OptionalExtension, params};
use sc_gamelog::{LogEvent, LogParser, kind, parse_timestamp};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

const DAY_MS: i64 = 86_400_000;
/// The first slot attached whenever the character loads.
const BODY_SLOT: &str = "Body_ItemPort";
/// SQL for the slots a weapon or tool is carried in.
const HOLSTERED: &str = "(slot GLOB 'wep_*' OR slot GLOB 'utility_attach_*')";
const IN_HAND: &str = "slot GLOB 'weapon_attach_hand_*'";
const WORN: &str = "(slot GLOB 'Armor_*' OR slot = 'backpack')";

/// The slots worth keeping; magazines, scopes, body parts and the like are not.
fn is_recorded(slot: &str) -> bool {
    slot == "backpack" || ["Armor_", "wep_", "utility_attach_", "weapon_attach_hand_"].iter().any(|p| slot.starts_with(p))
}

/// One stretch of time an item spent in a slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GearRow {
    pub start_ms: i64,
    pub end_ms: i64,
    pub player: Option<String>,
    pub slot: String,
    pub item: String,
    pub entity_id: String,
}

/// Follows what is in each slot through one or more logs, read in order.
#[derive(Default)]
pub struct GearTracker {
    player: Option<String>,
    /// What is in each slot now; `end_ms` is only filled in when a row is taken.
    slots: Vec<GearRow>,
    closed: Vec<GearRow>,
    /// In the persistent universe. The main menu dresses the character in a default kit, which must not count. The
    /// kit is attached just before the log says which mode was loaded, so it is held here until then.
    counting: bool,
    changed: bool,
    last_ms: i64,
}

impl GearTracker {
    /// Takes in one log line: its time and the events parsed from it.
    pub fn line(&mut self, at: i64, events: &[LogEvent]) {
        for e in events {
            match e.kind {
                // A new log: the previous one ended with its last line.
                kind::SESSION_START => {
                    self.leave(self.last_ms);
                    self.player = None;
                }
                kind::GAME_MODE if e.state.as_deref() == Some("pu") => {
                    self.changed |= !self.counting;
                    self.counting = true;
                }
                kind::GAME_MODE | kind::QUIT => self.leave(at),
                kind::STORE => self.end(at, |g| Some(&g.entity_id) == e.ref_id.as_ref()),
                kind::ATTACHED => self.attach(at, e),
                _ => {}
            }
        }
        self.last_ms = at;
    }

    fn attach(&mut self, at: i64, e: &LogEvent) {
        let (Some(slot), Some(item), Some(entity_id)) = (&e.subject, &e.item, &e.ref_id) else { return };
        if self.player.is_some() && e.target.is_some() && self.player != e.target {
            return;
        }
        if self.player.is_none() {
            self.player = e.target.clone();
        }
        if slot == BODY_SLOT {
            self.end(at, |_| true);
        }
        if self.slots.iter().any(|g| &g.slot == slot && &g.entity_id == entity_id) {
            return;
        }
        // Slots that aren't recorded still say that the item left the one it was in.
        self.end(at, |g| &g.slot == slot || &g.entity_id == entity_id);
        if is_recorded(slot) {
            self.slots.push(GearRow {
                start_ms: at,
                end_ms: at,
                player: self.player.clone(),
                slot: slot.clone(),
                item: item.clone(),
                entity_id: entity_id.clone(),
            });
            self.changed |= self.counting;
        }
    }

    fn end(&mut self, at: i64, which: impl Fn(&GearRow) -> bool) {
        let (ended, kept) = std::mem::take(&mut self.slots).into_iter().partition(which);
        self.slots = kept;
        if self.counting {
            let ended: Vec<GearRow> = ended;
            self.changed |= !ended.is_empty();
            self.closed.extend(ended.into_iter().map(|g| GearRow { end_ms: at, ..g }).filter(|g| g.end_ms > g.start_ms));
        }
    }

    fn leave(&mut self, at: i64) {
        self.end(at, |_| true);
        self.counting = false;
    }

    /// Something was put on, taken off or swapped since the rows were last taken.
    pub fn changed(&self) -> bool {
        self.changed
    }

    /// The stretches that ended since the last call, and the ones still going, up to the last line read. Those come
    /// back longer next time, with the same start, slot and item.
    pub fn take_rows(&mut self) -> Vec<GearRow> {
        self.changed = false;
        let mut rows = std::mem::take(&mut self.closed);
        if self.counting {
            rows.extend(self.slots.iter().map(|g| GearRow { end_ms: self.last_ms, ..g.clone() }).filter(|g| g.end_ms > g.start_ms));
        }
        rows
    }
}

/// Records a stretch, or extends it when it is already there (reading a log twice changes nothing).
pub fn write(conn: &Connection, g: &GearRow, context: &LogContext) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO gear (start_ms, end_ms, player, channel, branch, p4_change, slot, item, entity_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT (start_ms, slot, entity_id) DO UPDATE SET
             end_ms = MAX(end_ms, excluded.end_ms), channel = COALESCE(channel, excluded.channel),
             branch = COALESCE(branch, excluded.branch), p4_change = COALESCE(p4_change, excluded.p4_change)",
        params![
            g.start_ms, g.end_ms, g.player, context.channel, context.branch, context.p4_change, g.slot, g.item, g.entity_id
        ],
    )?;
    Ok(())
}

/// When live recording began. Imported Game.log events don't count: they reach back further.
fn first_recorded(conn: &Connection) -> rusqlite::Result<Option<i64>> {
    conn.query_row(
        "SELECT MIN(t) FROM (SELECT MIN(start_ms) AS t FROM intervals UNION ALL SELECT MIN(start_ms) FROM samples
             UNION ALL SELECT MIN(at_ms) FROM events)",
        [],
        |r| r.get(0),
    )
}

/// The logs in an install folder that were still being written at `since` or later: the backups and the latest one.
fn logs_since(root: &Path, since: i64) -> Result<Vec<PathBuf>, String> {
    let mut paths = vec![root.join("Game.log")];
    let backups = root.join("LogBackups");
    if backups.is_dir() {
        let entries = std::fs::read_dir(&backups).map_err(|e| format!("{}: {e}", backups.display()))?;
        paths.extend(entries.filter_map(Result::ok).map(|e| e.path()));
    }
    paths.retain(|p| {
        let modified = std::fs::metadata(p).ok().filter(|m| m.is_file()).and_then(|m| m.modified().ok());
        p.extension().is_some_and(|x| x.eq_ignore_ascii_case("log"))
            && modified
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .is_some_and(|d| d.as_millis() as i64 >= since)
    });
    Ok(paths)
}

/// Adds the gear used since the database's first recording from the logs in one install folder (`...\LIVE`). Runs
/// once per folder: it is marked as done when every log was read, so one that was cut short starts over, which is
/// safe. Returns the stretches added or seen again, or `None` when there was nothing to do.
pub fn backfill(db_path: &Path, root: &Path, retention_days: u32, now_ms: i64, stop: &AtomicBool) -> Result<Option<usize>, String> {
    let sql = |e: rusqlite::Error| e.to_string();
    let conn = db::open(db_path)?;
    let job = format!("gear_backfill:{}", root.to_string_lossy().to_lowercase());
    let done: Option<i64> =
        conn.query_row("SELECT done_ms FROM jobs WHERE name = ?1", [&job], |r| r.get(0)).optional().map_err(sql)?;
    if done.is_some() {
        return Ok(None);
    }
    let mut added = 0;
    if let Some(first) = first_recorded(&conn).map_err(sql)? {
        let since = if retention_days > 0 { first.max(now_ms - i64::from(retention_days) * DAY_MS) } else { first };
        let channel = root.file_name().map(|n| n.to_string_lossy().to_ascii_uppercase());
        for path in logs_since(root, since)? {
            if stop.load(Ordering::Relaxed) {
                return Ok(None);
            }
            let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            let mut rows = read_log(&String::from_utf8_lossy(&bytes));
            rows.retain(|g| g.end_ms >= since);
            let (Some(from), Some(to)) = (rows.iter().map(|g| g.start_ms).min(), rows.iter().map(|g| g.end_ms).max()) else {
                continue;
            };
            // The log doesn't name the build's branch, but whatever was recorded at the time does.
            let build: Option<(Option<String>, Option<String>)> = conn
                .query_row(
                    "SELECT branch, p4_change FROM intervals
                     WHERE channel = ?1 AND branch IS NOT NULL AND start_ms <= ?3 AND end_ms >= ?2 ORDER BY start_ms LIMIT 1",
                    params![channel, from, to],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .map_err(sql)?;
            let (branch, p4_change) = build.unwrap_or_default();
            let context = LogContext { channel: channel.clone(), branch, p4_change, ..Default::default() };
            let tx = conn.unchecked_transaction().map_err(sql)?;
            for row in &rows {
                write(&tx, row, &context).map_err(sql)?;
            }
            tx.commit().map_err(sql)?;
            added += rows.len();
        }
    }
    conn.execute("INSERT OR REPLACE INTO jobs (name, done_ms) VALUES (?1, ?2)", params![job, now_ms]).map_err(sql)?;
    Ok(Some(added))
}

fn read_log(text: &str) -> Vec<GearRow> {
    let (mut parser, mut gear) = (LogParser::new(), GearTracker::default());
    for line in text.lines() {
        let events = parser.parse_line(line);
        if let Some((at, _)) = parse_timestamp(line) {
            gear.line(at, &events);
        }
    }
    gear.take_rows()
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ArmourEntry {
    /// The item's class name, exactly as logged: every skin is its own item.
    pub item: String,
    pub slot: String,
    pub worn_ms: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct WeaponEntry {
    pub item: String,
    pub held_ms: i64,
    /// Time in a holster, on the back or on the belt.
    pub equipped_ms: i64,
}

/// What the weapon list can be ordered by.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WeaponSort {
    #[default]
    Held,
    Equipped,
}

const OVERLAP: &str = "MIN(end_ms, ?2) - MAX(start_ms, ?1)";

/// Armour, undersuits and backpacks, longest worn first.
pub(crate) fn armour_list(conn: &Connection, q: &Query, limit: i64) -> Result<Page<ArmourEntry>, String> {
    let sql = format!(
        "SELECT item, slot, SUM({OVERLAP}) AS ms FROM gear WHERE {WORN} AND {}
         GROUP BY item, slot ORDER BY ms DESC, item",
        sample_filter(q)
    );
    paged(conn, &sql, params![q.from_ms, q.to_ms, q.channel, q.player, q.other(), q.list()], limit, |r| {
        Ok(ArmourEntry { item: r.get(0)?, slot: r.get(1)?, worn_ms: r.get(2)? })
    })
}

/// Weapons and tools, by time in hand or time equipped. Anything else held (food, boxes) is left out by only listing items that
/// were in a holster at some point, in the range or not.
pub(crate) fn weapon_list(
    conn: &Connection,
    q: &Query,
    sort: WeaponSort,
    descending: bool,
    limit: i64,
) -> Result<Page<WeaponEntry>, String> {
    let (first, second) = match sort {
        WeaponSort::Held => ("held", "equipped"),
        WeaponSort::Equipped => ("equipped", "held"),
    };
    let direction = if descending { "DESC" } else { "ASC" };
    let sql = format!(
        "SELECT item, SUM(CASE WHEN {IN_HAND} THEN {OVERLAP} ELSE 0 END) AS held,
             SUM(CASE WHEN {HOLSTERED} THEN {OVERLAP} ELSE 0 END) AS equipped
         FROM gear WHERE item IN (SELECT item FROM gear WHERE {HOLSTERED}) AND {}
         GROUP BY item ORDER BY {first} {direction}, {second} {direction}, item",
        sample_filter(q)
    );
    paged(conn, &sql, params![q.from_ms, q.to_ms, q.channel, q.player, q.other(), q.list()], limit, |r| {
        Ok(WeaponEntry { item: r.get(0)?, held_ms: r.get(1)?, equipped_ms: r.get(2)? })
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::db::tests::temp_db;

    fn attach(time: &str, item: &str, id: u32, slot: &str) -> String {
        format!("<2026-12-19T{time}.000Z> [Notice] <AttachmentReceived> Player[Pilot] Attachment[{item}_{id}, {item}, {id}] Status[persistent] Port[{slot}] Elapsed[1.0] [Team]\n")
    }

    fn mode(time: &str, rules: &str) -> String {
        format!("<2026-12-19T{time}.000Z> [Notice] <Context Establisher Done> establisher=\"CReplicationModel\" runningTime=1.0 map=\"megamap\" gamerules=\"{rules}\" sessionId=\"s\" [Team]\n")
    }

    /// The menu's default kit, ten minutes in the universe with a rifle, a pistol and a drink, then the menu again.
    pub(crate) fn session() -> String {
        [
            attach("08:00:00", "body", 1, "Body_ItemPort"),
            attach("08:00:00", "menu_helmet", 2, "Armor_Helmet"),
            mode("08:00:01", "SC_Frontend"),
            attach("09:00:00", "body", 10, "Body_ItemPort"),
            attach("09:00:00", "helmet_a", 11, "Armor_Helmet"),
            attach("09:00:00", "rifle", 12, "wep_stocked_2"),
            attach("09:00:00", "pistol", 13, "wep_sidearm"),
            attach("09:00:00", "rifle_mag", 14, "magazine_attach"),
            mode("09:00:01", "SC_Default"),
            attach("09:01:00", "rifle", 12, "weapon_attach_hand_right"),
            attach("09:03:00", "rifle", 12, "wep_stocked_2"),
            attach("09:04:00", "drink", 15, "weapon_attach_hand_right"),
            attach("09:10:00", "body", 20, "Body_ItemPort"),
            attach("09:10:00", "menu_helmet", 21, "Armor_Helmet"),
            mode("09:10:00", "SC_Frontend"),
            "<2026-12-19T10:00:00.000Z> still in the menu\n".to_string(),
        ]
        .concat()
    }

    fn total(rows: &[GearRow], item: &str, slot: &str) -> i64 {
        rows.iter().filter(|g| g.item == item && g.slot == slot).map(|g| (g.end_ms - g.start_ms) / 1000).sum()
    }

    fn everything() -> Query {
        Query::between(0, i64::MAX / 2)
    }

    #[test]
    fn times_each_slot_and_ignores_the_menu_kit() {
        let rows = read_log(&session());
        assert_eq!(total(&rows, "helmet_a", "Armor_Helmet"), 600);
        assert_eq!(total(&rows, "rifle", "weapon_attach_hand_right"), 120);
        assert_eq!(total(&rows, "rifle", "wep_stocked_2"), 480, "carried before and after it was drawn");
        assert!(rows.iter().all(|g| g.item != "menu_helmet"), "{rows:?}");
        assert!(rows.iter().all(|g| g.item != "rifle_mag" && g.item != "body"));
    }

    #[test]
    fn a_stretch_ends_when_replaced_moved_to_any_slot_stored_or_cut_off() {
        let start = [attach("09:00:00", "body", 1, "Body_ItemPort"), mode("09:00:00", "SC_Default")].concat();
        let log = [
            start,
            attach("09:00:00", "a", 2, "Armor_Helmet"),
            attach("09:01:00", "b", 3, "Armor_Helmet"),
            attach("09:03:00", "b", 3, "helmethook_attach"),
            attach("09:04:00", "legs", 4, "Armor_Legs"),
            "<2026-12-19T09:05:00.000Z> [Notice] <StoreItem> Request[1] store 'legs_4' [4] by 'Pilot' [7] To Inventory[INVALID] Class[legs] Rank[a] ItemsCount[1] [Team]\n".into(),
            attach("09:06:00", "torso", 5, "Armor_Torso"),
            attach("09:07:00", "torso", 5, "Armor_Torso"),
            "<2026-12-19T09:10:00.000Z> the last line before a crash\n".into(),
        ]
        .concat();
        let rows = read_log(&log);
        assert_eq!(total(&rows, "a", "Armor_Helmet"), 60);
        assert_eq!(total(&rows, "b", "Armor_Helmet"), 120);
        assert_eq!(total(&rows, "legs", "Armor_Legs"), 60);
        assert_eq!(total(&rows, "torso", "Armor_Torso"), 240, "being announced again changes nothing");
    }

    #[test]
    fn backfills_once_from_the_first_recording() {
        let path = temp_db("gear_backfill");
        let root = path.parent().unwrap().join("LIVE");
        std::fs::create_dir_all(root.join("LogBackups")).unwrap();
        std::fs::write(root.join("LogBackups").join("a.log"), session()).unwrap();
        // An older session, in a file that was touched later.
        std::fs::write(root.join("LogBackups").join("old.log"), session().replace("2026-12-19", "2026-11-19")).unwrap();
        let conn = db::open(&path).unwrap();
        let (first, _) = parse_timestamp("<2026-12-19T09:00:30.000Z> x").unwrap();
        conn.execute(
            "INSERT INTO intervals (kind, key, label, start_ms, end_ms, open, channel, branch) VALUES ('running', '', '', ?1, ?2, 0, 'LIVE', 'b1')",
            params![first, first + 1000],
        )
        .unwrap();

        let stopped = AtomicBool::new(true);
        assert_eq!(backfill(&path, &root, 0, 1, &stopped).unwrap(), None);
        let go = AtomicBool::new(false);
        let added = backfill(&path, &root, 0, 1, &go).unwrap();
        assert!(added.is_some_and(|n| n > 0), "one that was stopped runs again");
        assert_eq!(backfill(&path, &root, 0, 1, &go).unwrap(), None, "a finished one doesn't");
        let (n, channel, branch): (i64, String, String) = conn
            .query_row("SELECT COUNT(*), MAX(channel), MAX(branch) FROM gear WHERE item = 'helmet_a'", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .unwrap();
        assert_eq!((n, channel.as_str(), branch.as_str()), (1, "LIVE", "b1"), "nothing from before the first recording");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn lists_rank_worn_and_held_time_within_the_range() {
        let path = temp_db("gear_lists");
        let conn = db::open(&path).unwrap();
        let context = LogContext { channel: Some("LIVE".into()), ..Default::default() };
        for row in read_log(&session()) {
            write(&conn, &row, &context).unwrap();
            write(&conn, &row, &context).unwrap();
        }
        let armour = armour_list(&conn, &everything(), 10).unwrap();
        assert_eq!(armour.rows, [ArmourEntry { item: "helmet_a".into(), slot: "Armor_Helmet".into(), worn_ms: 600_000 }]);
        let weapons = weapon_list(&conn, &everything(), WeaponSort::Held, true, 10).unwrap();
        assert_eq!(
            weapons.rows,
            [
                WeaponEntry { item: "rifle".into(), held_ms: 120_000, equipped_ms: 480_000 },
                WeaponEntry { item: "pistol".into(), held_ms: 0, equipped_ms: 600_000 },
            ],
            "the drink was never holstered; the pistol was never drawn"
        );

        let first = |sort, descending| weapon_list(&conn, &everything(), sort, descending, 1).unwrap().rows[0].item.clone();
        assert_eq!(first(WeaponSort::Held, false), "pistol", "sorted before it is trimmed");
        assert_eq!(first(WeaponSort::Equipped, true), "pistol");
        assert_eq!(first(WeaponSort::Equipped, false), "rifle");

        let (from, _) = parse_timestamp("<2026-12-19T09:02:00.000Z> x").unwrap();
        let clipped = weapon_list(&conn, &Query::between(from, from + 120_000), WeaponSort::Held, true, 1).unwrap();
        assert_eq!((clipped.rows[0].held_ms, clipped.rows[0].equipped_ms, clipped.total), (60_000, 60_000, 2));
        let mut ptu = everything();
        ptu.channel = Some("PTU".into());
        assert_eq!(armour_list(&conn, &ptu, 10).unwrap().total, 0);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
