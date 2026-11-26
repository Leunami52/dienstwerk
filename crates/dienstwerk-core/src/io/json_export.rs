//! Canonical JSON export and lossless restore (DESIGN.md §8.3, §9).
//!
//! The text is byte-identical to the Python version's (`json.dumps(…, ensure_ascii=False, indent=1,
//! sort_keys=True)` plus a newline), so exports of the same data never differ between versions. Every future
//! version must be able to restore every older format/schema version.

use std::path::Path;

use rusqlite::Connection;
use rusqlite::types::{Value as SqlValue, ValueRef};
use serde::Serialize;
use serde_json::{Map, Value};

use crate::db::{self, DbError, TABLES, get_meta, set_meta};
use crate::migrations::SCHEMA_VERSION;
use crate::sync::store::APP_ID;
use crate::types::{Timestamp, new_id};

pub const FORMAT: &str = "dienstwerk-export";
/// Exports written until 1.1 – still restorable.
pub const LEGACY_FORMATS: &[&str] = &["dienstbuch-export"];
pub const FORMAT_VERSION: i64 = 1;

#[derive(Debug, thiserror::Error)]
pub enum ExportError {
    #[error("{0}")]
    Format(String),
    #[error(transparent)]
    Db(#[from] DbError),
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
}

fn format_error<T>(text: impl Into<String>) -> Result<T, ExportError> {
    Err(ExportError::Format(text.into()))
}

fn cell(value: ValueRef<'_>) -> Value {
    match value {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(i) => Value::from(i),
        ValueRef::Real(f) => Value::from(f),
        ValueRef::Text(t) => Value::from(String::from_utf8_lossy(t).into_owned()),
        ValueRef::Blob(b) => Value::from(b.to_vec()),
    }
}

/// The export as a JSON value.
pub fn build(conn: &Connection) -> Result<Value, ExportError> {
    let mut tables = Map::new();
    for t in TABLES {
        let mut stmt = conn.prepare(&format!("SELECT * FROM {} ORDER BY {}", t.name, t.pk.join(", ")))?;
        let names: Vec<String> = stmt.column_names().map(str::to_owned).collect();
        let rows = stmt.query_map([], |r| {
            let mut row = Map::new();
            for (i, name) in names.iter().enumerate() {
                row.insert(name.clone(), cell(r.get_ref(i)?));
            }
            Ok(Value::Object(row))
        })?;
        tables.insert(t.name.to_owned(), Value::Array(rows.collect::<rusqlite::Result<_>>()?));
    }
    let mut out = Map::new();
    out.insert("format".into(), FORMAT.into());
    out.insert("format_version".into(), FORMAT_VERSION.into());
    out.insert("app_version".into(), crate::VERSION.into());
    out.insert("schema_version".into(), db::schema_version(conn)?.into());
    out.insert(
        "dataset_id".into(),
        get_meta(conn, "dataset_id")?.map_or(Value::Null, Value::from),
    );
    out.insert(
        "generation".into(),
        get_meta(conn, "generation")?.map_or(Value::Null, Value::from),
    );
    out.insert("tables".into(), Value::Object(tables));
    Ok(Value::Object(out))
}

/// The export as text, exactly as the Python version writes it.
pub fn dumps(conn: &Connection) -> Result<String, ExportError> {
    let value = build(conn)?;
    let mut buf = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(b" ");
    let mut ser = serde_json::Serializer::with_formatter(&mut buf, formatter);
    value
        .serialize(&mut ser)
        .map_err(|e| ExportError::Format(e.to_string()))?;
    let mut text = String::from_utf8(buf).map_err(|e| ExportError::Format(e.to_string()))?;
    text.push('\n');
    Ok(text)
}

/// Read and validate an export file.
pub fn load(path: &Path) -> Result<Value, ExportError> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| ExportError::Format(format!("Exportdatei kann nicht gelesen werden: {e}")))?;
    let data: Value = serde_json::from_str(&text)
        .map_err(|e| ExportError::Format(format!("Exportdatei kann nicht gelesen werden: {e}")))?;
    validate(&data)?;
    Ok(data)
}

fn validate(data: &Value) -> Result<(), ExportError> {
    let format = data.get("format").and_then(Value::as_str);
    if !format.is_some_and(|f| f == FORMAT || LEGACY_FORMATS.contains(&f)) {
        return format_error("Das ist keine Dienstwerk-Exportdatei.");
    }
    let version = data.get("format_version").and_then(Value::as_i64);
    if version.is_none_or(|v| v > FORMAT_VERSION) {
        return format_error(format!(
            "Exportformat-Version {} wird von dieser Programmversion nicht unterstützt.",
            data.get("format_version").unwrap_or(&Value::Null)
        ));
    }
    let schema = data.get("schema_version").and_then(Value::as_i64);
    if !schema.is_some_and(|s| (1..=i64::from(SCHEMA_VERSION)).contains(&s)) {
        return format_error(format!(
            "Schema-Version {} wird von dieser Programmversion nicht unterstützt.",
            data.get("schema_version").unwrap_or(&Value::Null)
        ));
    }
    if !data.get("tables").is_some_and(Value::is_object) {
        return format_error("Exportdatei enthält keine Tabellen.");
    }
    Ok(())
}

fn sql_value(value: &Value) -> Result<SqlValue, ExportError> {
    Ok(match value {
        Value::Null => SqlValue::Null,
        Value::Bool(b) => SqlValue::Integer(i64::from(*b)),
        Value::Number(n) => match n.as_i64() {
            Some(i) => SqlValue::Integer(i),
            None => SqlValue::Real(n.as_f64().unwrap_or_default()),
        },
        Value::String(s) => SqlValue::Text(s.clone()),
        other => return format_error(format!("Unerwarteter Wert in der Exportdatei: {other}")),
    })
}

/// Recreate a dataset from an export in an empty database (it gets a new dataset id).
pub fn restore(conn: &mut Connection, data: &Value) -> Result<(), ExportError> {
    validate(data)?;
    if db::schema_version(conn)? != 0 {
        return format_error("Die Zieldatenbank ist nicht leer.");
    }
    let target = data
        .get("schema_version")
        .and_then(Value::as_i64)
        .and_then(|s| u32::try_from(s).ok())
        .unwrap_or(1);
    db::migrate_to(conn, target)?;
    let known: Vec<String> = db::table_names(conn)?.into_iter().filter(|t| t != "meta").collect();
    let empty = Map::new();
    let tables = data.get("tables").and_then(Value::as_object).unwrap_or(&empty);
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    tx.pragma_update(None, "defer_foreign_keys", "ON")?;
    for (name, rows) in tables {
        if !known.contains(name) {
            return format_error(format!("Unbekannte Tabelle „{name}“ in der Exportdatei."));
        }
        let Some(rows) = rows.as_array().filter(|r| !r.is_empty()) else {
            continue;
        };
        let allowed = db::columns(&tx, name)?;
        let Some(first) = rows[0].as_object() else {
            return format_error(format!("Ungültige Zeile in „{name}“."));
        };
        let cols: Vec<&String> = first.keys().collect();
        let mut unknown: Vec<&String> = cols.iter().copied().filter(|c| !allowed.contains(c)).collect();
        if !unknown.is_empty() {
            unknown.sort();
            return format_error(format!("Unbekannte Spalten in „{name}“: {unknown:?}"));
        }
        let placeholders = vec!["?"; cols.len()].join(", ");
        let names: Vec<&str> = cols.iter().map(|c| c.as_str()).collect();
        let mut stmt = tx.prepare(&format!(
            "INSERT INTO {name} ({}) VALUES ({placeholders})",
            names.join(", ")
        ))?;
        for row in rows {
            let Some(row) = row.as_object() else {
                return format_error(format!("Ungültige Zeile in „{name}“."));
            };
            let values = cols
                .iter()
                .map(|c| sql_value(row.get(*c).unwrap_or(&Value::Null)))
                .collect::<Result<Vec<_>, _>>()?;
            stmt.execute(rusqlite::params_from_iter(values))?;
        }
    }
    set_meta(&tx, "app_id", Some(APP_ID))?;
    set_meta(&tx, "dataset_id", Some(&new_id()))?;
    set_meta(&tx, "created_at", Some(Timestamp::now().as_str()))?;
    set_meta(&tx, "generation", Some(""))?;
    let from = |key: &str| data.get(key).and_then(Value::as_str).unwrap_or("None").to_owned();
    set_meta(
        &tx,
        "restored_from",
        Some(&format!("{}@{}", from("dataset_id"), from("generation"))),
    )?;
    tx.commit()?;
    db::migrate(conn)?;
    Ok(())
}
