//! Services, payers/venues, settings, the daily limit advice and statistics (port of tests/test_rules.py and
//! the basics of tests/test_requests_payments.py).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::doc_markdown)] // test code: failing loudly is the point

use dienstwerk_core::db;
use dienstwerk_core::domain::catalog::{self, NewPayer, NewVenue};
use dienstwerk_core::domain::rules::{self, DayService, PENDING};
use dienstwerk_core::domain::services::{self, NewService};
use dienstwerk_core::domain::{repo, settings, stats};
use dienstwerk_core::types::{Cents, Date, Settlement, TimeOfDay};
use dienstwerk_core::values;
use rusqlite::Connection;
use serde_json::json;

fn db() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    db::migrate(&conn).unwrap();
    conn
}

fn d(iso: &str) -> Date {
    Date::parse_iso(iso).unwrap()
}

fn t(text: &str) -> TimeOfDay {
    TimeOfDay::parse(text).unwrap()
}

fn service(conn: &Connection, date: &str, venue: &str, time: Option<&str>, note: Option<&str>) -> String {
    services::create_service(
        conn,
        &NewService {
            start_time: time.map(t),
            note,
            ..NewService::new(d(date), venue)
        },
    )
    .unwrap()
}

// ---------------------------------------------------------------- catalog, services, settings

#[test]
fn ensure_venue_creates_payer_of_the_same_name_once() {
    let conn = db();
    let a = catalog::ensure_venue(&conn, "Eidenberg").unwrap();
    assert_eq!(catalog::ensure_venue(&conn, "Eidenberg").unwrap(), a);
    let n: i64 = conn
        .query_row("SELECT COUNT(*) FROM payer WHERE short_name = 'Eidenberg'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(n, 1);
}

#[test]
fn fee_defaults_venue_then_payer_then_global_and_numbers_are_never_reused() {
    let conn = db();
    let payer = catalog::create_payer(
        &conn,
        &NewPayer {
            short_name: "Musterort",
            default_fee: Some(Cents(2500)),
            ..NewPayer::default()
        },
    )
    .unwrap();
    let plain = catalog::create_venue(&conn, &NewVenue::new("Musterort", &payer)).unwrap();
    let own = catalog::create_venue(
        &conn,
        &NewVenue {
            default_fee: Some(Cents(1500)),
            ..NewVenue::new("Kapelle", &payer)
        },
    )
    .unwrap();
    let cash = catalog::create_venue(
        &conn,
        &NewVenue {
            default_settlement: Settlement::Cash,
            ..NewVenue::new("Friedhof", &payer)
        },
    )
    .unwrap();
    let other = catalog::ensure_venue(&conn, "Eidenberg").unwrap();
    assert_eq!(services::default_fee(&conn, &plain, None).unwrap(), Cents(2500));
    assert_eq!(services::default_fee(&conn, &own, None).unwrap(), Cents(1500));
    assert_eq!(services::default_fee(&conn, &other, None).unwrap(), Cents(2000));
    settings::set(&conn, "default_fee_cents", &json!(2200)).unwrap();
    assert_eq!(services::default_fee(&conn, &other, None).unwrap(), Cents(2200));

    let first = service(&conn, "2026-01-06", &cash, None, None);
    let settlement: Settlement = conn
        .query_row("SELECT settlement FROM service WHERE id = ?1", [&first], |r| r.get(0))
        .unwrap();
    assert_eq!(settlement, Settlement::Cash);
    repo::soft_delete(&conn, "service", &first).unwrap();
    service(&conn, "2026-01-13", &plain, None, None);
    let numbers: Vec<i64> = conn
        .prepare("SELECT number FROM service ORDER BY number")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(numbers, [1, 2]);
    assert!(services::number_taken(&conn, 1, None).unwrap());
    assert!(!services::number_taken(&conn, 3, None).unwrap());
    assert!(services::create_service(&conn, &NewService::new(d("2026-01-01"), "no-such-venue")).is_err());
}

#[test]
fn duplicates_on_same_day_venue_and_time() {
    let conn = db();
    let v = catalog::ensure_venue(&conn, "Eidenberg").unwrap();
    service(&conn, "2026-01-06", &v, Some("09:30"), None);
    assert_eq!(
        services::find_duplicates(&conn, d("2026-01-06"), &v, Some(t("09:30")), None).unwrap(),
        [1]
    );
    assert_eq!(
        services::find_duplicates(&conn, d("2026-01-06"), &v, None, None).unwrap(),
        Vec::<i64>::new()
    );
}

#[test]
fn settings_defaults_legacy_key_and_unknown_keys() {
    let conn = db();
    assert_eq!(settings::get_cents(&conn, "limit_day_cents").unwrap(), Cents(3000));
    assert_eq!(settings::get_list(&conn, "form.month_abbr").unwrap()[0], "Jän");
    conn.execute(
        "INSERT INTO setting (key, value, updated_at) VALUES ('form.filename_pattern', '\"{year}_{mon}.xlsx\"', 'x')",
        [],
    )
    .unwrap();
    assert_eq!(
        settings::get_str(&conn, "form.filename_month").unwrap(),
        "{year}_{mon}.xlsx"
    );
    settings::set(&conn, "form.filename_month", &json!("{mon}.xlsx")).unwrap();
    assert_eq!(settings::get_str(&conn, "form.filename_month").unwrap(), "{mon}.xlsx");
    assert!(settings::set(&conn, "no.such.key", &json!(1)).is_err());
    assert!(settings::get(&conn, "no.such.key").is_err());
}

// ---------------------------------------------------------------- daily limit (tests/test_rules.py)

#[test]
fn within_limit_gives_no_advice() {
    let conn = db();
    let v = catalog::ensure_venue(&conn, "Eidenberg").unwrap();
    service(&conn, "2025-04-20", &v, None, None);
    assert_eq!(
        rules::day_limit_advice(&conn, d("2025-04-20"), None, None, None).unwrap(),
        None
    );
}

#[test]
fn osternacht_is_recommended_for_saturday() {
    let conn = db();
    let v = catalog::ensure_venue(&conn, "Eidenberg").unwrap();
    service(&conn, "2025-04-20", &v, Some("10:00"), Some("Ostersonntag"));
    let pending = DayService::pending(Some(t("05:30")), "Eidenberg", Some("Osternacht"), Cents(2000));
    let advice = rules::day_limit_advice(&conn, d("2025-04-20"), Some(&pending), None, None)
        .unwrap()
        .unwrap();
    assert_eq!((advice.total(), advice.shortfall()), (Cents(4000), Cents(1000)));
    assert_eq!(advice.recommended.as_ref().unwrap().key, PENDING);
    assert_eq!(advice.previous_date(), Some(d("2025-04-19")));
    assert_eq!(advice.reduced_fee(PENDING), Cents(1000));
    let text = advice.text();
    assert!(
        text.contains("Samstag, 19.04.2025")
            && text.contains("„Osternacht, 05:30“")
            && text.contains("10,00 € weniger"),
        "{text}"
    );
}

#[test]
fn existing_osternacht_is_recommended_over_new_service() {
    let conn = db();
    let v = catalog::ensure_venue(&conn, "Eidenberg").unwrap();
    let night = service(&conn, "2025-04-20", &v, Some("21:00"), Some("Osternacht"));
    let pending = DayService::pending(Some(t("10:00")), "Eidenberg", Some("Ostersonntag"), Cents(2000));
    let advice = rules::day_limit_advice(&conn, d("2025-04-20"), Some(&pending), None, None)
        .unwrap()
        .unwrap();
    assert_eq!(advice.recommended.as_ref().unwrap().key, night);
    assert_eq!(
        advice.options.iter().map(|o| o.key.as_str()).collect::<Vec<_>>(),
        [night.as_str(), PENDING]
    );
}

#[test]
fn requested_service_cannot_move_and_full_previous_day_blocks() {
    let conn = db();
    let v = catalog::ensure_venue(&conn, "Eidenberg").unwrap();
    let sid = service(&conn, "2025-04-20", &v, None, Some("Osternacht"));
    let payer: String = conn
        .query_row("SELECT default_payer_id FROM venue", [], |r| r.get(0))
        .unwrap();
    let req = repo::insert(
        &conn,
        "pay_request",
        values![
            ("number", 1_i64),
            ("payer_id", payer),
            ("period", "2025-04"),
            ("status", "submitted"),
            ("origin", "manual")
        ],
    )
    .unwrap()
    .unwrap();
    repo::insert(
        &conn,
        "request_item",
        values![("request_id", req), ("service_id", sid), ("amount_cents", 2000_i64)],
    )
    .unwrap();
    services::create_service(
        &conn,
        &NewService {
            fee: Some(Cents(2000)),
            ..NewService::new(d("2025-04-19"), &v)
        },
    )
    .unwrap();
    let pending = DayService::pending(Some(t("10:00")), "Eidenberg", None, Cents(2000));
    let advice = rules::day_limit_advice(&conn, d("2025-04-20"), Some(&pending), None, None)
        .unwrap()
        .unwrap();
    assert!(advice.options.is_empty() && advice.recommended.is_none()); // Saturday already has 20 € + 20 € > 30 €
    assert!(advice.text().contains("nur 30,00 €"));
}

#[test]
fn edit_excludes_stored_version() {
    let conn = db();
    let v = catalog::ensure_venue(&conn, "Eidenberg").unwrap();
    let sid = service(&conn, "2025-04-20", &v, None, None);
    let mut pending = DayService::pending(None, "Eidenberg", None, Cents(2500));
    pending.number = Some(1);
    assert_eq!(
        rules::day_limit_advice(&conn, d("2025-04-20"), Some(&pending), Some(&sid), None).unwrap(),
        None
    );
}

#[test]
fn limits_per_payer_or_in_total_and_cash_never_counts() {
    let conn = db();
    let a = catalog::ensure_venue(&conn, "Eidenberg").unwrap();
    let b = catalog::ensure_venue(&conn, "Musterort").unwrap();
    service(&conn, "2025-04-20", &a, None, None);
    service(&conn, "2025-04-20", &b, None, None);
    services::create_service(
        &conn,
        &NewService {
            settlement: Some(Settlement::Cash),
            fee: Some(Cents(5000)),
            ..NewService::new(d("2025-04-20"), &a)
        },
    )
    .unwrap();
    assert_eq!(rules::day_totals_over_limit(&conn).unwrap(), []); // per payer: 20 € each, cash excluded
    settings::set(&conn, "limit_scope", &json!("total")).unwrap();
    assert_eq!(
        rules::day_totals_over_limit(&conn).unwrap(),
        [(d("2025-04-20"), None, Cents(4000))]
    );
    let usage = rules::year_limit_usage(&conn).unwrap();
    assert_eq!(usage.len(), 1);
    assert_eq!(usage[0].used(), Cents(4000));
    settings::set(&conn, "limit_scope", &json!("payer")).unwrap();
    assert_eq!(
        rules::year_limit_usage(&conn)
            .unwrap()
            .iter()
            .map(rules::YearUsage::used)
            .collect::<Vec<_>>(),
        [Cents(2000), Cents(2000)]
    );
    assert_eq!(rules::year_used_for(&conn, 2025, None, None).unwrap(), Cents(4000));
}

#[test]
fn number_gaps_and_statistics() {
    let conn = db();
    let v = catalog::ensure_venue(&conn, "Eidenberg").unwrap();
    for (n, date) in [
        (1, "2026-01-06"),
        (2, "2026-01-13"),
        (5, "2026-02-01"),
        (9, "2025-12-24"),
    ] {
        services::create_service(
            &conn,
            &NewService {
                number: Some(n),
                ..NewService::new(d(date), &v)
            },
        )
        .unwrap();
    }
    assert_eq!(rules::number_gaps(&conn).unwrap(), [(3, 4), (6, 8)]);
    assert_eq!(stats::years(&conn).unwrap(), ["2026", "2025"]);
    let totals = stats::totals(&conn, Some(2026)).unwrap();
    assert_eq!((totals.count, totals.total, totals.open), (3, Cents(6000), Cents(6000)));
    let months = stats::per_month(&conn, 2026).unwrap();
    assert_eq!(months.len(), 12);
    assert_eq!((months[0].1.count, months[1].1.count, months[2].1.count), (2, 1, 0));
    assert_eq!(
        stats::per_year(&conn)
            .unwrap()
            .iter()
            .map(|y| y.year.as_str())
            .collect::<Vec<_>>(),
        ["2026", "2025"]
    );
    assert_eq!(stats::per_venue(&conn, None).unwrap()[0].sums.count, 4);
    assert_eq!(stats::per_payer(&conn, Some(2025)).unwrap()[0].sums.total, Cents(2000));
}
