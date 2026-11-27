//! CSV import (port of tests/test_import.py and the import parts of test_cash.py), JSON/CSV round trips
//! (test_roundtrip.py), byte-identical JSON export and lossless restore of every released export.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::doc_markdown,
    clippy::assert_is_empty
)] // test code

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use dienstwerk_core::db::{self, TABLES};
use dienstwerk_core::domain::{rules, settings};
use dienstwerk_core::io::csv_import::{ImportReport, import_csv};
use dienstwerk_core::io::{csv_export, json_export};
use dienstwerk_core::sync::store::{Device, Store};
use dienstwerk_core::types::{Cents, Date};
use pretty_assertions::assert_eq;
use rusqlite::Connection;
use serde_json::{Value, json};

const GUIDE_EXAMPLE: &str = "\
nr;date;time;venue;fee;requested;paid_on;payment_method;payment_ref;note
1;06.01.2025;09:30;Eidenberg;;12.02.2025;03.03.2025;bank;;Hl. Drei Könige
2;19.01.2025;8:45;Musterort;;12.02.2025;03.03.2025;bank;;
3;02.02.2025;10:00;Musterort;0;;;;;\"Probe; unbezahlt\"
4;16.03.2025;09:30;Eidenberg;25;x;;;;Firmung
5;20.04.2025;05:30;Eidenberg;;;;;;Osternacht
";

const TODAY: &str = "2026-11-26";

fn db() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    db::migrate(&conn).unwrap();
    conn
}

struct Files(tempfile::TempDir);

impl Files {
    fn new() -> Files {
        Files(tempfile::tempdir().unwrap())
    }

    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.path().join(name);
        std::fs::write(&path, text).unwrap();
        path
    }
}

fn import(conn: &Connection, services: &Path, venues: Option<&Path>, auto: bool) -> ImportReport {
    import_csv(conn, services, venues, auto, false, Date::parse_iso(TODAY).unwrap()).unwrap()
}

fn statuses(conn: &Connection) -> BTreeMap<i64, String> {
    conn.prepare("SELECT number, status FROM v_service")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn count(conn: &Connection, sql: &str) -> i64 {
    conn.query_row(sql, [], |r| r.get(0)).unwrap()
}

fn messages(issues: &[dienstwerk_core::io::csv_import::Issue]) -> String {
    issues.iter().map(|i| i.message.clone()).collect::<Vec<_>>().join(" | ")
}

// ---------------------------------------------------------------- import

#[test]
fn guide_example() {
    let (conn, f) = (db(), Files::new());
    let report = import(&conn, &f.write("services.csv", GUIDE_EXAMPLE), None, true);
    assert!(report.ok(), "{:?}", report.errors);
    assert_eq!(
        statuses(&conn),
        BTreeMap::from([
            (1, "paid".into()),
            (2, "paid".into()),
            (3, "settled".into()),
            (4, "requested".into()),
            (5, "open".into())
        ])
    );
    assert_eq!(
        (
            report.services,
            report.venues_created,
            report.payers_created,
            report.requests,
            report.payments
        ),
        (5, 2, 2, 3, 2)
    );
    let amounts: Vec<i64> = conn
        .prepare("SELECT amount_cents FROM payment")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(amounts, [2000, 2000]);
    let (note, time): (String, String) = conn
        .query_row("SELECT note, start_time FROM service WHERE number = 3", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert_eq!((note.as_str(), time.as_str()), ("Probe; unbezahlt", "10:00"));
    assert_eq!(count(&conn, "SELECT fee_cents FROM service WHERE number = 4"), 2500);
    let (period, submitted): (String, Option<String>) = conn
        .query_row(
            "SELECT r.period, r.submitted_on FROM pay_request r JOIN request_item i ON i.request_id = r.id \
             JOIN service s ON s.id = i.service_id WHERE s.number = 4",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((period.as_str(), submitted), ("2025-03", None));
}

#[test]
fn dry_run_writes_nothing() {
    let (conn, f) = (db(), Files::new());
    let report = import_csv(
        &conn,
        &f.write("s.csv", GUIDE_EXAMPLE),
        None,
        true,
        true,
        Date::parse_iso(TODAY).unwrap(),
    )
    .unwrap();
    assert!(report.ok() && report.services == 5);
    assert_eq!(
        (
            count(&conn, "SELECT COUNT(*) FROM service"),
            count(&conn, "SELECT COUNT(*) FROM venue")
        ),
        (0, 0)
    );
}

#[test]
fn unknown_venue_without_auto_venues() {
    let (conn, f) = (db(), Files::new());
    let report = import(&conn, &f.write("s.csv", GUIDE_EXAMPLE), None, false);
    assert!(!report.ok());
    assert!(
        report
            .errors
            .iter()
            .any(|e| e.to_string().contains("Unbekannter Ort „Eidenberg“ (Zeilen 2, 5, 6)")),
        "{:?}",
        report.errors
    );
    assert_eq!(count(&conn, "SELECT COUNT(*) FROM service"), 0);
}

#[test]
fn errors_are_reported_with_line_numbers() {
    let (conn, f) = (db(), Files::new());
    let text = "nr;date;venue;fee;time\n1;31.02.2025;A;;\n1;01.03.2025;A;zwanzig;\n2;01.03.2025;A;;25:00\n";
    let report = import(&conn, &f.write("s.csv", text), None, true);
    let found: Vec<(Option<u64>, Option<String>)> = report.errors.iter().map(|e| (e.line, e.column.clone())).collect();
    for expected in [(2, "date"), (3, "nr"), (3, "fee"), (4, "time")] {
        assert!(
            found.contains(&(Some(expected.0), Some(expected.1.to_owned()))),
            "{expected:?} in {found:?}"
        );
    }
    assert_eq!(count(&conn, "SELECT COUNT(*) FROM service"), 0);
}

#[test]
fn unknown_column_and_missing_required() {
    let (conn, f) = (db(), Files::new());
    let report = import(
        &conn,
        &f.write("s.csv", "nr;datum;kirche\n1;01.01.2025;A\n"),
        None,
        false,
    );
    let columns: Vec<String> = report.errors.iter().filter_map(|e| e.column.clone()).collect();
    assert!(
        columns.contains(&"kirche".to_owned()) && columns.contains(&"venue".to_owned()),
        "{columns:?}"
    );
}

#[test]
fn german_headers_and_comma_separator() {
    let (conn, f) = (db(), Files::new());
    let text = "Nr,Datum,Beginn,Ort,Betrag,Bezahlt am,Zahlungsart,Notiz\n7,1.5.2025,9.30,Eidenberg,\"20,00\",x,bar,\"Mai, Andacht\"\n";
    let report = import(&conn, &f.write("s.csv", text), None, true);
    assert!(report.ok(), "{:?}", report.errors);
    let row: (i64, String, String, Option<String>, String) = conn
        .query_row(
            "SELECT number, start_time, note, paid_on, payment_method FROM v_service",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .unwrap();
    assert_eq!(row, (7, "09:30".into(), "Mai, Andacht".into(), None, "cash".into()));
}

#[test]
fn venues_csv_and_payer_hierarchy() {
    let (conn, f) = (db(), Files::new());
    let venues = f.write(
        "venues.csv",
        "venue;payer;payer_name;parent_payer;fee;time\nSt. Anna;Nordtal;Pfarrteilgemeinde Nordtal;Pfarre Großtal;25;10:00\nKapelle Nordtal;Nordtal;;;;\n",
    );
    let services = f.write(
        "services.csv",
        "nr;date;venue\n1;01.06.2025;St. Anna\n2;02.06.2025;Kapelle Nordtal\n",
    );
    let report = import(&conn, &services, Some(&venues), false);
    assert!(report.ok(), "{:?}", report.errors);
    assert_eq!(report.payers_created, 2);
    let fees: Vec<(i64, i64, String)> = conn
        .prepare("SELECT number, fee_cents, payer_short FROM v_service ORDER BY number")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(fees, [(1, 2500, "Nordtal".into()), (2, 2000, "Nordtal".into())]);
    let parent: String = conn
        .query_row(
            "SELECT pp.short_name FROM payer p JOIN payer pp ON pp.id = p.parent_id WHERE p.short_name = 'Nordtal'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(parent, "Pfarre Großtal");
}

#[test]
fn payment_and_request_groups() {
    let (conn, f) = (db(), Files::new());
    let text = "nr;date;venue;paid_on;payment_group\n1;01.06.2025;A;01.08.2025;P1\n2;02.06.2025;B;01.08.2025;P1\n3;03.06.2025;B;01.08.2025;\n";
    assert!(import(&conn, &f.write("s.csv", text), None, true).ok());
    let payments: Vec<(i64, bool)> = conn
        .prepare("SELECT amount_cents, payer_id IS NULL FROM payment ORDER BY amount_cents")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(payments, [(2000, false), (4000, true)]);

    let (conn, f) = (db(), Files::new());
    let text = "nr;date;venue;paid_on;payment_group\n1;01.06.2025;A;01.08.2025;P1\n2;02.06.2025;A;02.08.2025;P1\n";
    assert!(
        messages(&import(&conn, &f.write("s.csv", text), None, true).errors).contains("unterschiedliche Zahlungsdaten")
    );

    let (conn, f) = (db(), Files::new());
    let text = "nr;date;venue;requested;request_group\n1;01.06.2025;A;01.07.2025;1\n2;08.06.2025;A;01.07.2025;2\n3;15.06.2025;A;01.07.2025;2\n";
    let report = import(&conn, &f.write("s.csv", text), None, true);
    assert!(report.ok() && report.requests == 2);
}

#[test]
fn second_import_continues_and_rejects_existing_numbers() {
    let (conn, f) = (db(), Files::new());
    assert!(import(&conn, &f.write("a.csv", "nr;date;venue\n1;01.01.2025;A\n"), None, true).ok());
    let again = import(
        &conn,
        &f.write("b.csv", "nr;date;venue\n1;02.01.2025;A\n2;03.01.2025;A\n"),
        None,
        false,
    );
    assert!(messages(&again.errors).contains("existiert bereits"));
    let more = import(&conn, &f.write("c.csv", "nr;date;venue\n2;03.01.2025;A\n"), None, false);
    assert!(more.ok() && more.venues_created == 0);
}

#[test]
fn warnings_for_day_limit_and_zero_fee_details() {
    let (conn, f) = (db(), Files::new());
    let text = "nr;date;time;venue;fee;paid_on\n1;01.06.2025;09:00;A;;\n2;01.06.2025;18:00;A;;\n3;01.06.2025;10:00;B;;\n4;02.06.2025;10:00;A;0;x\n";
    let report = import(&conn, &f.write("s.csv", text), None, true);
    assert!(report.ok());
    let m = messages(&report.warnings);
    assert!(
        m.contains("Tageslimit") && m.contains("(A)") && m.contains("Betrag 0 €"),
        "{m}"
    );
    assert!(!m.contains("(B)"));

    let (conn, f) = (db(), Files::new());
    settings::set(&conn, "limit_scope", &json!("total")).unwrap();
    let report = import(
        &conn,
        &f.write(
            "s.csv",
            "nr;date;time;venue\n1;01.06.2025;09:00;A\n2;01.06.2025;10:00;B\n",
        ),
        None,
        true,
    );
    let m = messages(&report.warnings);
    assert!(m.contains("Tageslimit") && m.contains("pro Tag sind"), "{m}");
}

#[test]
fn not_utf8_and_shipped_templates() {
    let (conn, f) = (db(), Files::new());
    let path = f.0.path().join("s.csv");
    std::fs::write(&path, b"nr;date;venue\n1;01.01.2025;Gro\xdftal\n").unwrap();
    assert!(messages(&import(&conn, &path, None, true).errors).contains("UTF-8"));
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../csv-templates");
    let report = import_csv(
        &conn,
        &root.join("services.csv"),
        Some(&root.join("venues.csv")),
        false,
        true,
        Date::parse_iso(TODAY).unwrap(),
    )
    .unwrap();
    assert!(report.ok(), "{:?}", report.errors);
}

#[test]
fn cash_settlement_on_import() {
    let (conn, f) = (db(), Files::new());
    let venues = f.write("venues.csv", "venue;settlement\nEidenberg;formular\nFriedhof;bar\n");
    let services = f.write(
        "services.csv",
        "nr;date;venue;settlement;requested;paid_on\n1;20.04.2025;Eidenberg;;;\n2;20.04.2025;Eidenberg;bar;x;20.04.2025\n3;21.04.2025;Friedhof;;;\n",
    );
    let report = import(&conn, &services, Some(&venues), false);
    assert!(report.ok(), "{:?}", report.errors);
    let settlements: BTreeMap<i64, String> = conn
        .prepare("SELECT number, settlement FROM service")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(
        settlements,
        BTreeMap::from([(1, "form".into()), (2, "cash".into()), (3, "cash".into())])
    );
    let m = messages(&report.warnings);
    assert!(!m.contains("Tageslimit") && m.contains("angefordert“ wird ignoriert"));
    assert_eq!(report.requests, 0);
    let exported = csv_export::services_csv(&conn).unwrap();
    let lines: Vec<&str> = exported.lines().collect();
    assert_eq!(
        (lines[0].split(';').nth(6), lines[2].split(';').nth(6)),
        (Some("settlement"), Some("bar"))
    );

    let (conn, f) = (db(), Files::new());
    let csv = f.write(
        "s.csv",
        "nr;date;time;venue;fee;abrechnung;bezahlt_am;zahlungsart\n1;14.06.2025;10:00;Eidenberg;;;14.06.2025;bar\n2;14.06.2025;14:00;Eidenberg;50;bar;14.06.2025;bar\n",
    );
    let report = import(&conn, &csv, None, true);
    assert!(
        report.ok() && report.warnings.is_empty() && report.payments == 2,
        "{:?}",
        report.warnings
    );
    assert_eq!(rules::year_totals(&conn).unwrap()["2025"], (Cents(2000), Cents(2000)));

    let (conn, f) = (db(), Files::new());
    let report = import(
        &conn,
        &f.write("s.csv", "nr;date;venue;abrechnung\n1;01.01.2025;A;scheck\n"),
        None,
        true,
    );
    assert!(report.errors.iter().any(|e| e.column.as_deref() == Some("settlement")));
}

// ---------------------------------------------------------------- round trips

const PROJECTION: &str = "SELECT number, date, start_time, venue_name, fee_cents, payer_short, settlement, status, requested_on, \
    paid_on, payment_method, payment_reference, note FROM v_service ORDER BY number";

fn projection(conn: &Connection) -> Vec<Vec<Value>> {
    let mut stmt = conn.prepare(PROJECTION).unwrap();
    let n = stmt.column_count();
    stmt.query_map([], |r| {
        (0..n)
            .map(|i| {
                Ok(match r.get_ref(i)? {
                    rusqlite::types::ValueRef::Null => Value::Null,
                    rusqlite::types::ValueRef::Integer(v) => json!(v),
                    rusqlite::types::ValueRef::Text(t) => json!(String::from_utf8_lossy(t)),
                    other => json!(format!("{other:?}")),
                })
            })
            .collect::<rusqlite::Result<Vec<_>>>()
    })
    .unwrap()
    .map(Result::unwrap)
    .collect()
}

#[test]
fn json_export_restores_every_row() {
    let (conn, f) = (db(), Files::new());
    assert!(import(&conn, &f.write("s.csv", GUIDE_EXAMPLE), None, true).ok());
    let data = json_export::build(&conn).unwrap();
    let mut target = db::connect(&f.0.path().join("restored.sqlite")).unwrap();
    json_export::restore(&mut target, &data).unwrap();
    for t in TABLES {
        let order = t.pk.join(", ");
        let dump = |c: &Connection| -> String {
            let mut stmt = c
                .prepare(&format!("SELECT * FROM {} ORDER BY {order}", t.name))
                .unwrap();
            let n = stmt.column_count();
            let rows: Vec<String> = stmt
                .query_map([], |r| {
                    Ok((0..n)
                        .map(|i| format!("{:?}", r.get_ref(i).unwrap()))
                        .collect::<Vec<_>>()
                        .join("|"))
                })
                .unwrap()
                .map(Result::unwrap)
                .collect();
            rows.join("\n")
        };
        assert_eq!(dump(&conn), dump(&target), "{}", t.name);
    }
    assert!(
        json_export::restore(&mut target, &data)
            .unwrap_err()
            .to_string()
            .contains("nicht leer")
    );
}

#[test]
fn csv_export_reimports_to_the_same_services() {
    let (conn, f) = (db(), Files::new());
    assert!(import(&conn, &f.write("s.csv", GUIDE_EXAMPLE), None, true).ok());
    let services = f.write("export-services.csv", &csv_export::services_csv(&conn).unwrap());
    let venues = f.write("export-venues.csv", &csv_export::venues_csv(&conn).unwrap());
    let target = db();
    let report = import(&target, &services, Some(&venues), false);
    assert!(report.ok(), "{:?}", report.errors);
    assert_eq!(projection(&conn), projection(&target));
    assert_eq!((report.requests, report.payments), (3, 2));
}

// ---------------------------------------------------------------- compatibility with the Python version

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures")
}

#[test]
fn json_export_is_byte_identical_to_pythons() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v5.sqlite");
    std::fs::copy(fixtures().join("schema_v5.sqlite"), &path).unwrap();
    let conn = db::connect(&path).unwrap();
    let python = std::fs::read_to_string(fixtures().join("export_v5.json")).unwrap();
    let rust = json_export::dumps(&conn).unwrap();
    let neutral = |text: &str| -> String {
        text.lines()
            .map(|l| {
                if l.starts_with(" \"app_version\"") {
                    " \"app_version\": …,"
                } else {
                    l
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert_eq!(neutral(&rust), neutral(&python));
    assert!(rust.ends_with("}\n"));
}

#[test]
fn every_released_export_restores_losslessly() {
    let dir = tempfile::tempdir().unwrap();
    let released = (3..=dienstwerk_core::migrations::SCHEMA_VERSION)
        .filter(|v| fixtures().join(format!("export_v{v}.json")).is_file())
        .collect::<Vec<u32>>();
    assert!(
        released.contains(&dienstwerk_core::migrations::SCHEMA_VERSION_1X),
        "{released:?}"
    );
    for version in released {
        let expected: Value = serde_json::from_str(
            &std::fs::read_to_string(fixtures().join(format!("expected_v{version}.json"))).unwrap(),
        )
        .unwrap();
        let data = json_export::load(&fixtures().join(format!("export_v{version}.json"))).unwrap();
        let mut conn = db::connect(&dir.path().join(format!("restored{version}.sqlite"))).unwrap();
        json_export::restore(&mut conn, &data).unwrap();
        assert_eq!(
            db::schema_version(&conn).unwrap(),
            dienstwerk_core::migrations::SCHEMA_VERSION
        );
        let services: Vec<Value> = conn
            .prepare("SELECT number, date, start_time, venue_name, payer_short, fee_cents, status, requested_on, paid_on, note FROM v_service ORDER BY number")
            .unwrap()
            .query_map([], |r| {
                Ok(json!([
                    r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?, r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?, r.get::<_, i64>(5)?, r.get::<_, String>(6)?, r.get::<_, Option<String>>(7)?,
                    r.get::<_, Option<String>>(8)?, r.get::<_, Option<String>>(9)?
                ]))
            })
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(Value::Array(services), expected["services"], "export v{version}");
    }
}

#[test]
fn publishing_writes_the_exports_and_restore_creates_a_dataset() {
    let dir = tempfile::tempdir().unwrap();
    let device = Device {
        id: "a".into(),
        name: "a".into(),
    };
    let data = json_export::load(&fixtures().join("export_v5.json")).unwrap();
    let mut store = Store::new(dir.path().join("Sync"), dir.path().join("state"), device).unwrap();
    store.restore(&data).unwrap();
    for name in ["dienstwerk.json", "services.csv", "venues.csv"] {
        assert!(dir.path().join("Sync/export").join(name).is_file(), "{name}");
    }
    let exported = std::fs::read_to_string(dir.path().join("Sync/export/services.csv")).unwrap();
    assert!(exported.starts_with("nr;date;time;venue;fee;payer;settlement"));
    assert!(store.restore(&data).is_err(), "folder not empty any more");
}
