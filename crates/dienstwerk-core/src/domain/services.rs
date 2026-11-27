//! Services (jobs).

use rusqlite::{Connection, OptionalExtension};

use super::{Result, invalid, repo, settings};
use crate::types::{Cents, Date, ServiceStatus, Settlement, TimeOfDay};
use crate::values;

pub fn status_label(status: ServiceStatus) -> &'static str {
    match status {
        ServiceStatus::Open => "offen",
        ServiceStatus::Draft => "Entwurf",
        ServiceStatus::Requested => "angefordert",
        ServiceStatus::Paid => "bezahlt",
        ServiceStatus::Settled => "erledigt (0 €)",
    }
}

/// Venue default → payer default → global default.
pub fn default_fee(conn: &Connection, venue_id: &str, payer_id: Option<&str>) -> Result<Cents> {
    let (venue_fee, venue_payer): (Option<i64>, String) = conn
        .query_row(
            "SELECT default_fee_cents, default_payer_id FROM venue WHERE id = ?1",
            [venue_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?
        .map_or_else(|| invalid(format!("Unbekannter Ort {venue_id}")), Ok)?;
    if let Some(fee) = venue_fee {
        return Ok(Cents(fee));
    }
    let payer_fee: Option<i64> = conn
        .query_row(
            "SELECT default_fee_cents FROM payer WHERE id = ?1",
            [payer_id.unwrap_or(&venue_payer)],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    match payer_fee {
        Some(fee) => Ok(Cents(fee)),
        None => settings::get_cents(conn, "default_fee_cents"),
    }
}

/// Numbers of deleted services count as taken: they are never reused.
pub fn number_taken(conn: &Connection, number: i64, exclude_id: Option<&str>) -> Result<bool> {
    Ok(conn
        .query_row(
            "SELECT 1 FROM service WHERE number = ?1 AND id IS NOT ?2",
            rusqlite::params![number, exclude_id],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

/// Numbers of active services on the same day, venue and start time (possible duplicates).
pub fn find_duplicates(
    conn: &Connection,
    date: Date,
    venue_id: &str,
    start_time: Option<TimeOfDay>,
    exclude_id: Option<&str>,
) -> Result<Vec<i64>> {
    let mut stmt = conn.prepare(
        "SELECT number FROM service WHERE deleted_at IS NULL AND date = ?1 AND venue_id = ?2 \
         AND start_time IS ?3 AND id IS NOT ?4 ORDER BY number",
    )?;
    let numbers = stmt
        .query_map(rusqlite::params![date, venue_id, start_time, exclude_id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(numbers)
}

#[derive(Debug, Clone)]
pub struct NewService<'a> {
    pub date: Date,
    pub venue_id: &'a str,
    pub start_time: Option<TimeOfDay>,
    pub fee: Option<Cents>,
    pub payer_id: Option<&'a str>,
    pub note: Option<&'a str>,
    pub number: Option<i64>,
    pub settlement: Option<Settlement>,
}

impl<'a> NewService<'a> {
    pub fn new(date: Date, venue_id: &'a str) -> NewService<'a> {
        NewService {
            date,
            venue_id,
            start_time: None,
            fee: None,
            payer_id: None,
            note: None,
            number: None,
            settlement: None,
        }
    }
}

/// Create a service; payer, fee and settlement default from the venue (and payer / global settings).
pub fn create_service(conn: &Connection, s: &NewService<'_>) -> Result<String> {
    let venue: Option<(String, Settlement)> = conn
        .query_row(
            "SELECT default_payer_id, default_settlement FROM venue WHERE id = ?1",
            [s.venue_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((venue_payer, venue_settlement)) = venue else {
        return invalid(format!("Unbekannter Ort {}", s.venue_id));
    };
    let payer_id = s.payer_id.map_or(venue_payer, str::to_owned);
    let number = match s.number {
        Some(n) => n,
        None => repo::next_number(conn, "service")?,
    };
    let fee = match s.fee {
        Some(f) => f,
        None => default_fee(conn, s.venue_id, Some(&payer_id))?,
    };
    let id = repo::insert(
        conn,
        "service",
        values![
            ("number", number),
            ("date", s.date),
            ("start_time", s.start_time.map(|t| t.text())),
            ("venue_id", s.venue_id.to_owned()),
            ("payer_id", payer_id),
            ("fee_cents", fee),
            ("note", s.note.map(str::to_owned)),
            ("settlement", s.settlement.unwrap_or(venue_settlement)),
        ],
    )?;
    Ok(id.unwrap_or_default())
}

/// A venue as offered in the entry form, with the defaults to pre-fill.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VenueEntry {
    pub id: String,
    pub name: String,
    pub payer_id: String,
    pub payer_short: String,
    pub fee: Cents,
    /// Default time, else the time of its most recent service.
    pub time: Option<TimeOfDay>,
    pub settlement: Settlement,
    pub uses: i64,
    pub active: bool,
}

/// Active venues for the entry form, most used first. `include_id` adds that venue even if it is inactive
/// (when editing an old service).
pub fn venue_entry_data(conn: &Connection, include_id: Option<&str>) -> Result<Vec<VenueEntry>> {
    let mut stmt = conn.prepare(
        "SELECT v.id, v.name, v.default_payer_id, p.short_name, v.default_time, v.default_settlement, v.active, \
           (SELECT COUNT(*) FROM service s WHERE s.venue_id = v.id AND s.deleted_at IS NULL) AS uses, \
           (SELECT s.start_time FROM service s WHERE s.venue_id = v.id AND s.deleted_at IS NULL \
              AND s.start_time IS NOT NULL ORDER BY s.date DESC, s.created_at DESC LIMIT 1) AS last_time \
         FROM venue v JOIN payer p ON p.id = v.default_payer_id \
         WHERE v.deleted_at IS NULL AND (v.active = 1 OR v.id = ?1) ORDER BY uses DESC, v.name",
    )?;
    let rows = stmt
        .query_map([include_id], |r| {
            let default_time: Option<TimeOfDay> = r.get(4)?;
            let last_time: Option<TimeOfDay> = r.get(8)?;
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                default_time.or(last_time),
                r.get::<_, Settlement>(5)?,
                r.get::<_, bool>(6)?,
                r.get::<_, i64>(7)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    rows.into_iter()
        .map(|(id, name, payer_id, payer_short, time, settlement, active, uses)| {
            Ok(VenueEntry {
                fee: default_fee(conn, &id, None)?,
                id,
                name,
                payer_id,
                payer_short,
                time,
                settlement,
                uses,
                active,
            })
        })
        .collect()
}

/// The venue of the most recently entered service (pre-selected in the entry form).
pub fn last_used_venue_id(conn: &Connection) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT s.venue_id FROM service s JOIN venue v ON v.id = s.venue_id \
             WHERE s.deleted_at IS NULL AND v.deleted_at IS NULL AND v.active = 1 ORDER BY s.created_at DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?)
}
