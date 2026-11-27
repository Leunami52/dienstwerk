//! Venues (churches) and payers (paying entities) as edited by the user (port of `web/views_catalog.py` of
//! 1.x, shared by the desktop app): lists with usage, forms with checks, create/update/delete.

use rusqlite::{Connection, OptionalExtension};

use super::entry::FieldErrors;
use super::{Result, catalog, invalid, repo};
use crate::input::{parse_amount_cents, parse_time_input};
use crate::types::{Cents, Settlement, TimeOfDay};
use crate::values;

/// Characters a payer's short name may not contain – it appears in file names.
const FORBIDDEN_IN_FILE_NAMES: &[char] = &['/', '\\', ':', '*', '?', '"', '<', '>', '|'];

/// A venue in the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VenueRow {
    pub id: String,
    pub name: String,
    pub full_name: Option<String>,
    pub municipality: Option<String>,
    pub payer_id: String,
    pub payer_short: String,
    pub fee: Option<Cents>,
    pub time: Option<TimeOfDay>,
    pub settlement: Settlement,
    pub note: Option<String>,
    pub active: bool,
    pub uses: i64,
}

pub fn venues(conn: &Connection) -> Result<Vec<VenueRow>> {
    let mut stmt = conn.prepare(
        "SELECT v.id, v.name, v.full_name, v.municipality, v.default_payer_id, p.short_name, v.default_fee_cents, \
           v.default_time, v.default_settlement, v.note, v.active, \
           (SELECT COUNT(*) FROM service s WHERE s.venue_id = v.id AND s.deleted_at IS NULL) \
         FROM venue v JOIN payer p ON p.id = v.default_payer_id WHERE v.deleted_at IS NULL \
         ORDER BY v.active DESC, v.name",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok(VenueRow {
                id: r.get(0)?,
                name: r.get(1)?,
                full_name: r.get(2)?,
                municipality: r.get(3)?,
                payer_id: r.get(4)?,
                payer_short: r.get(5)?,
                fee: r.get(6)?,
                time: r.get(7)?,
                settlement: r.get(8)?,
                note: r.get(9)?,
                active: r.get(10)?,
                uses: r.get(11)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// A payer in the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PayerRow {
    pub id: String,
    pub short_name: String,
    pub name: String,
    pub parent_id: Option<String>,
    pub parent_short: Option<String>,
    pub fee: Option<Cents>,
    pub note: Option<String>,
    pub active: bool,
    pub venue_count: i64,
    pub uses: i64,
    pub contact: Contact,
}

/// Contact details of a payer (schema 6): whom to write to about requests.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Contact {
    pub person: Option<String>,
    /// One or more addresses, separated by commas.
    pub email: Option<String>,
    pub phone: Option<String>,
    pub address: Option<String>,
}

pub fn payers(conn: &Connection) -> Result<Vec<PayerRow>> {
    let mut stmt = conn.prepare(
        "SELECT p.id, p.short_name, p.name, p.parent_id, pp.short_name, p.default_fee_cents, p.note, p.active, \
           (SELECT COUNT(*) FROM venue v WHERE v.default_payer_id = p.id AND v.deleted_at IS NULL), \
           (SELECT COUNT(*) FROM service s WHERE s.payer_id = p.id AND s.deleted_at IS NULL), \
           p.contact_person, p.email, p.phone, p.address \
         FROM payer p LEFT JOIN payer pp ON pp.id = p.parent_id WHERE p.deleted_at IS NULL \
         ORDER BY p.active DESC, p.short_name",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok(PayerRow {
                id: r.get(0)?,
                short_name: r.get(1)?,
                name: r.get(2)?,
                parent_id: r.get(3)?,
                parent_short: r.get(4)?,
                fee: r.get(5)?,
                note: r.get(6)?,
                active: r.get(7)?,
                venue_count: r.get(8)?,
                uses: r.get(9)?,
                contact: Contact {
                    person: r.get(10)?,
                    email: r.get(11)?,
                    phone: r.get(12)?,
                    address: r.get(13)?,
                },
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

fn optional_amount(text: &str, key: &'static str, errors: &mut FieldErrors) -> Option<Cents> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    match parse_amount_cents(text) {
        Ok(c) => Some(c),
        Err(e) => {
            errors.insert(key, e.to_string());
            None
        }
    }
}

fn check_short_name(
    conn: &Connection,
    short: &str,
    payer_id: Option<&str>,
    key: &'static str,
    errors: &mut FieldErrors,
) -> Result<()> {
    if short.is_empty() {
        errors.insert(key, "Kurzname fehlt.".to_owned());
    } else if short.contains(FORBIDDEN_IN_FILE_NAMES) {
        errors.insert(
            key,
            "Der Kurzname erscheint in Dateinamen und darf keines dieser Zeichen enthalten: / \\ : * ? \" < > |"
                .to_owned(),
        );
    } else {
        let taken: Option<i64> = conn
            .query_row(
                "SELECT 1 FROM payer WHERE short_name = ?1 AND deleted_at IS NULL AND id IS NOT ?2",
                rusqlite::params![short, payer_id],
                |r| r.get(0),
            )
            .optional()?;
        if taken.is_some() {
            errors.insert(key, format!("Es gibt bereits einen Zahler „{short}“."));
        }
    }
    Ok(())
}

/// Choosing this as the venue's payer creates a new payer from `new_payer_short` / `new_payer_name`.
pub const NEW_PAYER: &str = "__neu__";

/// The venue form as typed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VenueForm {
    pub name: String,
    pub full_name: String,
    pub municipality: String,
    /// A payer id, or [`NEW_PAYER`].
    pub default_payer_id: String,
    pub new_payer_short: String,
    pub new_payer_name: String,
    pub default_fee: String,
    pub default_time: String,
    pub default_settlement: String,
    pub note: String,
    pub active: bool,
    /// When the payer changes: give the open services of this venue the new payer too.
    pub apply_to_open: bool,
}

/// What saving a venue did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VenueSaved {
    pub id: String,
    pub name: String,
    pub payer_changed: bool,
    /// Open services moved to the new payer.
    pub moved: usize,
}

fn check_venue_name(conn: &Connection, name: &str, venue_id: Option<&str>, errors: &mut FieldErrors) -> Result<()> {
    if name.is_empty() {
        errors.insert("name", "Name fehlt.".to_owned());
        return Ok(());
    }
    let taken: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM venue WHERE name = ?1 AND deleted_at IS NULL AND id IS NOT ?2",
            rusqlite::params![name, venue_id],
            |r| r.get(0),
        )
        .optional()?;
    if taken.is_some() {
        errors.insert("name", format!("Es gibt bereits einen Ort „{name}“."));
    }
    Ok(())
}

/// Give the open services of a venue a new payer (requested and paid ones keep theirs). Returns how many.
fn move_open_services(conn: &Connection, venue_id: &str, payer_id: &str) -> Result<usize> {
    let mut stmt = conn.prepare("SELECT id FROM v_service WHERE venue_id = ?1 AND status = 'open'")?;
    let ids: Vec<String> = stmt
        .query_map([venue_id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for sid in &ids {
        repo::update(conn, "service", sid, values![("payer_id", payer_id.to_owned())])?;
    }
    Ok(ids.len())
}

/// Check and save a venue (`venue_id` = `None`: new). Returns field errors, or what was saved; runs in the
/// caller's transaction.
pub fn save_venue(
    conn: &Connection,
    form: &VenueForm,
    venue_id: Option<&str>,
) -> Result<std::result::Result<VenueSaved, FieldErrors>> {
    let mut errors = FieldErrors::new();
    let name = form.name.trim().to_owned();
    check_venue_name(conn, &name, venue_id, &mut errors)?;
    let mut time = None;
    if !form.default_time.trim().is_empty() {
        match parse_time_input(&form.default_time) {
            Ok(t) => time = Some(t),
            Err(e) => {
                errors.insert("default_time", e.to_string());
            }
        }
    }
    let mut new_payer = None;
    if form.default_payer_id == NEW_PAYER {
        let short = Some(form.new_payer_short.trim().to_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| name.clone());
        check_short_name(conn, &short, None, "new_payer_short", &mut errors)?;
        let full = Some(form.new_payer_name.trim().to_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| short.clone());
        new_payer = Some((short, full));
    } else {
        let known: Option<i64> = conn
            .query_row(
                "SELECT 1 FROM payer WHERE id = ?1 AND deleted_at IS NULL",
                [&form.default_payer_id],
                |r| r.get(0),
            )
            .optional()?;
        if known.is_none() {
            errors.insert("default_payer_id", "Bitte einen Zahler wählen.".to_owned());
        }
    }
    let fee = optional_amount(&form.default_fee, "default_fee", &mut errors);
    if !errors.is_empty() {
        return Ok(Err(errors));
    }
    let old_payer: Option<String> = match venue_id {
        Some(id) => Some(
            conn.query_row(
                "SELECT default_payer_id FROM venue WHERE id = ?1 AND deleted_at IS NULL",
                [id],
                |r| r.get(0),
            )
            .optional()?
            .map_or_else(|| invalid("Diesen Ort gibt es nicht."), Ok)?,
        ),
        None => None,
    };
    let payer_id = match new_payer {
        Some((short, full)) => catalog::create_payer(
            conn,
            &catalog::NewPayer {
                short_name: &short,
                name: Some(&full),
                parent_id: None,
                default_fee: None,
                note: None,
            },
        )?,
        None => form.default_payer_id.clone(),
    };
    let text = |s: &str| Some(s.trim().to_owned()).filter(|v| !v.is_empty());
    let settlement = Settlement::parse(form.default_settlement.trim()).unwrap_or(Settlement::Form);
    let changes = values![
        ("name", name.clone()),
        ("full_name", text(&form.full_name)),
        ("municipality", text(&form.municipality)),
        ("default_payer_id", payer_id.clone()),
        ("default_fee_cents", fee),
        ("default_time", time),
        ("note", text(&form.note)),
        ("active", venue_id.is_none() || form.active),
        ("default_settlement", settlement),
    ];
    let (id, payer_changed) = match venue_id {
        None => (repo::insert(conn, "venue", changes)?.unwrap_or_default(), false),
        Some(id) => {
            repo::update(conn, "venue", id, changes)?;
            (id.to_owned(), old_payer.as_deref() != Some(payer_id.as_str()))
        }
    };
    let moved = if payer_changed && form.apply_to_open {
        move_open_services(conn, &id, &payer_id)?
    } else {
        0
    };
    Ok(Ok(VenueSaved {
        id,
        name,
        payer_changed,
        moved,
    }))
}

/// Delete a venue without services (otherwise: deactivate it). Returns its name.
pub fn delete_venue(conn: &Connection, venue_id: &str) -> Result<String> {
    let (name, uses): (String, i64) = conn
        .query_row(
            "SELECT name, (SELECT COUNT(*) FROM service WHERE venue_id = ?1 AND deleted_at IS NULL) FROM venue \
             WHERE id = ?1 AND deleted_at IS NULL",
            [venue_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?
        .map_or_else(|| invalid("Diesen Ort gibt es nicht."), Ok)?;
    if uses > 0 {
        return invalid(format!(
            "„{name}“ hat {uses} Dienste und kann nicht gelöscht werden – stattdessen deaktivieren."
        ));
    }
    repo::soft_delete(conn, "venue", venue_id)?;
    Ok(name)
}

/// The payer form as typed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PayerForm {
    pub short_name: String,
    pub name: String,
    /// The parish it belongs to (empty = none).
    pub parent_id: String,
    pub default_fee: String,
    pub note: String,
    pub active: bool,
    pub contact_person: String,
    /// One or more addresses, separated by commas.
    pub email: String,
    pub phone: String,
    pub address: String,
}

/// E-mail addresses as typed (separated by commas or semicolons), tidied to `a@b.at, c@d.at`; `None` if one of
/// them is not plausible.
pub fn email_list(text: &str) -> Option<String> {
    let parts: Vec<&str> = text
        .split([',', ';'])
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();
    let plausible = |a: &str| {
        a.split_once('@').is_some_and(|(local, domain)| {
            !local.is_empty()
                && domain.contains('.')
                && !domain.starts_with('.')
                && !domain.ends_with('.')
                && !a.contains(char::is_whitespace)
                && a.matches('@').count() == 1
        })
    };
    parts.iter().all(|a| plausible(a)).then(|| parts.join(", "))
}

/// Check and save a payer (`payer_id` = `None`: new); returns its short name. Runs in the caller's transaction.
pub fn save_payer(
    conn: &Connection,
    form: &PayerForm,
    payer_id: Option<&str>,
) -> Result<std::result::Result<String, FieldErrors>> {
    let mut errors = FieldErrors::new();
    let short = form.short_name.trim().to_owned();
    check_short_name(conn, &short, payer_id, "short_name", &mut errors)?;
    let parent = Some(form.parent_id.trim().to_owned()).filter(|p| !p.is_empty());
    if let Some(parent_id) = &parent {
        if Some(parent_id.as_str()) == payer_id {
            errors.insert(
                "parent_id",
                "Ein Zahler kann nicht seine eigene Pfarre sein.".to_owned(),
            );
        } else {
            let mut seen = std::collections::BTreeSet::new();
            let mut current = Some(parent_id.clone());
            while let Some(c) = current.take() {
                if Some(c.as_str()) == payer_id {
                    errors.insert("parent_id", "Diese Zuordnung ergäbe einen Kreis.".to_owned());
                    break;
                }
                if !seen.insert(c.clone()) {
                    break;
                }
                current = conn
                    .query_row("SELECT parent_id FROM payer WHERE id = ?1", [&c], |r| {
                        r.get::<_, Option<String>>(0)
                    })
                    .optional()?
                    .flatten();
            }
        }
    }
    let fee = optional_amount(&form.default_fee, "default_fee", &mut errors);
    let email = email_list(&form.email);
    if email.is_none() {
        errors.insert(
            "email",
            "Bitte gültige E-Mail-Adressen eingeben (z. B. pfarre@beispiel.at; mehrere mit Komma).".to_owned(),
        );
    }
    if !errors.is_empty() {
        return Ok(Err(errors));
    }
    let text = |s: &str| Some(s.trim().to_owned()).filter(|v| !v.is_empty());
    let changes = values![
        ("short_name", short.clone()),
        ("name", text(&form.name).unwrap_or_else(|| short.clone())),
        ("parent_id", parent),
        ("default_fee_cents", fee),
        ("note", text(&form.note)),
        ("active", payer_id.is_none() || form.active),
        ("contact_person", text(&form.contact_person)),
        ("email", email.filter(|e| !e.is_empty())),
        ("phone", text(&form.phone)),
        // (an address keeps its line breaks; only surrounding blanks go)
        ("address", text(&form.address)),
    ];
    match payer_id {
        None => {
            repo::insert(conn, "payer", changes)?;
        }
        Some(id) => repo::update(conn, "payer", id, changes)?,
    }
    Ok(Ok(short))
}

/// Delete a payer nothing refers to (otherwise: deactivate it). Returns its short name.
pub fn delete_payer(conn: &Connection, payer_id: &str) -> Result<String> {
    let (short, refs): (String, i64) = conn
        .query_row(
            "SELECT short_name, \
               (SELECT COUNT(*) FROM venue WHERE default_payer_id = ?1 AND deleted_at IS NULL) \
               + (SELECT COUNT(*) FROM service WHERE payer_id = ?1 AND deleted_at IS NULL) \
               + (SELECT COUNT(*) FROM payment WHERE payer_id = ?1 AND deleted_at IS NULL) \
               + (SELECT COUNT(*) FROM pay_request WHERE payer_id = ?1 AND deleted_at IS NULL) \
               + (SELECT COUNT(*) FROM payer WHERE parent_id = ?1 AND deleted_at IS NULL) \
             FROM payer WHERE id = ?1 AND deleted_at IS NULL",
            [payer_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?
        .map_or_else(|| invalid("Diesen Zahler gibt es nicht."), Ok)?;
    if refs > 0 {
        return invalid(format!(
            "„{short}“ wird noch verwendet und kann nicht gelöscht werden – stattdessen deaktivieren."
        ));
    }
    repo::soft_delete(conn, "payer", payer_id)?;
    Ok(short)
}
