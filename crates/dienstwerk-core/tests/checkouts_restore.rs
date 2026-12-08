//! Check-outs: planning (delta/full/combined), payload, QR codec, restore – ported from tests/test_checkouts.py
//! (the PDF parts follow with the PDF renderer).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::assert_is_empty,
    clippy::doc_markdown,
    clippy::unnecessary_wraps
)] // test code; `fake_pdf` must match the renderer signature

use std::collections::BTreeMap;
use std::path::Path;

use dienstwerk_core::db;
use dienstwerk_core::domain::checkouts::{self, Created};
use dienstwerk_core::domain::form_rules::{Exceptions, Mode};
use dienstwerk_core::domain::payments::{self, NewPayment};
use dienstwerk_core::domain::services::{self, NewService};
use dienstwerk_core::domain::{DomainError, catalog, repo, requests, restore};
use dienstwerk_core::io::checkout_codec::{self, decode_qr_texts, encode_qr_texts};
use dienstwerk_core::types::{CheckoutChange, CheckoutKind, Date, PaymentMethod, Settlement};
use dienstwerk_core::values;
use rusqlite::Connection;
use serde_json::{Value, json};

const PROJECTION: &str = "SELECT number, date, start_time, venue_name, payer_short, fee_cents, settlement, status, \
     requested_on, paid_on, payment_method, payment_reference, note FROM v_service ORDER BY number";

fn db() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    db::migrate(&conn).unwrap();
    conn
}

fn d(iso: &str) -> Date {
    Date::parse_iso(iso).unwrap()
}

fn projection(conn: &Connection) -> Vec<Vec<Value>> {
    let mut stmt = conn.prepare(PROJECTION).unwrap();
    let n = stmt.column_count();
    stmt.query_map([], |r| {
        (0..n)
            .map(|i| {
                Ok(match r.get_ref(i)? {
                    rusqlite::types::ValueRef::Null => Value::Null,
                    rusqlite::types::ValueRef::Integer(v) => v.into(),
                    v => v.as_str()?.into(),
                })
            })
            .collect()
    })
    .unwrap()
    .map(Result::unwrap)
    .collect()
}

/// Three services (one cash), two of them requested on paper and paid.
fn data(conn: &Connection) -> Vec<String> {
    let a = catalog::ensure_venue(conn, "Eidenberg").unwrap();
    let b = catalog::ensure_venue(conn, "Musterort").unwrap();
    let mk = |date: &str, venue: &str, note: Option<&str>, settlement: Option<Settlement>| {
        services::create_service(
            conn,
            &NewService {
                note,
                settlement,
                ..NewService::new(d(date), venue)
            },
        )
        .unwrap()
    };
    let ids = vec![
        mk("2025-01-06", &a, Some("Dreikönig"), None),
        mk("2025-01-12", &a, None, None),
        mk("2025-01-19", &b, Some("Hochzeit"), Some(Settlement::Cash)),
    ];
    requests::mark_manual(
        conn,
        &ids[..2],
        d("2025-02-01"),
        Exceptions::default(),
        Mode::Auto,
        d("2025-04-01"),
    )
    .unwrap();
    payments::record(
        conn,
        &ids[..2],
        &NewPayment {
            received_on: Some(d("2025-03-01")),
            amount: None,
            method: PaymentMethod::Transfer,
            reference: Some("Ref 1"),
            note: None,
        },
    )
    .unwrap();
    ids
}

fn fake_pdf(_payload: &Value) -> dienstwerk_core::domain::Result<Vec<u8>> {
    Ok(b"%PDF-1.7 test".to_vec())
}

fn create(conn: &Connection, kind: CheckoutKind, dir: &Path, sources: &[String]) -> Created {
    checkouts::create(conn, kind, dir, sources, fake_pdf).unwrap()
}

fn payload_of(dir: &Path, created: &Created) -> Value {
    serde_json::from_str(&std::fs::read_to_string(dir.join(&created.json_file)).unwrap()).unwrap()
}

fn changes(conn: &Connection, kind: CheckoutKind) -> BTreeMap<i64, CheckoutChange> {
    checkouts::plan(conn, kind, &[])
        .unwrap()
        .iter()
        .map(|i| (i.number(), i.change))
        .collect()
}

#[test]
fn delta_then_nothing_then_changes() {
    let (conn, dir) = (db(), tempfile::tempdir().unwrap());
    let ids = data(&conn);
    let first = create(&conn, CheckoutKind::Delta, dir.path(), &[]);
    assert_eq!(first.count, 3);
    assert!(dir.path().join(&first.pdf_file).exists() && dir.path().join(&first.json_file).exists());
    assert!(first.pdf_file.starts_with("checkouts/") && first.pdf_file.contains("/checkout-0001-delta-"));
    match checkouts::create(&conn, CheckoutKind::Delta, dir.path(), &[], fake_pdf) {
        Err(DomainError::Invalid(text)) => assert!(text.contains("nichts geändert")),
        other => panic!("{other:?}"),
    }
    repo::update(&conn, "service", &ids[2], values![("fee_cents", 5000)]).unwrap(); // changed
    repo::soft_delete(&conn, "service", &ids[1]).unwrap(); // removed
    let venue = catalog::ensure_venue(&conn, "Eidenberg").unwrap();
    services::create_service(&conn, &NewService::new(d("2025-02-02"), &venue)).unwrap(); // new
    assert_eq!(
        changes(&conn, CheckoutKind::Delta),
        [
            (2, CheckoutChange::Removed),
            (3, CheckoutChange::Changed),
            (4, CheckoutChange::New)
        ]
        .into()
    );
    let full: Vec<i64> = changes(&conn, CheckoutKind::Full).into_keys().collect();
    assert_eq!(full, [1, 3, 4]);
    assert_eq!(checkouts::pending_changes(&conn).unwrap(), 3);
}

#[test]
fn payment_change_marks_its_services_changed() {
    let (conn, dir) = (db(), tempfile::tempdir().unwrap());
    let ids = data(&conn);
    create(&conn, CheckoutKind::Delta, dir.path(), &[]);
    let pid: String = conn
        .query_row("SELECT payment_id FROM service WHERE id = ?1", [&ids[0]], |r| r.get(0))
        .unwrap();
    payments::update(&conn, &pid, values![("reference", "neu")]).unwrap();
    let numbers: Vec<i64> = changes(&conn, CheckoutKind::Delta).into_keys().collect();
    assert_eq!(numbers, [1, 2]);
}

#[test]
fn combined_reproduces_old_state() {
    let (conn, dir) = (db(), tempfile::tempdir().unwrap());
    let ids = data(&conn);
    let first = create(&conn, CheckoutKind::Delta, dir.path(), &[]);
    repo::update(&conn, "service", &ids[0], values![("note", "geändert")]).unwrap();
    let second = create(&conn, CheckoutKind::Delta, dir.path(), &[]);
    let note = |items: &[checkouts::Item]| items.iter().find(|i| i.number() == 1).unwrap().snapshot["note"].clone();
    let combined = checkouts::plan(&conn, CheckoutKind::Combined, std::slice::from_ref(&first.checkout_id)).unwrap();
    assert_eq!(note(&combined), "Dreikönig");
    let both = checkouts::plan(
        &conn,
        CheckoutKind::Combined,
        &[first.checkout_id.clone(), second.checkout_id.clone()],
    )
    .unwrap();
    assert_eq!(note(&both), "geändert"); // newest wins
    assert!(checkouts::plan(&conn, CheckoutKind::Combined, &[]).is_err());
    let created = create(
        &conn,
        CheckoutKind::Combined,
        dir.path(),
        std::slice::from_ref(&first.checkout_id),
    );
    assert_eq!(payload_of(dir.path(), &created)["co"][3], json!([1]));
    let sources: String = conn
        .query_row("SELECT source_checkout_ids FROM checkout WHERE number = 3", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(sources, format!("[\"{}\"]", first.checkout_id));
}

/// A tiny deterministic random generator (the test only needs varied, incompressible-ish text).
fn letters(seed: &mut u64, n: usize) -> String {
    (0..n)
        .map(|_| {
            *seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            char::from(b'a' + u8::try_from((*seed >> 33) % 8).unwrap())
        })
        .collect()
}

#[test]
fn qr_codec_roundtrip_any_order_and_problems() {
    let mut seed = 5;
    let services: Vec<Value> = (1..400)
        .map(|i| {
            json!([
                i,
                "2025-01-01",
                null,
                format!("Ort {}", letters(&mut seed, 30)),
                "Z",
                2000,
                "form",
                null,
                null,
                [],
                "n",
                0
            ])
        })
        .collect();
    let payload = json!({"f": "dwco", "v": 1, "co": [9, "full", "2026-01-01T00:00:00.000Z", []], "P": [], "V": [],
                         "R": [], "Z": [], "S": services});
    let mut texts = encode_qr_texts(&payload);
    assert!(texts.len() > 1 && texts.iter().all(|t| t.starts_with("DW1:9:")));
    assert!(texts.iter().all(|t| {
        t.chars()
            .all(|c| "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ $%*+-./:".contains(c))
    }));
    texts.reverse();
    texts.swap(0, 1);
    let mut with_duplicate = texts.clone();
    with_duplicate.push(texts[0].clone());
    let decoded = decode_qr_texts(&with_duplicate);
    assert_eq!(decoded.payloads, std::slice::from_ref(&payload));
    assert!(decoded.problems.is_empty());
    assert_eq!(
        decoded.sources,
        [format!("Check-out Nr. 9 (aus {} QR-Codes)", texts.len())]
    );
    let missing = decode_qr_texts(&texts[1..]);
    assert!(missing.payloads.is_empty() && missing.problems[0].contains("fehlt"));
    let broken: Vec<String> = texts
        .iter()
        .enumerate()
        .map(|(i, t)| {
            if i == 0 {
                format!("{}AAAAA", &t[..t.len() - 5])
            } else {
                t.clone()
            }
        })
        .collect();
    assert!(decode_qr_texts(&broken).problems[0].contains("beschädigt"));
    // legacy prefix and noise lines
    let old: Vec<String> = texts
        .iter()
        .map(|t| t.replacen("DW1", "DB1", 1))
        .chain(["hallo".to_owned()])
        .collect();
    assert_eq!(decode_qr_texts(&old).payloads, [payload]);
}

#[test]
fn json_files_and_pasted_texts_are_read() {
    let (conn, dir) = (db(), tempfile::tempdir().unwrap());
    data(&conn);
    let created = create(&conn, CheckoutKind::Full, dir.path(), &[]);
    let payload = payload_of(dir.path(), &created);
    let json = dir.path().join(&created.json_file);
    let pasted = encode_qr_texts(&payload).join("\n");
    let other = dir.path().join("notes.txt");
    std::fs::write(&other, "x").unwrap();
    let read = checkout_codec::read_files(&[json.as_path(), other.as_path()], &pasted, None);
    assert_eq!(read.payloads, [payload.clone(), payload]);
    assert_eq!(
        read.problems,
        ["notes.txt: unbekannter Dateityp (erlaubt: PDF, JSON, Bilder)."]
    );
    assert!(read.sources[0].ends_with("(JSON)") && read.sources[1].starts_with("Check-out Nr. 1"));
}

#[test]
fn restore_into_empty_database_is_exact_and_idempotent() {
    let (conn, dir) = (db(), tempfile::tempdir().unwrap());
    data(&conn);
    let payload = payload_of(dir.path(), &create(&conn, CheckoutKind::Full, dir.path(), &[]));
    let fresh = db();
    restore::apply(&fresh, std::slice::from_ref(&payload), false).unwrap();
    assert_eq!(projection(&fresh), projection(&conn));
    let again = restore::plan(&fresh, &[payload]).unwrap();
    assert_eq!(again.additions(), 0);
    assert!(again.differences.is_empty());
}

#[test]
fn restore_only_missing_keeps_newer_edits() {
    let (conn, dir) = (db(), tempfile::tempdir().unwrap());
    let ids = data(&conn);
    let payload = payload_of(dir.path(), &create(&conn, CheckoutKind::Full, dir.path(), &[]));
    repo::update(&conn, "service", &ids[2], values![("fee_cents", 9900)]).unwrap(); // newer edit
    let pid: String = conn
        .query_row("SELECT payment_id FROM service WHERE id = ?1", [&ids[0]], |r| r.get(0))
        .unwrap();
    payments::delete(&conn, &pid).unwrap(); // lost payment
    let plan = restore::plan(&conn, std::slice::from_ref(&payload)).unwrap();
    assert!(!plan.add_payments.is_empty() && plan.links.len() == 2);
    let idents: Vec<&str> = plan.differences.iter().map(|d| d.ident.as_str()).collect();
    assert_eq!(idents, ["3"]);
    assert!(
        plan.differences[0].to_string().contains("Betrag: 99,00 € → 20,00 €"),
        "{}",
        plan.differences[0]
    );
    restore::apply(&conn, &[payload], false).unwrap();
    let status: BTreeMap<i64, String> = projection(&conn)
        .into_iter()
        .map(|r| (r[0].as_i64().unwrap(), r[7].as_str().unwrap().to_owned()))
        .collect();
    assert_eq!((status[&1].as_str(), status[&2].as_str()), ("paid", "paid")); // payment restored and re-linked
    let fee: i64 = conn
        .query_row("SELECT fee_cents FROM service WHERE id = ?1", [&ids[2]], |r| r.get(0))
        .unwrap();
    assert_eq!(fee, 9900); // kept
    let restored_key: String = conn
        .query_row("SELECT payment_id FROM service WHERE id = ?1", [&ids[0]], |r| r.get(0))
        .unwrap();
    assert_eq!(checkouts::payment_key(&restored_key), checkouts::payment_key(&pid)); // same printed key
}

#[test]
fn restore_overwrite_takes_checkout_state() {
    let (conn, dir) = (db(), tempfile::tempdir().unwrap());
    let ids = data(&conn);
    let payload = payload_of(dir.path(), &create(&conn, CheckoutKind::Full, dir.path(), &[]));
    repo::update(&conn, "service", &ids[2], values![("fee_cents", 9900), ("note", "x")]).unwrap();
    repo::soft_delete(&conn, "service", &ids[0]).unwrap();
    restore::apply(&conn, &[payload], true).unwrap();
    let row: (i64, String) = conn
        .query_row("SELECT fee_cents, note FROM service WHERE id = ?1", [&ids[2]], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert_eq!(row, (2000, "Hochzeit".to_owned()));
    let deleted: Option<String> = conn
        .query_row("SELECT deleted_at FROM service WHERE id = ?1", [&ids[0]], |r| r.get(0))
        .unwrap();
    assert_eq!(deleted, None);
}

#[test]
fn restore_from_several_checkouts_newest_wins() {
    let (conn, dir) = (db(), tempfile::tempdir().unwrap());
    let ids = data(&conn);
    let first = create(&conn, CheckoutKind::Delta, dir.path(), &[]);
    repo::update(&conn, "service", &ids[0], values![("note", "später")]).unwrap();
    let second = create(&conn, CheckoutKind::Delta, dir.path(), &[]);
    let payloads = [payload_of(dir.path(), &second), payload_of(dir.path(), &first)]; // order irrelevant
    let fresh = db();
    let plan = restore::apply(&fresh, &payloads, false).unwrap();
    assert_eq!(plan.checkouts, [1, 2]);
    let note: String = fresh
        .query_row("SELECT note FROM service WHERE number = 1", [], |r| r.get(0))
        .unwrap();
    assert_eq!(note, "später");
}

#[test]
fn old_payload_versions_are_restored() {
    // v1 rows: requests without form fields; legacy format name
    let payload = json!({
        "f": "dbco", "v": 1, "co": [4, "full", "2025-01-01T00:00:00.000Z", []],
        "P": [["Eidenberg", "Pfarre Eidenberg", null]], "V": [["Eidenberg", null, null, "Eidenberg", "form"]],
        "R": [[1, "Eidenberg", "2025-01", "submitted", "2025-02-01", "manual"]], "Z": [],
        "S": [[1, "2025-01-06", "09:30", "Eidenberg", "Eidenberg", 2000, "form", null, null, [[1, 2000]], "n", 0]],
    });
    let fresh = db();
    restore::apply(&fresh, &[payload], false).unwrap();
    let row: (String, String, Option<i64>) = fresh
        .query_row(
            "SELECT form_type, origin, seq FROM pay_request WHERE number = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(row, ("month".to_owned(), "manual".to_owned(), None));
    assert_eq!(projection(&fresh)[0][7], "requested");
    let broken = json!({"f": "dwco", "v": 3, "co": [1, "full", "x", []], "P": [], "V": [], "R": [], "Z": [],
                        "S": [["eins"]]});
    assert!(matches!(restore::plan(&fresh, &[broken]), Err(DomainError::Invalid(t)) if t.contains("beschädigt")));
}
