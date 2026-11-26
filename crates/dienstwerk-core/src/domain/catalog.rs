//! Payers (paying entities) and venues (churches).

use rusqlite::{Connection, OptionalExtension};

use super::{Result, repo};
use crate::types::{Cents, Settlement, TimeOfDay};
use crate::values;

pub fn payer_id_by_short(conn: &Connection, short_name: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT id FROM payer WHERE short_name = ?1 AND deleted_at IS NULL",
            [short_name],
            |r| r.get(0),
        )
        .optional()?)
}

pub fn venue_id_by_name(conn: &Connection, name: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT id FROM venue WHERE name = ?1 AND deleted_at IS NULL",
            [name],
            |r| r.get(0),
        )
        .optional()?)
}

#[derive(Debug, Clone, Default)]
pub struct NewPayer<'a> {
    pub short_name: &'a str,
    pub name: Option<&'a str>,
    pub parent_id: Option<&'a str>,
    pub default_fee: Option<Cents>,
    pub note: Option<&'a str>,
}

pub fn create_payer(conn: &Connection, p: &NewPayer<'_>) -> Result<String> {
    let id = repo::insert(
        conn,
        "payer",
        values![
            ("short_name", p.short_name.to_owned()),
            ("name", p.name.unwrap_or(p.short_name).to_owned()),
            ("parent_id", p.parent_id.map(str::to_owned)),
            ("default_fee_cents", p.default_fee.map(|c| c.0)),
            ("note", p.note.map(str::to_owned)),
        ],
    )?;
    Ok(id.unwrap_or_default())
}

#[derive(Debug, Clone)]
pub struct NewVenue<'a> {
    pub name: &'a str,
    pub default_payer_id: &'a str,
    pub full_name: Option<&'a str>,
    pub municipality: Option<&'a str>,
    pub default_fee: Option<Cents>,
    pub default_time: Option<TimeOfDay>,
    pub note: Option<&'a str>,
    pub default_settlement: Settlement,
}

impl<'a> NewVenue<'a> {
    pub fn new(name: &'a str, default_payer_id: &'a str) -> NewVenue<'a> {
        NewVenue {
            name,
            default_payer_id,
            full_name: None,
            municipality: None,
            default_fee: None,
            default_time: None,
            note: None,
            default_settlement: Settlement::Form,
        }
    }
}

pub fn create_venue(conn: &Connection, v: &NewVenue<'_>) -> Result<String> {
    let id = repo::insert(
        conn,
        "venue",
        values![
            ("default_settlement", v.default_settlement),
            ("name", v.name.to_owned()),
            ("default_payer_id", v.default_payer_id.to_owned()),
            ("full_name", v.full_name.map(str::to_owned)),
            ("municipality", v.municipality.map(str::to_owned)),
            ("default_fee_cents", v.default_fee.map(|c| c.0)),
            ("default_time", v.default_time.map(|t| t.text())),
            ("note", v.note.map(str::to_owned)),
        ],
    )?;
    Ok(id.unwrap_or_default())
}

/// Existing venue by name, or a new one paid by a payer of the same name.
pub fn ensure_venue(conn: &Connection, name: &str) -> Result<String> {
    if let Some(id) = venue_id_by_name(conn, name)? {
        return Ok(id);
    }
    let payer = match payer_id_by_short(conn, name)? {
        Some(id) => id,
        None => create_payer(
            conn,
            &NewPayer {
                short_name: name,
                ..NewPayer::default()
            },
        )?,
    };
    create_venue(conn, &NewVenue::new(name, &payer))
}
