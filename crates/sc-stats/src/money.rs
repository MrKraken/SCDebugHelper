//! Explains aUEC balance changes. The telemetry gives each change's amount and whether the player was seated; Game.log
//! gives the cause for many of them. Each `uec` event is labelled with the strongest evidence found:
//!
//! 1. a contract payout (a completed mission ended just before a gain),
//! 2. a shop purchase, sale, rental, refinery request or insurance claim whose logged price matches the change,
//! 3. otherwise, a loss while seated in a ship is very likely a repair, rearm or refuel fee (`rrr_fee_likely`),
//! 4. otherwise `other`.
//!
//! Log evidence always wins over the seated rule. Rows are written with a `source` (`log`, `inferred` or `none`);
//! only `log` rows are final, so late evidence upgrades the rest for a while.

use rusqlite::{Connection, params};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

pub mod category {
    pub const CONTRACT_PAYOUT: &str = "contract_payout";
    pub const PURCHASE: &str = "purchase";
    pub const SALE: &str = "sale";
    pub const RENTAL: &str = "rental";
    pub const REFINERY: &str = "refinery";
    pub const INSURANCE_CLAIM: &str = "insurance_claim";
    pub const REFUEL: &str = "refuel";
    pub const RRR_FEE_LIKELY: &str = "rrr_fee_likely";
    pub const OTHER: &str = "other";
}

/// A payout is seen this long before, or after, the log's mission end.
const PAYOUT_BEFORE_MS: i64 = 2_000;
const PAYOUT_AFTER_MS: i64 = 10_000;
/// A request is logged this long before the balance changes (or just after it, from clock skew).
const REQUEST_BEFORE_MS: i64 = 2_000;
const REQUEST_AFTER_MS: i64 = 15_000;
/// A refuel notice explains a seated loss within this long after it.
const REFUEL_WINDOW_MS: i64 = 90_000;
/// Rows that are not final are looked at again for this long, so late evidence can still upgrade them.
const RECLASSIFY_MS: i64 = 10 * 60_000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Payout,
    Buy,
    Rental,
    Sell,
    Refinery,
    Claim,
    Refuel,
}

struct Evidence {
    /// Identifies the evidence so one piece explains one change: the mission id for payouts, `log:<id>` otherwise.
    key: String,
    kind: Kind,
    at_ms: i64,
    price: Option<i64>,
    item: Option<String>,
    shop: Option<String>,
    label: Option<String>,
}

struct Change {
    id: i64,
    at_ms: i64,
    delta: i64,
    seated: bool,
    category: Option<String>,
    source: Option<String>,
    label: Option<String>,
    ref_id: Option<String>,
}

struct Verdict {
    category: &'static str,
    source: &'static str,
    label: Option<String>,
    ref_id: Option<String>,
}

fn evidence(conn: &Connection, from_ms: i64, to_ms: i64) -> rusqlite::Result<Vec<Evidence>> {
    let mut out = Vec::new();

    // Titles of accepted contracts, by mission.
    let mut titles: HashMap<String, String> = HashMap::new();
    let mut stmt = conn.prepare("SELECT ref_id, subject FROM log_events WHERE kind = 'contract_accepted' AND ref_id IS NOT NULL")?;
    for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?)))? {
        let (id, title) = row?;
        if let Some(title) = title {
            titles.entry(id).or_insert(title);
        }
    }

    let mut stmt = conn.prepare(
        "SELECT id, kind, at_ms, subject, item, ref_id, state, detail FROM log_events
         WHERE at_ms >= ?1 AND at_ms <= ?2 AND kind IN
             ('mission_end', 'mission_result', 'shop_buy', 'shop_rental', 'shop_sell', 'commodity_sell',
              'shop_refinery', 'claim_request', 'refuel_request')
         ORDER BY at_ms, id",
    )?;
    type Row = (i64, String, i64, Option<String>, Option<String>, Option<String>, Option<String>, Option<String>);
    let rows = stmt
        .query_map(params![from_ms, to_ms], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?))
        })?
        .collect::<rusqlite::Result<Vec<Row>>>()?;
    let mut ended: HashSet<String> = HashSet::new();
    for (id, kind, at_ms, subject, item, ref_id, state, detail) in rows {
        let json: Value = detail.as_deref().and_then(|d| serde_json::from_str(d).ok()).unwrap_or(Value::Null);
        let price = json["price"].as_f64().map(|p| p.round() as i64);
        let key = format!("log:{id}");
        let (kind, key, label) = match kind.as_str() {
            "mission_end" | "mission_result" => {
                let completed = matches!(state.as_deref(), Some("completed" | "complete"));
                let Some(mission) = ref_id.filter(|_| completed) else { continue };
                if !ended.insert(mission.clone()) {
                    continue;
                }
                let title = titles.get(&mission).cloned();
                (Kind::Payout, mission, title)
            }
            "shop_buy" => (Kind::Buy, key, None),
            "shop_rental" => (Kind::Rental, key, None),
            "shop_sell" | "commodity_sell" => (Kind::Sell, key, None),
            "shop_refinery" => (Kind::Refinery, key, None),
            "claim_request" => {
                let label = if json["expedited"].as_bool() == Some(true) { "Expedited claim" } else { "Claim" };
                (Kind::Claim, key, Some(label.to_string()))
            }
            "refuel_request" => (Kind::Refuel, key, Some("Refuel request".to_string())),
            _ => continue,
        };
        out.push(Evidence { key, kind, at_ms, price, item, shop: subject, label });
    }
    Ok(out)
}

/// `item xN @ shop` for one or more requests.
fn describe(items: &[&Evidence]) -> Option<String> {
    let shop = items.iter().find_map(|e| e.shop.clone());
    let names: Vec<&str> = items.iter().filter_map(|e| e.item.as_deref()).collect();
    match (names.is_empty(), shop) {
        (true, None) => None,
        (true, Some(shop)) => Some(shop),
        (false, None) => Some(names.join(", ")),
        (false, Some(shop)) => Some(format!("{} @ {}", names.join(", "), shop)),
    }
}

/// A single request, or a run of consecutive requests, whose prices add up to `amount`.
fn matching_run(list: &[&Evidence], amount: i64) -> Option<Vec<usize>> {
    let close = |sum: i64| (sum - amount).abs() <= 1;
    if let Some(i) = list.iter().position(|e| e.price.is_some_and(close)) {
        return Some(vec![i]);
    }
    for start in 0..list.len() {
        let mut sum = 0;
        for end in start..list.len() {
            sum += list[end].price.unwrap_or(0);
            if end > start && close(sum) {
                return Some((start..=end).collect());
            }
            if sum > amount + 1 {
                break;
            }
        }
    }
    None
}

fn classify(change: &Change, pool: &[Evidence], used: &mut HashSet<String>) -> Verdict {
    let d = |e: &Evidence| change.at_ms - e.at_ms;
    let open = |e: &&Evidence, used: &HashSet<String>| !used.contains(&e.key);
    let in_request_window = |e: &Evidence| (-REQUEST_BEFORE_MS..=REQUEST_AFTER_MS).contains(&d(e));
    let amount = change.delta.abs();

    // Requests with a price: the total must equal the change.
    let priced = |kinds: &[Kind], used: &HashSet<String>| -> Option<Vec<usize>> {
        let list: Vec<(usize, &Evidence)> = pool
            .iter()
            .enumerate()
            .filter(|(_, e)| kinds.contains(&e.kind) && e.price.unwrap_or(0) > 0 && in_request_window(e) && open(&e, used))
            .collect();
        let refs: Vec<&Evidence> = list.iter().map(|(_, e)| *e).collect();
        matching_run(&refs, amount).map(|run| run.into_iter().map(|i| list[i].0).collect())
    };

    if change.delta > 0 {
        if let Some(run) = priced(&[Kind::Sell], used) {
            let items: Vec<&Evidence> = run.iter().map(|&i| &pool[i]).collect();
            let refs = items.iter().map(|e| e.key.clone()).collect::<Vec<_>>();
            used.extend(refs.iter().cloned());
            return Verdict { category: category::SALE, source: "log", label: describe(&items), ref_id: Some(refs.join(",")) };
        }
        let payout = pool
            .iter()
            .filter(|e| e.kind == Kind::Payout && open(e, used) && (-PAYOUT_BEFORE_MS..=PAYOUT_AFTER_MS).contains(&d(e)))
            .min_by_key(|e| d(e).abs());
        if let Some(e) = payout {
            used.insert(e.key.clone());
            return Verdict {
                category: category::CONTRACT_PAYOUT,
                source: "log",
                label: e.label.clone(),
                ref_id: Some(e.key.clone()),
            };
        }
        return Verdict { category: category::OTHER, source: "none", label: None, ref_id: None };
    }

    if let Some(run) = priced(&[Kind::Buy, Kind::Rental], used) {
        let items: Vec<&Evidence> = run.iter().map(|&i| &pool[i]).collect();
        let keys = items.iter().map(|e| e.key.clone()).collect::<Vec<_>>();
        used.extend(keys.iter().cloned());
        let category = if items.iter().all(|e| e.kind == Kind::Rental) { category::RENTAL } else { category::PURCHASE };
        return Verdict { category, source: "log", label: describe(&items), ref_id: Some(keys.join(",")) };
    }
    // Requests without a price: they explain the change only by timing.
    for (kind, category) in [(Kind::Refinery, category::REFINERY), (Kind::Claim, category::INSURANCE_CLAIM)] {
        let hit = pool.iter().filter(|e| e.kind == kind && open(e, used) && in_request_window(e)).min_by_key(|e| d(e).abs());
        if let Some(e) = hit {
            used.insert(e.key.clone());
            let label = e.label.clone().or_else(|| describe(&[e]));
            return Verdict { category, source: "log", label, ref_id: Some(e.key.clone()) };
        }
    }
    if change.seated {
        let refuel = pool
            .iter()
            .filter(|e| e.kind == Kind::Refuel && open(e, used) && (-5_000..=REFUEL_WINDOW_MS).contains(&d(e)))
            .min_by_key(|e| d(e).abs());
        if let Some(e) = refuel {
            used.insert(e.key.clone());
            return Verdict { category: category::REFUEL, source: "inferred", label: e.label.clone(), ref_id: Some(e.key.clone()) };
        }
        return Verdict { category: category::RRR_FEE_LIKELY, source: "inferred", label: None, ref_id: None };
    }
    Verdict { category: category::OTHER, source: "none", label: None, ref_id: None }
}

/// Labels the aUEC changes that are not final yet. Idempotent. Returns the number of rows changed.
pub fn classify_money_events(conn: &Connection, now_ms: i64) -> rusqlite::Result<usize> {
    let mut stmt = conn.prepare(
        "SELECT id, at_ms, COALESCE(value, 0), vehicle IS NOT NULL AND vehicle <> '', category, source, label, ref_id
         FROM events WHERE kind = 'uec' AND (category IS NULL OR (source IS NOT 'log' AND at_ms >= ?1)) ORDER BY at_ms, id",
    )?;
    let changes = stmt
        .query_map([now_ms - RECLASSIFY_MS], |r| {
            Ok(Change {
                id: r.get(0)?,
                at_ms: r.get(1)?,
                delta: r.get(2)?,
                seated: r.get(3)?,
                category: r.get(4)?,
                source: r.get(5)?,
                label: r.get(6)?,
                ref_id: r.get(7)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let (Some(first), Some(last)) = (changes.first(), changes.last()) else { return Ok(0) };
    let pool = evidence(conn, first.at_ms - REFUEL_WINDOW_MS - 60_000, last.at_ms + PAYOUT_BEFORE_MS + 60_000)?;

    // Evidence already explaining a final row is spoken for.
    let mut used: HashSet<String> = HashSet::new();
    let mut spoken = conn.prepare("SELECT ref_id FROM events WHERE kind = 'uec' AND source = 'log' AND ref_id IS NOT NULL")?;
    for row in spoken.query_map([], |r| r.get::<_, String>(0))? {
        used.extend(row?.split(',').map(str::to_string));
    }

    let mut changed = 0;
    for change in &changes {
        let v = classify(change, &pool, &mut used);
        let same = change.category.as_deref() == Some(v.category)
            && change.source.as_deref() == Some(v.source)
            && change.label == v.label
            && change.ref_id == v.ref_id;
        if !same {
            conn.execute(
                "UPDATE events SET category = ?2, source = ?3, label = ?4, ref_id = ?5 WHERE id = ?1",
                params![change.id, v.category, v.source, v.label, v.ref_id],
            )?;
            changed += 1;
        }
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{self, tests::temp_db};
    use crate::tracker::LogContext;
    use sc_gamelog::LogEvent;

    const T: i64 = 1_800_000_000_000;

    struct World {
        conn: Connection,
        path: std::path::PathBuf,
        hash: i64,
    }

    impl World {
        fn new(name: &str) -> World {
            let path = temp_db(name);
            World { conn: db::open(&path).unwrap(), path, hash: 0 }
        }

        fn log(&mut self, kind: &'static str, at: i64, ref_id: Option<&str>, subject: Option<&str>, item: Option<&str>, state: Option<&str>, detail: Option<&str>) {
            self.hash += 1;
            let e = LogEvent {
                at_ms: at,
                kind,
                subject: subject.map(str::to_string),
                item: item.map(str::to_string),
                state: state.map(str::to_string),
                ref_id: ref_id.map(str::to_string),
                detail: detail.map(str::to_string),
                line_hash: self.hash,
                ..Default::default()
            };
            db::record_log_event(&self.conn, &e, &LogContext::default()).unwrap();
        }

        fn buy(&mut self, at: i64, shop: &str, item: &str, price: i64) {
            self.log("shop_buy", at, Some("1"), Some(shop), Some(item), None, Some(&format!("{{\"price\":{price}.0,\"quantity\":1.0}}")));
        }

        fn change(&self, at: i64, delta: i64, vehicle: Option<&str>) -> i64 {
            self.conn
                .execute("INSERT INTO events (kind, at_ms, value, detail, vehicle) VALUES ('uec', ?1, ?2, '0', ?3)", params![at, delta, vehicle])
                .unwrap();
            self.conn.last_insert_rowid()
        }

        fn run(&self) -> usize {
            classify_money_events(&self.conn, T + 60_000).unwrap()
        }

        fn row(&self, id: i64) -> (String, String, Option<String>) {
            self.conn
                .query_row("SELECT category, source, label FROM events WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                .unwrap()
        }

        fn done(self) {
            let _ = std::fs::remove_dir_all(self.path.parent().unwrap());
        }
    }

    #[test]
    fn a_payout_follows_a_completed_mission_and_names_the_contract() {
        let mut w = World::new("money_payout");
        w.log("contract_accepted", T - 600_000, Some("m1"), Some("Missing: Qadir Brandis"), None, None, None);
        w.log("mission_end", T - 600, Some("m1"), None, None, Some("completed"), None);
        w.log("mission_result", T - 600, Some("m1"), None, None, Some("complete"), None);
        let payout = w.change(T, 9_250, None);
        let again = w.change(T + 1_000, 500, None);
        assert_eq!(w.run(), 2);
        assert_eq!(w.row(payout), ("contract_payout".into(), "log".into(), Some("Missing: Qadir Brandis".into())));
        assert_eq!(w.row(again).0, "other", "one mission explains one payout");
        assert_eq!(w.run(), 0, "idempotent");
        w.done();
    }

    #[test]
    fn purchases_match_the_logged_price_even_when_seated() {
        let mut w = World::new("money_purchase");
        w.buy(T - 300, "SCShop_ShipWeapons_UtilStation", "BEHR_LaserCannon_S5", 1_521_720);
        let bought = w.change(T, -1_521_720, Some("Origin M80"));
        let unexplained = w.change(T + 30_000, -19_476, Some("Origin M80"));
        let on_foot = w.change(T + 40_000, -300, None);
        w.run();
        assert_eq!(w.row(bought), ("purchase".into(), "log".into(), Some("BEHR_LaserCannon_S5 @ SCShop_ShipWeapons_UtilStation".into())));
        assert_eq!(w.row(unexplained), ("rrr_fee_likely".into(), "inferred".into(), None));
        assert_eq!(w.row(on_foot), ("other".into(), "none".into(), None));
        w.done();
    }

    #[test]
    fn a_checkout_of_several_items_adds_up() {
        let mut w = World::new("money_sum");
        w.buy(T - 400, "SCShop_Food", "Drink", 6);
        w.buy(T - 380, "SCShop_Food", "Snack", 48);
        let c = w.change(T, -54, None);
        w.run();
        assert_eq!(w.row(c), ("purchase".into(), "log".into(), Some("Drink, Snack @ SCShop_Food".into())));
        w.done();
    }

    #[test]
    fn late_evidence_upgrades_an_inferred_loss_and_log_rows_are_final() {
        let mut w = World::new("money_late");
        let c = w.change(T, -2_000, Some("Aurora"));
        w.run();
        assert_eq!(w.row(c).0, "rrr_fee_likely");
        w.buy(T - 200, "SCShop_Ships", "Paint", 2_000);
        w.run();
        assert_eq!(w.row(c).0, "purchase");
        w.conn.execute("DELETE FROM log_events", []).unwrap();
        assert_eq!(w.run(), 0, "a log-backed row is not reconsidered");
        assert_eq!(w.row(c).0, "purchase");
        w.done();
    }

    #[test]
    fn claims_refineries_and_sales_are_recognised() {
        let mut w = World::new("money_misc");
        w.log("claim_request", T - 500, Some("c1"), Some("urn:x"), None, None, Some("{\"expedited\":true}"));
        w.log("shop_refinery", T + 20_000 - 400, Some("9"), Some("SCShop_RefineryAdmin_ORE"), None, None, Some("{\"price\":null,\"quantity\":null}"));
        w.log("commodity_sell", T + 40_000 - 300, Some("8"), Some("SCShop_Admin"), Some("res"), None, Some("{\"price\":30000.0,\"quantity\":1.0}"));
        let claim = w.change(T, -4_000, None);
        let refinery = w.change(T + 20_000, -1_200, None);
        let sale = w.change(T + 40_000, 30_000, None);
        w.run();
        assert_eq!(w.row(claim), ("insurance_claim".into(), "log".into(), Some("Expedited claim".into())));
        assert_eq!(w.row(refinery).0, "refinery");
        assert_eq!(w.row(sale).0, "sale");
        w.done();
    }

    #[test]
    fn a_refuel_notice_names_the_first_seated_loss_after_it() {
        let mut w = World::new("money_refuel");
        w.log("refuel_request", T - 30_000, None, None, None, Some("accepted"), None);
        let first = w.change(T, -800, Some("Cutlass"));
        let second = w.change(T + 1_000, -1_500, Some("Cutlass"));
        w.run();
        assert_eq!(w.row(first), ("refuel".into(), "inferred".into(), Some("Refuel request".into())));
        assert_eq!(w.row(second).0, "rrr_fee_likely", "one notice explains one loss");
        w.done();
    }
}
