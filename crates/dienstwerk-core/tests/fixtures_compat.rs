//! Conformance with Dienstwerk 1.x: the frozen sample database of every released schema version (written by the
//! Python version) opens, migrates losslessly and reads into the typed models (ROADMAP.md B2).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code: failing loudly is the point

use std::path::{Path, PathBuf};

use dienstwerk_core::db::{self, TABLES};
use dienstwerk_core::migrations::{SCHEMA_VERSION, SCHEMA_VERSION_1X};
use dienstwerk_core::model::{
    Checkout, CheckoutItem, GenerationLog, MergeLog, PayRequest, Payer, Payment, RequestItem, Service, ServiceView,
    Setting, Venue, load_all,
};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures")
}

fn versions() -> Vec<u32> {
    let mut found: Vec<u32> = std::fs::read_dir(fixtures())
        .unwrap()
        .filter_map(|e| {
            let name = e.unwrap().file_name().to_string_lossy().into_owned();
            name.strip_prefix("schema_v")?.strip_suffix(".sqlite")?.parse().ok()
        })
        .collect();
    found.sort_unstable();
    found
}

fn expected(version: u32) -> Value {
    let text = std::fs::read_to_string(fixtures().join(format!("expected_v{version}.json"))).unwrap();
    serde_json::from_str(&text).unwrap()
}

/// A copy of the frozen database (the fixture itself must never change).
fn copy_of(version: u32, dir: &Path) -> PathBuf {
    let path = dir.join(format!("v{version}.sqlite"));
    std::fs::copy(fixtures().join(format!("schema_v{version}.sqlite")), &path).unwrap();
    path
}

/// The service list in the shape `make_fixture.py` recorded it.
fn services_as_recorded(conn: &rusqlite::Connection) -> Value {
    let rows: Vec<Value> = ServiceView::all(conn)
        .unwrap()
        .into_iter()
        .map(|s| {
            json!([
                s.number,
                s.date.iso(),
                s.start_time.map(|t| t.text()),
                s.venue_name,
                s.payer_short,
                s.fee.0,
                s.status.as_str(),
                s.requested_on.map(|d| d.iso()),
                s.paid_on.map(|d| d.iso()),
                s.note,
            ])
        })
        .collect();
    Value::Array(rows)
}

fn schema_sql(conn: &rusqlite::Connection) -> Vec<(String, String, Option<String>)> {
    let mut stmt = conn
        .prepare("SELECT type, name, sql FROM sqlite_master WHERE name NOT LIKE 'sqlite_%' ORDER BY type, name")
        .unwrap();
    stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[test]
fn there_is_a_fixture_for_the_current_schema() {
    assert!(
        versions().contains(&SCHEMA_VERSION_1X),
        "fixture of 1.x's schema missing"
    );
    // Pre-releases (2.0.0-alpha…) may still change their new schema; a release must freeze a sample of it.
    if !dienstwerk_core::VERSION.contains('-') {
        assert!(
            versions().contains(&SCHEMA_VERSION),
            "release {}: freeze tests/fixtures/schema_v{SCHEMA_VERSION}.sqlite first",
            dienstwerk_core::VERSION
        );
    }
}

fn newest_fixture() -> u32 {
    *versions().last().unwrap()
}

#[test]
fn every_released_database_migrates_losslessly() {
    let dir = tempfile::tempdir().unwrap();
    for version in versions() {
        let expected = expected(version);
        let conn = db::connect(&copy_of(version, dir.path())).unwrap();
        assert_eq!(db::schema_version(&conn).unwrap(), version);
        let applied = db::migrate(&conn).unwrap();
        assert_eq!(
            applied,
            ((version + 1)..=SCHEMA_VERSION).collect::<Vec<_>>(),
            "v{version}"
        );
        let integrity: String = conn.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap();
        assert_eq!(integrity, "ok", "v{version}");
        assert_eq!(
            conn.prepare("PRAGMA foreign_key_check")
                .unwrap()
                .query_map([], |_| Ok(()))
                .unwrap()
                .count(),
            0
        );

        assert_eq!(
            services_as_recorded(&conn),
            expected["services"],
            "services of v{version}"
        );
        for (table, count) in expected["counts"].as_object().unwrap() {
            let n: i64 = conn
                .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
                .unwrap();
            assert_eq!(json!(n), *count, "{table} in v{version}");
        }
    }
}

#[test]
fn every_stored_value_reads_into_the_typed_models() {
    let dir = tempfile::tempdir().unwrap();
    for version in versions() {
        let conn = db::connect(&copy_of(version, dir.path())).unwrap();
        db::migrate(&conn).unwrap();
        let counts = [
            load_all::<Setting>(&conn).unwrap().len(),
            load_all::<Payer>(&conn).unwrap().len(),
            load_all::<Venue>(&conn).unwrap().len(),
            load_all::<Payment>(&conn).unwrap().len(),
            load_all::<Service>(&conn).unwrap().len(),
            load_all::<PayRequest>(&conn).unwrap().len(),
            load_all::<RequestItem>(&conn).unwrap().len(),
            load_all::<Checkout>(&conn).unwrap().len(),
            load_all::<CheckoutItem>(&conn).unwrap().len(),
            load_all::<MergeLog>(&conn).unwrap().len(),
            load_all::<GenerationLog>(&conn).unwrap().len(),
        ];
        assert!(
            counts.iter().all(|&n| n > 0),
            "every table has sample rows in v{version}: {counts:?}"
        );
        for table in TABLES {
            assert_ne!(db::columns(&conn, table.name).unwrap(), Vec::<String>::new());
        }
    }
}

#[test]
fn rust_migrations_produce_exactly_the_schema_python_writes() {
    let dir = tempfile::tempdir().unwrap();
    // up to 1.x's schema: identical to what Python's migrate() created
    let reference = db::connect(&copy_of(SCHEMA_VERSION_1X, dir.path())).unwrap();
    let fresh_1x = db::connect(&dir.path().join("fresh-1x.sqlite")).unwrap();
    db::migrate_to(&fresh_1x, SCHEMA_VERSION_1X).unwrap();
    assert_eq!(schema_sql(&fresh_1x), schema_sql(&reference));
    // beyond (2.0 only): the same schema whichever version a database started from
    let fresh = db::connect(&dir.path().join("fresh.sqlite")).unwrap();
    db::migrate(&fresh).unwrap();
    for version in versions() {
        let conn = db::connect(&copy_of(version, dir.path())).unwrap();
        if version <= SCHEMA_VERSION_1X {
            db::migrate_to(&conn, SCHEMA_VERSION_1X).unwrap();
            assert_eq!(
                schema_sql(&conn),
                schema_sql(&reference),
                "v{version} migrated by Rust to 1.x's schema"
            );
        }
        db::migrate(&conn).unwrap();
        assert_eq!(schema_sql(&conn), schema_sql(&fresh), "v{version} migrated by Rust");
    }
}

#[test]
fn the_newest_sample_contains_all_form_types() {
    let dir = tempfile::tempdir().unwrap();
    let conn = db::connect(&copy_of(newest_fixture(), dir.path())).unwrap();
    let requests = load_all::<PayRequest>(&conn).unwrap();
    let mut types: Vec<&str> = requests.iter().map(|r| r.form_type.as_str()).collect();
    types.sort_unstable();
    types.dedup();
    assert_eq!(types, ["month", "quarter", "twoday"]);
    assert!(requests.iter().any(|r| r.seq == Some(1)));
}
