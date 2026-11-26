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
