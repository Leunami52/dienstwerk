//! SQLite access: connection settings, explicit transactions, schema migrations, sync bookkeeping (`meta`).
//!
//! Mirrors `dienstwerk/db/connection.py`, `migrate.py` and `schema.py` of the Python version exactly, so both
//! versions can work on the same files.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

use crate::migrations::{MIGRATIONS, SCHEMA_VERSION};

/// Errors of the database layer.
#[derive(Debug, thiserror::Error)]
pub enum DbError {
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    #[error(
        "Der Datenbestand hat Schema-Version {found}, diese Programmversion kennt nur bis {supported}. \
         Bitte Dienstwerk aktualisieren."
    )]
    SchemaTooNew { found: u32, supported: u32 },
    #[error("Migration {number}: {broken} ungültige Verweise – nichts geändert.")]
    BrokenReferences { number: u32, broken: usize },
    #[error("Ungültige Schema-Version {0} in der Datenbank.")]
    InvalidVersion(i64),
}

pub type Result<T, E = DbError> = std::result::Result<T, E>;

/// Open a database. Foreign keys are enforced; rollback-journal mode (never WAL), so that a closed database is
/// always exactly one file – required for copying it into the synced folder.
pub fn connect(path: &Path) -> Result<Connection> {
    let conn = Connection::open(path)?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.pragma_update(None, "journal_mode", "DELETE")?;
    Ok(conn)
}

/// Run `f` inside `BEGIN IMMEDIATE … COMMIT`; any error rolls back.
pub fn transaction<T, E>(
    conn: &mut Connection,
    f: impl FnOnce(&rusqlite::Transaction<'_>) -> Result<T, E>,
) -> Result<T, E>
where
    E: From<rusqlite::Error>,
{
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let value = f(&tx)?; // dropping `tx` on error rolls back
    tx.commit()?;
    Ok(value)
}

/// `PRAGMA user_version`.
pub fn schema_version(conn: &Connection) -> Result<u32> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    u32::try_from(version).map_err(|_| DbError::InvalidVersion(version))
}

/// Apply all pending migrations, each in its own transaction. Returns the numbers applied.
///
/// A migration starting with `-- migrate: foreign_keys=off` rebuilds a table: it runs with foreign-key
/// enforcement switched off (only possible outside a transaction, SQLite's 12-step procedure) and must pass
/// `PRAGMA foreign_key_check` before it is committed.
pub fn migrate(conn: &Connection) -> Result<Vec<u32>> {
    migrate_to(conn, SCHEMA_VERSION)
}

/// Like [`migrate`], but only up to `target` (used to build databases of older versions in tests).
pub fn migrate_to(conn: &Connection, target: u32) -> Result<Vec<u32>> {
    let current = schema_version(conn)?;
    if current > SCHEMA_VERSION {
        return Err(DbError::SchemaTooNew {
            found: current,
            supported: SCHEMA_VERSION,
        });
    }
    let mut applied = Vec::new();
    for m in MIGRATIONS.iter().filter(|m| m.number > current && m.number <= target) {
        let rebuild = m.needs_foreign_keys_off();
        let fk_before: bool = conn.query_row("PRAGMA foreign_keys", [], |r| r.get(0))?;
        if rebuild {
            conn.pragma_update(None, "foreign_keys", "OFF")?;
        }
        let outcome = apply_one(conn, m.number, m.sql, rebuild);
        if outcome.is_err() && !conn.is_autocommit() {
            conn.execute_batch("ROLLBACK")?;
        }
        if rebuild {
            conn.pragma_update(None, "foreign_keys", if fk_before { "ON" } else { "OFF" })?;
        }
        outcome?;
        applied.push(m.number);
    }
    Ok(applied)
}

fn apply_one(conn: &Connection, number: u32, sql: &str, check_references: bool) -> Result<()> {
    conn.execute_batch(&format!("BEGIN IMMEDIATE;\n{sql}\nPRAGMA user_version = {number};"))?;
    if check_references {
        let broken = conn
            .prepare("PRAGMA foreign_key_check")?
            .query_map([], |_| Ok(()))?
            .count();
        if broken > 0 {
            return Err(DbError::BrokenReferences { number, broken });
        }
    }
    conn.execute_batch("COMMIT")?;
    Ok(())
}

// ---------------------------------------------------------------- table metadata (merge, export, restore)

/// A synced table and its primary key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Table {
    pub name: &'static str,
    pub pk: &'static [&'static str],
}

/// Parents before children. `meta` is deliberately absent: it is per-copy sync bookkeeping.
pub const TABLES: &[Table] = &[
    Table {
        name: "setting",
        pk: &["key"],
    },
    Table {
        name: "payer",
        pk: &["id"],
    },
    Table {
        name: "venue",
        pk: &["id"],
    },
    Table {
        name: "payment",
        pk: &["id"],
    },
    Table {
        name: "service",
        pk: &["id"],
    },
    Table {
        name: "pay_request",
        pk: &["id"],
    },
    Table {
        name: "request_item",
        pk: &["request_id", "service_id"],
    },
    Table {
        name: "checkout",
        pk: &["id"],
    },
    Table {
        name: "checkout_item",
        pk: &["checkout_id", "service_id"],
    },
    Table {
        name: "merge_log",
        pk: &["id"],
    },
    Table {
        name: "generation_log",
        pk: &["id"],
    },
];

/// Column names of a table, in schema order.
pub fn columns(conn: &Connection, table: &str) -> Result<Vec<String>> {
    let mut stmt = conn.prepare("SELECT name FROM pragma_table_info(?1)")?;
    let names = stmt
        .query_map([table], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(names)
}

/// Names of all tables in the database.
pub fn table_names(conn: &Connection) -> Result<Vec<String>> {
    let mut stmt = conn.prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")?;
    let names = stmt.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    Ok(names)
}

/// A value of the per-copy `meta` table (dataset id, generation, …).
pub fn get_meta(conn: &Connection, key: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
        .optional()?)
}

pub fn set_meta(conn: &Connection, key: &str, value: Option<&str>) -> Result<()> {
    conn.execute(
        "INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        params![key, value.unwrap_or("")],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn memory() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "foreign_keys", "ON").unwrap();
        conn
    }

    #[test]
    fn migrates_an_empty_database_to_the_current_schema() {
        let conn = memory();
        assert_eq!(migrate(&conn).unwrap(), (1..=SCHEMA_VERSION).collect::<Vec<u32>>());
        assert_eq!(schema_version(&conn).unwrap(), SCHEMA_VERSION);
        assert_eq!(migrate(&conn).unwrap(), Vec::<u32>::new());
        let fk: bool = conn.query_row("PRAGMA foreign_keys", [], |r| r.get(0)).unwrap();
        assert!(fk, "foreign keys switched back on after the rebuild");
        for t in TABLES {
            assert_ne!(columns(&conn, t.name).unwrap(), Vec::<String>::new(), "{}", t.name);
        }
    }

    #[test]
    fn refuses_a_newer_schema() {
        let conn = memory();
        conn.pragma_update(None, "user_version", SCHEMA_VERSION + 1).unwrap();
        assert!(matches!(
            migrate(&conn),
            Err(DbError::SchemaTooNew { found, supported }) if found == SCHEMA_VERSION + 1 && supported == SCHEMA_VERSION
        ));
    }

    #[test]
    fn schema_6_adds_the_payer_contacts_to_a_1x_database() {
        let conn = memory();
        migrate_to(&conn, crate::migrations::SCHEMA_VERSION_1X).unwrap();
        assert!(!columns(&conn, "payer").unwrap().contains(&"email".to_owned()));
        assert_eq!(migrate(&conn).unwrap(), vec![6]);
        let cols = columns(&conn, "payer").unwrap();
        for c in ["contact_person", "email", "phone", "address", "note"] {
            assert!(cols.contains(&c.to_owned()), "{c}: {cols:?}");
        }
    }

    #[test]
    fn rebuild_with_broken_references_changes_nothing() {
        let conn = memory();
        migrate_to(&conn, 4).unwrap();
        conn.pragma_update(None, "foreign_keys", "OFF").unwrap();
        conn.execute_batch(
            "INSERT INTO pay_request (id, number, payer_id, period, status, origin, created_at, updated_at)
             VALUES ('r', 1, 'no-such-payer', '2026-01', 'draft', 'manual', 'x', 'x');",
        )
        .unwrap();
        conn.pragma_update(None, "foreign_keys", "ON").unwrap();
        assert!(matches!(
            migrate(&conn),
            Err(DbError::BrokenReferences { number: 5, broken: 1 })
        ));
        assert_eq!(schema_version(&conn).unwrap(), 4);
        let fk: bool = conn.query_row("PRAGMA foreign_keys", [], |r| r.get(0)).unwrap();
        assert!(fk);
        assert!(!columns(&conn, "pay_request").unwrap().contains(&"seq".to_owned()));
    }

    #[test]
    fn meta_values() {
        let conn = memory();
        migrate(&conn).unwrap();
        assert_eq!(get_meta(&conn, "dataset_id").unwrap(), None);
        set_meta(&conn, "dataset_id", Some("abc")).unwrap();
        set_meta(&conn, "dataset_id", Some("def")).unwrap();
        set_meta(&conn, "generation", None).unwrap();
        assert_eq!(get_meta(&conn, "dataset_id").unwrap().as_deref(), Some("def"));
        assert_eq!(get_meta(&conn, "generation").unwrap().as_deref(), Some(""));
    }

    #[test]
    fn transaction_rolls_back_on_error() {
        let mut conn = memory();
        migrate(&conn).unwrap();
        let result: Result<()> = transaction(&mut conn, |tx| {
            set_meta(tx, "k", Some("v"))?;
            Err(DbError::InvalidVersion(-1))
        });
        assert!(result.is_err());
        assert_eq!(get_meta(&conn, "k").unwrap(), None);
        transaction(&mut conn, |tx| set_meta(tx, "k", Some("v"))).unwrap();
        assert_eq!(get_meta(&conn, "k").unwrap().as_deref(), Some("v"));
    }
}
