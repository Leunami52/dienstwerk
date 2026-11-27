//! Synced settings with code defaults; only values that differ from the default are stored (JSON text).

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use super::{Result, invalid};
use crate::types::{Cents, Timestamp};

/// All known settings and their defaults.
pub fn default(key: &str) -> Option<Value> {
    Some(match key {
        "default_fee_cents" => json!(2000),
        // Legal limits of the kleines Freiwilligenpauschale (as printed on the form)
        "limit_day_cents" => json!(3000),
        "limit_year_cents" => json!(100_000),
        "limit_scope" => json!("payer"), // "payer": per paying entity; "total": all payers together
        "form.activity" | "mail.subject" => json!(""),
        "form.filename_month" => json!("{surname}_{payer_short}_{year}_{mon}.xlsx"),
        "form.filename_quarter" => json!("{surname}_{payer_short}_{year}_{quarter}{part}.xlsx"),
        "form.filename_twoday" => json!("{surname}_{payer_short}_{dates}_{seq}.xlsx"),
        // E-mail to a payer (2.0, D-3): subject presets (empty = the built-in ones) and the text; "mail.subject"
        // (above, empty = the first preset) is the default subject
        "mail.subjects" => json!([]),
        "mail.body" => json!(super::mail::DEFAULT_BODY),
        "form.month_abbr" => json!([
            "Jän", "Feb", "Mär", "Apr", "Mai", "Jun", "Jul", "Aug", "Sep", "Okt", "Nov", "Dez"
        ]),
        "form.month_names" => json!([
            "Jänner",
            "Februar",
            "März",
            "April",
            "Mai",
            "Juni",
            "Juli",
            "August",
            "September",
            "Oktober",
            "November",
            "Dezember"
        ]),
        _ => return None,
    })
}

/// Settings renamed later: a value stored under the old key still counts until the new key is saved.
const LEGACY_KEYS: [(&str, &str); 1] = [("form.filename_month", "form.filename_pattern")];

fn stored(conn: &Connection, key: &str) -> Result<Option<Value>> {
    let text: Option<String> = conn
        .query_row("SELECT value FROM setting WHERE key = ?1", [key], |r| r.get(0))
        .optional()?;
    Ok(text.and_then(|t| serde_json::from_str(&t).ok()))
}

pub fn get(conn: &Connection, key: &str) -> Result<Value> {
    if let Some(v) = stored(conn, key)? {
        return Ok(v);
    }
    if let Some((_, old)) = LEGACY_KEYS.iter().find(|(new, _)| *new == key)
        && let Some(v) = stored(conn, old)?
    {
        return Ok(v);
    }
    default(key).map_or_else(|| invalid(format!("Unbekannte Einstellung {key}")), Ok)
}

pub fn get_str(conn: &Connection, key: &str) -> Result<String> {
    Ok(get(conn, key)?.as_str().unwrap_or_default().to_owned())
}

pub fn get_cents(conn: &Connection, key: &str) -> Result<Cents> {
    Ok(Cents(get(conn, key)?.as_i64().unwrap_or_default()))
}

pub fn get_list(conn: &Connection, key: &str) -> Result<Vec<String>> {
    Ok(get(conn, key)?
        .as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect())
        .unwrap_or_default())
}

pub fn set(conn: &Connection, key: &str, value: &Value) -> Result<()> {
    if default(key).is_none() {
        return invalid(format!("Unbekannte Einstellung {key}"));
    }
    conn.execute(
        "INSERT INTO setting (key, value, updated_at) VALUES (?1, ?2, ?3) \
         ON CONFLICT (key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
        params![key, value.to_string(), Timestamp::now()],
    )?;
    Ok(())
}
