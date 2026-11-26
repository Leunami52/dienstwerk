//! Legal limits and consistency checks (port of `domain/rules.py`): the daily limit with its advice (move a
//! night service to the previous day, or accept a reduced fee), the yearly limit, per payer or in total.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use rusqlite::{Connection, OptionalExtension, params};

use super::{Result, settings};
use crate::types::{Cents, Date, ServiceStatus, Settlement, TimeOfDay};

/// Payments that count towards the yearly limit: all except those covering only cash-settled services.
pub const LIMITED_PAYMENT_SQL: &str = "(EXISTS (SELECT 1 FROM service s WHERE s.payment_id = pm.id AND s.deleted_at IS NULL AND s.settlement = 'form') \
     OR NOT EXISTS (SELECT 1 FROM service s WHERE s.payment_id = pm.id AND s.deleted_at IS NULL))";

pub const WEEKDAYS: [&str; 7] = [
    "Montag",
    "Dienstag",
    "Mittwoch",
    "Donnerstag",
    "Freitag",
    "Samstag",
    "Sonntag",
];
const NIGHT_WORDS: [&str; 3] = ["nacht", "vigil", "mette"];

pub fn settlement_label(s: Settlement) -> &'static str {
    match s {
        Settlement::Form => "über Formular",
        Settlement::Cash => "bar, ohne Formular",
    }
}

pub fn weekday_name(date: Date) -> &'static str {
    WEEKDAYS[date.weekday_index()]
}

/// `Sonntag, 20.04.2025`.
pub fn day_label(date: Date) -> String {
    format!("{}, {}", weekday_name(date), date.german())
}

// ---------------------------------------------------------------- daily limit

/// The key of a service that isn't saved yet.
pub const PENDING: &str = "pending";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DayService {
    /// Service id, or [`PENDING`] for a service not saved yet.
    pub key: String,
    pub number: Option<i64>,
    pub start_time: Option<TimeOfDay>,
    pub venue: String,
    pub note: Option<String>,
    pub fee: Cents,
    pub status: ServiceStatus,
    pub settlement: Settlement,
    pub payer_id: Option<String>,
}

impl DayService {
    /// A service about to be saved.
    pub fn pending(start_time: Option<TimeOfDay>, venue: &str, note: Option<&str>, fee: Cents) -> DayService {
        DayService {
            key: PENDING.to_owned(),
            number: None,
            start_time,
            venue: venue.to_owned(),
            note: note.map(str::to_owned),
            fee,
            status: ServiceStatus::Open,
            settlement: Settlement::Form,
            payer_id: None,
        }
    }

    pub fn label(&self) -> String {
        let mut text = self.note.clone().unwrap_or_else(|| self.venue.clone());
        if let Some(t) = self.start_time {
            text.push_str(", ");
            text.push_str(&t.text());
        }
        text
    }

    /// Only services not yet requested/paid may change their date.
    pub fn movable(&self) -> bool {
        self.status == ServiceStatus::Open && self.fee > Cents::ZERO
    }

    /// Osternacht, Christmette, vigils, very early services – the natural candidates for the previous day.
    pub fn is_night_service(&self) -> bool {
        let note = self.note.as_deref().unwrap_or("").to_lowercase();
        NIGHT_WORDS.iter().any(|w| note.contains(w)) || self.start_time.is_some_and(|t| t.text().as_str() < "07:00")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DayLimitAdvice {
    pub date: Date,
    pub limit: Cents,
    pub services: Vec<DayService>,
    pub previous_total: Cents,
    pub recommended: Option<DayService>,
    /// Services that can move to the previous day (the recommended one first).
    pub options: Vec<DayService>,
    /// Set when limits apply per payer.
    pub payer_id: Option<String>,
    pub payer: Option<String>,
}

impl DayLimitAdvice {
    pub fn total(&self) -> Cents {
        Cents(self.services.iter().map(|s| s.fee.0).sum())
    }

    pub fn shortfall(&self) -> Cents {
        Cents(self.total().0 - self.limit.0)
    }

    pub fn previous_date(&self) -> Option<Date> {
        self.date.add_days(-1)
    }

    /// Fee that service `key` gets if it stays on this day (the day is capped at the limit).
    pub fn reduced_fee(&self, key: &str) -> Cents {
        let own = self.services.iter().find(|s| s.key == key).map_or(0, |s| s.fee.0);
        Cents((self.limit.0 - (self.total().0 - own)).max(0))
    }

    /// The German explanation shown to the user.
    pub fn text(&self) -> String {
        let who = self.payer.as_ref().map(|p| format!(" ({p})")).unwrap_or_default();
        let per = if self.payer.is_some() {
            "pro Tag und Zahler"
        } else {
            "pro Tag"
        };
        let mut text = format!(
            "{}{who}: zusammen {} – {per} sind höchstens {} erlaubt.",
            day_label(self.date),
            self.total(),
            self.limit
        );
        if let Some(r) = &self.recommended {
            let number = r.number.map(|n| format!(" (Nr. {n})")).unwrap_or_default();
            let previous = self.previous_date().map(day_label).unwrap_or_default();
            let _ = write!(
                text,
                " Vorschlag: „{}“{number} auf den Vortag ({previous}) verschieben. Sonst gibt es für diesen Tag nur {} ({} weniger).",
                r.label(),
                self.limit,
                self.shortfall()
            );
        } else {
            let _ = write!(
                text,
                " Für diesen Tag gibt es nur {} ({} weniger).",
                self.limit,
                self.shortfall()
            );
        }
        text
    }
}

/// Whether the daily/yearly limits apply per payer (default) or to all payers together.
pub fn limit_per_payer(conn: &Connection) -> Result<bool> {
    Ok(settings::get_str(conn, "limit_scope")? != "total")
}

/// `None` if the day is within the limit; otherwise what can be done about it.
///
/// `pending` is a service about to be saved; `exclude_id` the stored version of a service being edited. Only
/// services settled through the form count – cash paid without the form has no limit. With per-payer limits
/// only services of the same payer count (payer from `pending` or `payer_id`).
pub fn day_limit_advice(
    conn: &Connection,
    date: Date,
    pending: Option<&DayService>,
    exclude_id: Option<&str>,
    payer_id: Option<&str>,
) -> Result<Option<DayLimitAdvice>> {
    if pending.is_some_and(|p| p.settlement != Settlement::Form) {
        return Ok(None);
    }
    let limit = settings::get_cents(conn, "limit_day_cents")?;
    let payer_id: Option<String> = if limit_per_payer(conn)? {
        pending
            .and_then(|p| p.payer_id.clone())
            .or_else(|| payer_id.map(str::to_owned))
    } else {
        None
    };
    let payer_sql = if payer_id.is_some() {
        " AND payer_id = ?2"
    } else {
        " AND ?2 IS NULL"
    };
    let mut stmt = conn.prepare(&format!(
        "SELECT id, number, start_time, venue_name, note, fee_cents, status, settlement, payer_id FROM v_service \
         WHERE date = ?1 AND settlement = 'form'{payer_sql} ORDER BY start_time IS NULL, start_time, number"
    ))?;
    let mut services: Vec<DayService> = stmt
        .query_map(params![date, payer_id], |r| {
            Ok(DayService {
                key: r.get(0)?,
                number: r.get(1)?,
                start_time: r.get(2)?,
                venue: r.get(3)?,
                note: r.get(4)?,
                fee: r.get(5)?,
                status: r.get(6)?,
                settlement: r.get(7)?,
                payer_id: r.get(8)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?
        .into_iter()
        .filter(|s| Some(s.key.as_str()) != exclude_id)
        .collect();
    if let Some(p) = pending {
        services.push(p.clone());
    }
    let total: i64 = services.iter().map(|s| s.fee.0).sum();
    if total <= limit.0 {
        return Ok(None);
    }
    let previous = date.add_days(-1);
    let previous_total: Cents = conn.query_row(
        &format!(
            "SELECT COALESCE(SUM(fee_cents), 0) FROM service WHERE deleted_at IS NULL AND settlement = 'form' \
             AND date = ?1 AND id IS NOT ?3{}",
            if payer_id.is_some() {
                " AND payer_id = ?2"
            } else {
                " AND ?2 IS NULL"
            }
        ),
        params![previous, payer_id, exclude_id],
        |r| r.get(0),
    )?;
    let mut options: Vec<DayService> = services
        .iter()
        .filter(|s| s.movable() && previous_total.0 + s.fee.0 <= limit.0)
        .cloned()
        .collect();
    let recommended = options
        .iter()
        .find(|s| s.is_night_service())
        .or_else(|| options.iter().find(|s| s.key == PENDING))
        .or_else(|| options.first())
        .cloned();
    if let Some(r) = &recommended {
        options.retain(|s| s.key != r.key);
        options.insert(0, r.clone());
    }
    let payer = match &payer_id {
        Some(id) => conn
            .query_row("SELECT short_name FROM payer WHERE id = ?1", [id], |r| r.get(0))
            .optional()?,
        None => None,
    };
    Ok(Some(DayLimitAdvice {
        date,
        limit,
        services,
        previous_total,
        recommended,
        options,
        payer_id,
        payer,
    }))
}

/// (date, payer id or None, total) of days whose form-settled fees exceed the daily limit.
pub fn day_totals_over_limit(conn: &Connection) -> Result<Vec<(Date, Option<String>, Cents)>> {
    let limit = settings::get_cents(conn, "limit_day_cents")?;
    let sql = if limit_per_payer(conn)? {
        "SELECT date, payer_id, SUM(fee_cents) FROM service WHERE deleted_at IS NULL AND settlement = 'form' \
         GROUP BY date, payer_id HAVING SUM(fee_cents) > ?1 ORDER BY date"
    } else {
        "SELECT date, NULL, SUM(fee_cents) FROM service WHERE deleted_at IS NULL AND settlement = 'form' \
         GROUP BY date HAVING SUM(fee_cents) > ?1 ORDER BY date"
    };
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt
        .query_map([limit], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// Yearly-limit usage of one year (and payer, when limits apply per payer).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YearUsage {
    pub year: String,
    pub payer_id: Option<String>,
    pub payer: Option<String>,
    pub by_service_date: Cents,
    pub by_payment_date: Cents,
}

impl YearUsage {
    /// The larger of the two ways of counting.
    pub fn used(&self) -> Cents {
        self.by_service_date.max(self.by_payment_date)
    }
}

/// Usage per year – and per payer when limits apply per payer. Only form-settled services count.
pub fn year_limit_usage(conn: &Connection) -> Result<Vec<YearUsage>> {
    if !limit_per_payer(conn)? {
        return Ok(year_totals(conn)?
            .into_iter()
            .map(|(year, (by_service_date, by_payment_date))| YearUsage {
                year,
                payer_id: None,
                payer: None,
                by_service_date,
                by_payment_date,
            })
            .collect());
    }
    let mut usage: BTreeMap<(String, String), YearUsage> = BTreeMap::new();
    let mut stmt = conn.prepare(
        "SELECT substr(s.date, 1, 4), s.payer_id, p.short_name, SUM(s.fee_cents) FROM service s \
         JOIN payer p ON p.id = s.payer_id WHERE s.deleted_at IS NULL AND s.settlement = 'form' GROUP BY 1, 2",
    )?;
    for row in stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get(3)?,
        ))
    })? {
        let (year, pid, short, total) = row?;
        usage.insert(
            (year.clone(), pid.clone()),
            YearUsage {
                year,
                payer_id: Some(pid),
                payer: Some(short),
                by_service_date: total,
                by_payment_date: Cents::ZERO,
            },
        );
    }
    let mut stmt = conn.prepare(
        "SELECT substr(pm.received_on, 1, 4), s.payer_id, p.short_name, SUM(s.fee_cents) FROM service s \
         JOIN payment pm ON pm.id = s.payment_id AND pm.deleted_at IS NULL JOIN payer p ON p.id = s.payer_id \
         WHERE s.deleted_at IS NULL AND s.settlement = 'form' AND pm.received_on IS NOT NULL GROUP BY 1, 2",
    )?;
    for row in stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get(3)?,
        ))
    })? {
        let (year, pid, short, total) = row?;
        usage
            .entry((year.clone(), pid.clone()))
            .or_insert_with(|| YearUsage {
                year,
                payer_id: Some(pid),
                payer: Some(short),
                by_service_date: Cents::ZERO,
                by_payment_date: Cents::ZERO,
            })
            .by_payment_date = total;
    }
    let mut out: Vec<YearUsage> = usage.into_values().collect();
    out.sort_by(|a, b| (&a.year, &a.payer).cmp(&(&b.year, &b.payer)));
    Ok(out)
}

/// Form-settled fees of `year` (for the payer when limits apply per payer), excluding one service.
pub fn year_used_for(conn: &Connection, year: i16, payer_id: Option<&str>, exclude_id: Option<&str>) -> Result<Cents> {
    let per_payer = limit_per_payer(conn)? && payer_id.is_some();
    let sql = format!(
        "SELECT COALESCE(SUM(fee_cents), 0) FROM service WHERE deleted_at IS NULL AND settlement = 'form' \
         AND substr(date, 1, 4) = ?1 AND id IS NOT ?2{}",
        if per_payer {
            " AND payer_id = ?3"
        } else {
            " AND ?3 IS NULL"
        }
    );
    let payer = if per_payer { payer_id } else { None };
    Ok(conn.query_row(&sql, params![format!("{year:04}"), exclude_id, payer], |r| r.get(0))?)
}

/// Per calendar year, limit-relevant only: (fees by service date, received by payment date).
pub fn year_totals(conn: &Connection) -> Result<BTreeMap<String, (Cents, Cents)>> {
    let mut out: BTreeMap<String, (Cents, Cents)> = BTreeMap::new();
    let mut stmt = conn.prepare(
        "SELECT substr(date, 1, 4), SUM(fee_cents) FROM service WHERE deleted_at IS NULL AND settlement = 'form' GROUP BY 1",
    )?;
    for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Cents>(1)?)))? {
        let (year, total) = row?;
        out.entry(year).or_default().0 = total;
    }
    let mut stmt = conn.prepare(&format!(
        "SELECT substr(received_on, 1, 4), SUM(amount_cents) FROM payment pm \
         WHERE deleted_at IS NULL AND received_on IS NOT NULL AND {LIMITED_PAYMENT_SQL} GROUP BY 1"
    ))?;
    for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Cents>(1)?)))? {
        let (year, total) = row?;
        out.entry(year).or_default().1 = total;
    }
    Ok(out)
}

/// A payment whose amount differs from the summed fees of its services.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mismatch {
    pub id: String,
    pub received_on: Option<Date>,
    pub amount: Cents,
    pub expected: Cents,
}

pub fn payment_mismatches(conn: &Connection) -> Result<Vec<Mismatch>> {
    let mut stmt = conn.prepare(
        "SELECT pm.id, pm.received_on, pm.amount_cents, COALESCE(SUM(s.fee_cents), 0) AS expected_cents \
         FROM payment pm LEFT JOIN service s ON s.payment_id = pm.id AND s.deleted_at IS NULL \
         WHERE pm.deleted_at IS NULL GROUP BY pm.id HAVING pm.amount_cents <> expected_cents ORDER BY pm.received_on",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok(Mismatch {
                id: r.get(0)?,
                received_on: r.get(1)?,
                amount: r.get(2)?,
                expected: r.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// Missing ranges in the running service numbers, e.g. `[(4, 4), (7, 9)]`.
pub fn number_gaps(conn: &Connection) -> Result<Vec<(i64, i64)>> {
    let mut stmt = conn.prepare("SELECT number FROM service ORDER BY number")?;
    let numbers: Vec<i64> = stmt.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    let (mut gaps, mut expected) = (Vec::new(), 1);
    for n in numbers {
        if n > expected {
            gaps.push((expected, n - 1));
        }
        expected = n + 1;
    }
    Ok(gaps)
}
