//! What concerns today, and what was entered in advance and has arrived since (DESIGN.md §8.6). Like "in
//! advance", nothing is stored: everything follows from the dates and from when a row was created.
//!
//! * A **service** concerns its date; a **payment** the day it is received (or a day one of its services is
//!   held); a **request** (not voided) the last day of its time frame.
//! * **Entered in advance** = created on an earlier day than the one it concerns.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::Connection;

use super::Result;
use super::form_rules;
use super::requests::period_label;
use crate::types::{Date, FormType, Timestamp};

/// Created on an earlier day than `day` (unreadable timestamps count as not in advance).
pub fn entered_ahead(created_at: &Timestamp, day: Date) -> bool {
    created_at.local_date().is_some_and(|created| created < day)
}

/// A request (not voided) as needed here: its last day and when it was created.
struct RequestDay {
    id: String,
    number: i64,
    label: String,
    payer: String,
    last_day: Option<Date>,
    created_at: Timestamp,
}

fn request_days(conn: &Connection) -> Result<Vec<RequestDay>> {
    let mut stmt = conn.prepare(
        "SELECT r.id, r.number, r.form_type, r.period, r.part, r.parts, r.seq, p.short_name, r.created_at, MAX(s.date) \
         FROM pay_request r JOIN payer p ON p.id = r.payer_id \
         LEFT JOIN request_item i ON i.request_id = r.id \
         LEFT JOIN service s ON s.id = i.service_id AND s.deleted_at IS NULL \
         WHERE r.deleted_at IS NULL AND r.status != 'void' GROUP BY r.id",
    )?;
    let rows = stmt
        .query_map([], |r| {
            let form_type: FormType = r.get(2)?;
            let period: String = r.get(3)?;
            let last: Option<Date> = r.get(9)?;
            Ok(RequestDay {
                id: r.get(0)?,
                number: r.get(1)?,
                label: period_label(form_type, &period, r.get(4)?, r.get(5)?, r.get(6)?),
                payer: r.get(7)?,
                last_day: form_rules::frame_end(form_type, &period, last.as_slice()),
                created_at: r.get(8)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// Ids of the requests whose time frame ends today.
pub fn requests_today(conn: &Connection, today: Date) -> Result<BTreeSet<String>> {
    Ok(request_days(conn)?
        .into_iter()
        .filter(|r| r.last_day == Some(today))
        .map(|r| r.id)
        .collect())
}

/// Payments that concern today (received today, or for a service held today) → entered in advance.
pub fn payments_today(conn: &Connection, today: Date) -> Result<BTreeMap<String, bool>> {
    let mut stmt = conn.prepare(
        "SELECT pm.id, pm.created_at FROM payment pm WHERE pm.deleted_at IS NULL AND (pm.received_on = ?1 OR EXISTS \
           (SELECT 1 FROM service s WHERE s.payment_id = pm.id AND s.deleted_at IS NULL AND s.date = ?1))",
    )?;
    let rows = stmt
        .query_map([today], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Timestamp>(1)?)))?
        .map(|row| row.map(|(id, created)| (id, entered_ahead(&created, today))))
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Service,
    Request,
    Payment,
}

/// Something entered in advance whose day has come.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Arrived {
    pub kind: Kind,
    pub id: String,
    /// The day it concerns.
    pub day: Date,
    /// German description, e.g. "Dienst Nr. 12 – Eidenberg, Christmette".
    pub text: String,
}

/// Everything entered in advance whose day lies after `since` and not after `today`, oldest first.
pub fn arrived(conn: &Connection, since: Date, today: Date) -> Result<Vec<Arrived>> {
    let mut found = Vec::new();
    let mut stmt = conn.prepare(
        "SELECT s.id, s.number, s.date, v.name, s.note, s.created_at FROM service s JOIN venue v ON v.id = s.venue_id \
         WHERE s.deleted_at IS NULL AND s.date > ?1 AND s.date <= ?2",
    )?;
    for row in stmt.query_map([since, today], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, Date>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, Option<String>>(4)?,
            r.get::<_, Timestamp>(5)?,
        ))
    })? {
        let (id, number, day, venue, note, created) = row?;
        if entered_ahead(&created, day) {
            let note = note
                .filter(|n| !n.is_empty())
                .map(|n| format!(", {n}"))
                .unwrap_or_default();
            found.push(Arrived {
                kind: Kind::Service,
                id,
                day,
                text: format!("Dienst Nr. {number} – {venue}{note}"),
            });
        }
    }
    for r in request_days(conn)? {
        if let Some(day) = r.last_day.filter(|d| *d > since && *d <= today)
            && entered_ahead(&r.created_at, day)
        {
            found.push(Arrived {
                kind: Kind::Request,
                id: r.id,
                day,
                text: format!(
                    "Anforderung Nr. {} – {}, {} (Zeitraum vorbei)",
                    r.number, r.payer, r.label
                ),
            });
        }
    }
    let mut stmt = conn.prepare(
        "SELECT pm.id, pm.received_on, pm.amount_cents, pm.created_at, p.short_name FROM payment pm \
         LEFT JOIN payer p ON p.id = pm.payer_id \
         WHERE pm.deleted_at IS NULL AND pm.received_on > ?1 AND pm.received_on <= ?2",
    )?;
    for row in stmt.query_map([since, today], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, Date>(1)?,
            r.get::<_, crate::types::Cents>(2)?,
            r.get::<_, Timestamp>(3)?,
            r.get::<_, Option<String>>(4)?,
        ))
    })? {
        let (id, day, amount, created, payer) = row?;
        if entered_ahead(&created, day) {
            found.push(Arrived {
                kind: Kind::Payment,
                id,
                day,
                text: format!(
                    "Zahlung über {amount} von {} – angekommen?",
                    payer.unwrap_or_else(|| "mehreren Zahlern".to_owned())
                ),
            });
        }
    }
    found.sort_by(|a, b| (a.day, a.kind, &a.text).cmp(&(b.day, b.kind, &b.text)));
    Ok(found)
}
