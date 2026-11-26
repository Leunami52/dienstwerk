//! Generic row helpers that maintain ids and timestamps (port of `domain/repo.py`).

use rusqlite::Connection;
use rusqlite::types::Value;

use super::Result;
use crate::db;
use crate::types::{Timestamp, new_id};

/// Column values for [`insert`] / [`update`].
pub type Values = Vec<(&'static str, Value)>;

/// Build [`Values`] from anything that can be stored: `values![("number", 3_i64), ("note", "text")]`.
#[macro_export]
macro_rules! values {
    ($(($column:expr, $value:expr)),* $(,)?) => {
        vec![$(($column, $crate::domain::repo::to_value(&$value))),*]
    };
}

/// The stored form of a value (used by [`values!`]).
pub fn to_value(value: &dyn rusqlite::ToSql) -> Value {
    match value.to_sql() {
        Ok(rusqlite::types::ToSqlOutput::Owned(v)) => v,
        Ok(rusqlite::types::ToSqlOutput::Borrowed(r)) => Value::try_from(r).unwrap_or(Value::Null),
        // Only custom types can fail here, and ours never do.
        _ => Value::Null,
    }
}

/// Insert a row; `id`, `created_at` and `updated_at` are filled in when the table has them and they're not given.
/// Returns the id (if the table has one).
pub fn insert(conn: &Connection, table: &str, values: Values) -> Result<Option<String>> {
    let cols = db::columns(conn, table)?;
    let mut row = values;
    let now = Timestamp::now();
    let has = |row: &Values, c: &str| row.iter().any(|(k, _)| *k == c);
    if cols.iter().any(|c| c == "id") && !has(&row, "id") {
        row.push(("id", Value::Text(new_id())));
    }
    for meta in ["created_at", "updated_at"] {
        if cols.iter().any(|c| c == meta) && !has(&row, meta) {
            row.push((meta, Value::from(now.clone())));
        }
    }
    let names: Vec<&str> = row.iter().map(|(k, _)| *k).collect();
    let placeholders = vec!["?"; row.len()].join(", ");
    conn.execute(
        &format!("INSERT INTO {table} ({}) VALUES ({placeholders})", names.join(", ")),
        rusqlite::params_from_iter(row.iter().map(|(_, v)| v)),
    )?;
    Ok(row.into_iter().find(|(k, _)| *k == "id").and_then(|(_, v)| match v {
        Value::Text(id) => Some(id),
        _ => None,
    }))
}

/// Update columns of a row by id; `updated_at` is set to now.
pub fn update(conn: &Connection, table: &str, id: &str, values: Values) -> Result<()> {
    let mut row = values;
    row.retain(|(k, _)| *k != "updated_at");
    row.push(("updated_at", Value::from(Timestamp::now())));
    let assignments: Vec<String> = row.iter().map(|(k, _)| format!("{k} = ?")).collect();
    let mut params: Vec<Value> = row.into_iter().map(|(_, v)| v).collect();
    params.push(Value::Text(id.to_owned()));
    conn.execute(
        &format!("UPDATE {table} SET {} WHERE id = ?", assignments.join(", ")),
        rusqlite::params_from_iter(params),
    )?;
    Ok(())
}

pub fn soft_delete(conn: &Connection, table: &str, id: &str) -> Result<()> {
    update(conn, table, id, vec![("deleted_at", Value::from(Timestamp::now()))])
}

/// Next running number; soft-deleted rows count too, so numbers are never reused.
pub fn next_number(conn: &Connection, table: &str) -> Result<i64> {
    Ok(
        conn.query_row(&format!("SELECT COALESCE(MAX(number), 0) + 1 FROM {table}"), [], |r| {
            r.get(0)
        })?,
    )
}
