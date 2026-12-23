//! The money breakdown of the stats summary: what the aUEC changes were (payouts, purchases, RRR fees, ...) as
//! labelled by [`crate::money`] (schema v6).

use crate::query::{Page, Query, clamp_rows, class_label, err};
use rusqlite::{Connection, params};
use serde::Serialize;
use std::collections::HashMap;

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct CategoryTotal {
    /// `contract_payout`, `purchase`, `sale`, `rental`, `refinery`, `insurance_claim`, `refuel`, `rrr_fee_likely`,
    /// `other` or `unclassified` (not looked at yet).
    pub category: String,
    pub count: i64,
    pub gained: i64,
    pub spent: i64,
    /// How many of them Game.log confirmed (the rest are inferred or unexplained).
    pub confirmed: i64,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct RrrVehicle {
    pub class: String,
    pub label: String,
    pub count: i64,
    pub spent: i64,
}

/// Losses taken while seated in a ship that no shop, claim or refinery request explains: very likely repair, rearm
/// and refuel fees. Inferred, so shown apart from the confirmed categories.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Rrr {
    pub count: i64,
    pub spent: i64,
    pub vehicles: Vec<RrrVehicle>,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Payouts {
    pub count: i64,
    pub total: i64,
    pub average: i64,
    pub biggest: i64,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Transaction {
    pub at_ms: i64,
    pub delta: i64,
    pub balance: i64,
    pub category: String,
    /// `log` (confirmed by Game.log), `inferred` (the seated-in-a-ship rule) or `none`.
    pub source: String,
    pub label: Option<String>,
    pub location: Option<String>,
    pub vehicle: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Breakdown {
    /// Largest total first.
    pub categories: Vec<CategoryTotal>,
    pub rrr: Rrr,
    pub payouts: Payouts,
}

const RRR_CATEGORIES: &str = "category IN ('rrr_fee_likely', 'refuel')";

pub(crate) fn breakdown(conn: &Connection, q: &Query) -> Result<Breakdown, String> {
    let args = params![q.from_ms, q.to_ms, q.channel, q.player, q.other(), q.list()];
    let filter = format!("{} AND NOT ({})", q.money_filter(), q.wipe_jump_sql());

    let mut stmt = conn
        .prepare(&format!(
            "SELECT COALESCE(category, 'unclassified'), COUNT(*),
                    COALESCE(SUM(CASE WHEN value > 0 THEN value ELSE 0 END), 0) AS gained,
                    COALESCE(SUM(CASE WHEN value < 0 THEN -value ELSE 0 END), 0) AS spent,
                    COALESCE(SUM(source = 'log'), 0)
             FROM events WHERE kind = 'uec' AND {filter} GROUP BY 1 ORDER BY gained + spent DESC, 1"
        ))
        .map_err(err)?;
    let categories = stmt
        .query_map(args, |r| {
            Ok(CategoryTotal { category: r.get(0)?, count: r.get(1)?, gained: r.get(2)?, spent: r.get(3)?, confirmed: r.get(4)? })
        })
        .map_err(err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(err)?;

    let mut rrr = Rrr {
        count: categories.iter().filter(|c| c.category == "rrr_fee_likely" || c.category == "refuel").map(|c| c.count).sum(),
        spent: categories.iter().filter(|c| c.category == "rrr_fee_likely" || c.category == "refuel").map(|c| c.spent).sum(),
        vehicles: Vec::new(),
    };
    let mut stmt = conn
        .prepare(&format!(
            "SELECT vehicle, COUNT(*), COALESCE(SUM(-value), 0) FROM events
             WHERE kind = 'uec' AND {RRR_CATEGORIES} AND vehicle IS NOT NULL AND vehicle <> '' AND {filter} GROUP BY vehicle"
        ))
        .map_err(err)?;
    let rows = stmt
        .query_map(args, |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)))
        .map_err(err)?;
    let mut by_class: HashMap<String, RrrVehicle> = HashMap::new();
    for row in rows {
        let (vehicle, count, spent) = row.map_err(err)?;
        let (class, label) = class_label(&vehicle);
        let entry = by_class.entry(class.clone()).or_insert(RrrVehicle { class, label, count: 0, spent: 0 });
        entry.count += count;
        entry.spent += spent;
    }
    rrr.vehicles = by_class.into_values().collect();
    rrr.vehicles.sort_by(|a, b| b.spent.cmp(&a.spent).then_with(|| a.class.cmp(&b.class)));

    let payouts = conn
        .query_row(
            &format!(
                "SELECT COUNT(*), COALESCE(SUM(value), 0), COALESCE(MAX(value), 0) FROM events
                 WHERE kind = 'uec' AND category = 'contract_payout' AND {filter}"
            ),
            args,
            |r| {
                let (count, total, biggest): (i64, i64, i64) = (r.get(0)?, r.get(1)?, r.get(2)?);
                Ok(Payouts { count, total, average: if count > 0 { total / count } else { 0 }, biggest })
            },
        )
        .map_err(err)?;

    Ok(Breakdown { categories, rrr, payouts })
}

/// The newest `limit` aUEC changes under the same filters as [`breakdown`], and how many there are in all.
pub(crate) fn transactions(conn: &Connection, q: &Query, limit: i64) -> Result<Page<Transaction>, String> {
    let args = params![q.from_ms, q.to_ms, q.channel, q.player, q.other(), q.list()];
    let filter = format!("{} AND NOT ({})", q.money_filter(), q.wipe_jump_sql());
    let total = conn
        .query_row(&format!("SELECT COUNT(*) FROM events WHERE kind = 'uec' AND {filter}"), args, |r| r.get(0))
        .map_err(err)?;
    let limit = clamp_rows(limit);
    let mut stmt = conn
        .prepare(&format!(
            "SELECT at_ms, COALESCE(value, 0), COALESCE(detail, ''), COALESCE(category, 'unclassified'),
                    COALESCE(source, 'none'), label, location, vehicle
             FROM events WHERE kind = 'uec' AND {filter} ORDER BY at_ms DESC, id DESC LIMIT {limit}"
        ))
        .map_err(err)?;
    let rows = stmt
        .query_map(args, |r| {
            Ok(Transaction {
                at_ms: r.get(0)?,
                delta: r.get(1)?,
                balance: r.get::<_, String>(2)?.parse().unwrap_or(0),
                category: r.get(3)?,
                source: r.get(4)?,
                label: r.get(5)?,
                location: r.get(6)?,
                vehicle: r.get::<_, Option<String>>(7)?.filter(|v| !v.is_empty()),
            })
        })
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)?;
    Ok(Page { rows, total })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{self, tests::temp_db};

    #[test]
    fn totals_by_category_rrr_by_ship_and_payouts() {
        let path = temp_db("money_query");
        let conn = db::open(&path).unwrap();
        for (at, value, vehicle, category, source, label) in [
            (1_000_i64, 9_250_i64, None, "contract_payout", "log", Some("Missing: A")),
            (2_000, 37_000, None, "contract_payout", "log", Some("Big one")),
            (3_000, -19_476, Some("ORIG_m80_1"), "rrr_fee_likely", "inferred", None),
            (4_000, -2_500, Some("ORIG_m80_2"), "rrr_fee_likely", "inferred", None),
            (5_000, -900, Some("DRAK_Cutlass_3"), "refuel", "inferred", Some("Refuel request")),
            (6_000, -64_753, None, "purchase", "log", Some("mag @ shop")),
            (7_000, -50, None, "other", "none", None),
        ] {
            conn.execute(
                "INSERT INTO events (kind, at_ms, value, detail, vehicle, category, source, label)
                 VALUES ('uec', ?1, ?2, '100', ?3, ?4, ?5, ?6)",
                params![at, value, vehicle, category, source, label],
            )
            .unwrap();
        }
        let mut query = Query::default();
        query.to_ms = 10_000;
        let b = breakdown(&conn, &query).unwrap();
        assert_eq!(b.categories[0].category, "purchase", "largest first");
        let payout = b.categories.iter().find(|c| c.category == "contract_payout").unwrap();
        assert_eq!((payout.count, payout.gained, payout.confirmed), (2, 46_250, 2));
        assert_eq!((b.payouts.count, b.payouts.total, b.payouts.average, b.payouts.biggest), (2, 46_250, 23_125, 37_000));
        assert_eq!((b.rrr.count, b.rrr.spent), (3, 22_876));
        assert_eq!(b.rrr.vehicles.len(), 2, "the M80s are one class");
        assert_eq!((b.rrr.vehicles[0].spent, b.rrr.vehicles[0].count), (21_976, 2));
        let page = transactions(&conn, &query, 3).unwrap();
        assert_eq!((page.rows.len(), page.total), (3, 7), "trimmed to the limit, total is everything");
        assert_eq!(page.rows[0].at_ms, 7_000, "newest first");
        assert_eq!(page.rows[0].source, "none");
        assert_eq!(transactions(&conn, &query, 100).unwrap().rows.len(), 7);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
