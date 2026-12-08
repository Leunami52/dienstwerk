//! Aggregations for the overview page.

use std::collections::BTreeMap;

use rusqlite::{Connection, Row, params};

use super::Result;
use super::rules::LIMITED_PAYMENT_SQL;
use crate::types::{Cents, Date};

const SUMS: &str = "COUNT(*) AS count, COALESCE(SUM(fee_cents), 0) AS total, \
    COALESCE(SUM(CASE WHEN status IN ('open', 'draft') THEN fee_cents END), 0) AS open, \
    COALESCE(SUM(CASE WHEN status = 'requested' THEN fee_cents END), 0) AS requested, \
    COALESCE(SUM(CASE WHEN status = 'paid' THEN fee_cents END), 0) AS paid, \
    COALESCE(SUM(CASE WHEN status = 'settled' THEN 1 END), 0) AS unpaid_count, \
    COALESCE(SUM(CASE WHEN settlement = 'cash' THEN fee_cents END), 0) AS cash, \
    COALESCE(SUM(CASE WHEN settlement = 'form' THEN fee_cents END), 0) AS form_total";

/// Counts and sums over a set of services.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sums {
    pub count: i64,
    pub total: Cents,
    /// Not yet requested (open or on a draft).
    pub open: Cents,
    pub requested: Cents,
    pub paid: Cents,
    /// Services with fee 0.
    pub unpaid_count: i64,
    pub cash: Cents,
    pub form_total: Cents,
}

impl Sums {
    fn from_row(r: &Row<'_>) -> rusqlite::Result<Sums> {
        Ok(Sums {
            count: r.get("count")?,
            total: r.get("total")?,
            open: r.get("open")?,
            requested: r.get("requested")?,
            paid: r.get("paid")?,
            unpaid_count: r.get("unpaid_count")?,
            cash: r.get("cash")?,
            form_total: r.get("form_total")?,
        })
    }
}

fn year_filter(year: Option<i16>) -> (String, Option<String>) {
    match year {
        Some(y) => ("WHERE substr(date, 1, 4) = ?1".into(), Some(format!("{y:04}"))),
        None => ("WHERE ?1 IS NULL".into(), None),
    }
}

/// Years with services, newest first.
pub fn years(conn: &Connection) -> Result<Vec<String>> {
    let mut stmt = conn.prepare("SELECT DISTINCT substr(date, 1, 4) FROM v_service ORDER BY 1 DESC")?;
    let years = stmt.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    Ok(years)
}

pub fn totals(conn: &Connection, year: Option<i16>) -> Result<Sums> {
    let (filter, param) = year_filter(year);
    Ok(conn.query_row(
        &format!("SELECT {SUMS} FROM v_service {filter}"),
        [param],
        Sums::from_row,
    )?)
}

/// What of the totals is in advance.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ahead {
    /// Services not held yet.
    pub count: i64,
    /// Requested for services not held yet.
    pub requested: Cents,
    /// Recorded as paid although the service or the payment is still to come.
    pub paid: Cents,
}

pub fn ahead(conn: &Connection, year: Option<i16>, today: Date) -> Result<Ahead> {
    let (filter, param) = year_filter(year);
    Ok(conn.query_row(
        &format!(
            "SELECT COALESCE(SUM(date > ?2), 0), \
               COALESCE(SUM(CASE WHEN status = 'requested' AND date > ?2 THEN fee_cents END), 0), \
               COALESCE(SUM(CASE WHEN status = 'paid' AND (date > ?2 OR paid_on > ?2) THEN fee_cents END), 0) \
             FROM v_service {filter}"
        ),
        params![param, today],
        |r| {
            Ok(Ahead {
                count: r.get(0)?,
                requested: r.get(1)?,
                paid: r.get(2)?,
            })
        },
    )?)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YearRow {
    pub year: String,
    pub sums: Sums,
    pub received: Cents,
}

pub fn per_year(conn: &Connection) -> Result<Vec<YearRow>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT substr(received_on, 1, 4), SUM(amount_cents) FROM payment pm \
         WHERE deleted_at IS NULL AND received_on IS NOT NULL AND {LIMITED_PAYMENT_SQL} GROUP BY 1"
    ))?;
    let received: BTreeMap<String, Cents> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut stmt = conn.prepare(&format!(
        "SELECT substr(date, 1, 4) AS year, {SUMS} FROM v_service GROUP BY 1 ORDER BY 1 DESC"
    ))?;
    let rows = stmt
        .query_map([], |r| {
            let year: String = r.get("year")?;
            Ok(YearRow {
                received: received.get(&year).copied().unwrap_or_default(),
                year,
                sums: Sums::from_row(r)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VenueRow {
    pub venue_id: String,
    pub venue_name: String,
    pub sums: Sums,
    pub last_date: Option<Date>,
}

pub fn per_venue(conn: &Connection, year: Option<i16>) -> Result<Vec<VenueRow>> {
    let (filter, param) = year_filter(year);
    let mut stmt = conn.prepare(&format!(
        "SELECT venue_id, venue_name, {SUMS}, MAX(date) AS last_date FROM v_service {filter} \
         GROUP BY venue_id ORDER BY count DESC, venue_name"
    ))?;
    let rows = stmt
        .query_map([param], |r| {
            Ok(VenueRow {
                venue_id: r.get(0)?,
                venue_name: r.get(1)?,
                sums: Sums::from_row(r)?,
                last_date: r.get("last_date")?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PayerRow {
    pub payer_id: String,
    pub payer_short: String,
    pub payer_name: String,
    pub sums: Sums,
}

pub fn per_payer(conn: &Connection, year: Option<i16>) -> Result<Vec<PayerRow>> {
    let (filter, param) = year_filter(year);
    let mut stmt = conn.prepare(&format!(
        "SELECT payer_id, payer_short, payer_name, {SUMS} FROM v_service {filter} \
         GROUP BY payer_id ORDER BY total DESC, payer_short"
    ))?;
    let rows = stmt
        .query_map([param], |r| {
            Ok(PayerRow {
                payer_id: r.get(0)?,
                payer_short: r.get(1)?,
                payer_name: r.get(2)?,
                sums: Sums::from_row(r)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// Twelve entries (January … December), empty months included.
pub fn per_month(conn: &Connection, year: i16) -> Result<Vec<(u8, Sums)>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT CAST(substr(date, 6, 2) AS INTEGER) AS month, {SUMS} FROM v_service WHERE substr(date, 1, 4) = ?1 GROUP BY 1"
    ))?;
    let found: BTreeMap<u8, Sums> = stmt
        .query_map([format!("{year:04}")], |r| Ok((r.get(0)?, Sums::from_row(r)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok((1..=12)
        .map(|m| (m, found.get(&m).cloned().unwrap_or_default()))
        .collect())
}
