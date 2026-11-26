//! Calendar quarters: which form applies, the countdown to the end of the quarter, and reminders.
//!
//! After a quarter ends, its officially paid services (settled through the form) should be submitted within
//! [`REMIND_DAYS`]; afterwards they are overdue.

use std::collections::BTreeMap;

use rusqlite::{Connection, params};

use super::Result;
use crate::types::{Cents, Date, ServiceStatus};

pub const REMIND_DAYS: i32 = 14;

/// (year, quarter 1–4).
pub fn quarter_of(date: Date) -> (i16, u8) {
    let month = u8::try_from(date.month()).unwrap_or(1);
    (date.year(), (month - 1) / 3 + 1)
}

pub fn first_month(quarter: u8) -> u8 {
    3 * quarter - 2
}

/// First and last day of a quarter.
pub fn quarter_bounds(year: i16, quarter: u8) -> Option<(Date, Date)> {
    let first = i8::try_from(first_month(quarter)).ok()?;
    let start = Date::from_ymd(year, first, 1)?;
    let next = if quarter == 4 {
        Date::from_ymd(year + 1, 1, 1)?
    } else {
        Date::from_ymd(year, first + 3, 1)?
    };
    Some((start, next.add_days(-1)?))
}

/// `Q1/2026`.
pub fn quarter_label(year: i16, quarter: u8) -> String {
    format!("Q{quarter}/{year}")
}

/// `2026-Q1` – used in URLs.
pub fn quarter_key(year: i16, quarter: u8) -> String {
    format!("{year}-Q{quarter}")
}

pub fn parse_quarter_key(text: &str) -> Option<(i16, u8)> {
    let (year, q) = text.split_once("-Q")?;
    let (year, q): (i16, u8) = (year.parse().ok()?, q.parse().ok()?);
    (1..=4).contains(&q).then_some((year, q))
}

pub fn is_finished(year: i16, quarter: u8, today: Date) -> bool {
    quarter_bounds(year, quarter).is_some_and(|(_, end)| end < today)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reminder {
    pub year: i16,
    pub quarter: u8,
    pub end: Date,
    pub deadline: Date,
    pub count: i64,
    pub total: Cents,
    /// Of those, services already on a (not yet submitted) draft.
    pub drafts: i64,
    pub overdue: bool,
}

impl Reminder {
    pub fn label(&self) -> String {
        quarter_label(self.year, self.quarter)
    }

    pub fn key(&self) -> String {
        quarter_key(self.year, self.quarter)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuarterStatus {
    pub year: i16,
    pub quarter: u8,
    pub end: Date,
    pub days_left: i32,
    pub reminders: Vec<Reminder>,
    /// Officially paid services of the running quarter, not yet requested.
    pub current_count: i64,
    pub current_total: Cents,
}

impl QuarterStatus {
    pub fn label(&self) -> String {
        quarter_label(self.year, self.quarter)
    }

    /// Submission target for the current quarter.
    pub fn deadline(&self) -> Option<Date> {
        self.end.add_days(REMIND_DAYS)
    }

    pub fn due(&self) -> Vec<&Reminder> {
        self.reminders.iter().filter(|r| !r.overdue).collect()
    }

    pub fn overdue(&self) -> Vec<&Reminder> {
        self.reminders.iter().filter(|r| r.overdue).collect()
    }
}

fn days_between(from: Date, to: Date) -> i32 {
    from.0.until(to.0).map_or(0, |span| span.get_days())
}

pub fn quarter_status(conn: &Connection, today: Date) -> Result<QuarterStatus> {
    let (year, quarter) = quarter_of(today);
    let (start, end) = quarter_bounds(year, quarter).unwrap_or((today, today));
    let mut reminders: BTreeMap<(i16, u8), Reminder> = BTreeMap::new();
    let mut stmt = conn.prepare(
        "SELECT date, fee_cents, status FROM v_service WHERE settlement = 'form' AND fee_cents > 0 \
         AND status IN ('open', 'draft') AND date < ?1 ORDER BY date",
    )?;
    for row in stmt.query_map([start], |r| {
        Ok((
            r.get::<_, Date>(0)?,
            r.get::<_, Cents>(1)?,
            r.get::<_, ServiceStatus>(2)?,
        ))
    })? {
        let (date, fee, status) = row?;
        let (y, q) = quarter_of(date);
        let rem = reminders.entry((y, q)).or_insert_with(|| {
            let q_end = quarter_bounds(y, q).map_or(date, |(_, e)| e);
            let deadline = q_end.add_days(REMIND_DAYS).unwrap_or(q_end);
            Reminder {
                year: y,
                quarter: q,
                end: q_end,
                deadline,
                count: 0,
                total: Cents::ZERO,
                drafts: 0,
                overdue: today > deadline,
            }
        });
        rem.count += 1;
        rem.total = Cents(rem.total.0 + fee.0);
        rem.drafts += i64::from(status == ServiceStatus::Draft);
    }
    let (current_count, current_total): (i64, Cents) = conn.query_row(
        "SELECT COUNT(*), COALESCE(SUM(fee_cents), 0) FROM v_service WHERE settlement = 'form' AND fee_cents > 0 \
         AND status IN ('open', 'draft') AND date BETWEEN ?1 AND ?2",
        params![start, end],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    Ok(QuarterStatus {
        year,
        quarter,
        end,
        days_left: days_between(today, end),
        reminders: reminders.into_values().collect(),
        current_count,
        current_total,
    })
}
