//! What concerns today, and what was entered in advance and has arrived since (`domain::today`).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)] // test code

use dienstwerk_core::db;
use dienstwerk_core::domain::form_rules::{Exceptions, Mode};
use dienstwerk_core::domain::payments::{self, NewPayment};
use dienstwerk_core::domain::services::{self, NewService};
use dienstwerk_core::domain::today::{self, Kind};
use dienstwerk_core::domain::{catalog, requests};
use dienstwerk_core::types::{Date, PaymentMethod, Timestamp};
use rusqlite::Connection;

fn db() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    db::migrate(&conn).unwrap();
    conn
}

fn d(iso: &str) -> Date {
    Date::parse_iso(iso).unwrap()
}

/// Pretend a row was created at noon (UTC) of this day.
fn created(conn: &Connection, table: &str, id: &str, day: &str) {
    conn.execute(
        &format!("UPDATE {table} SET created_at = ?1 WHERE id = ?2"),
        [format!("{day}T11:00:00.000Z"), id.to_owned()],
    )
    .unwrap();
}

#[test]
fn entered_ahead_means_created_on_an_earlier_day() {
    let ts = Timestamp::from_stored("2026-12-08T11:00:00.000Z");
    assert!(today::entered_ahead(&ts, d("2026-12-09")));
    assert!(!today::entered_ahead(&ts, d("2026-12-08")));
    assert!(!today::entered_ahead(
        &Timestamp::from_stored("kaputt"),
        d("2026-12-09")
    ));
}

#[test]
fn today_and_what_has_arrived() {
    let conn = db();
    let venue = catalog::ensure_venue(&conn, "Eidenberg").unwrap();
    let new = |date: &str, note: &str| {
        services::create_service(
            &conn,
            &NewService {
                note: Some(note),
                ..NewService::new(d(date), &venue)
            },
        )
        .unwrap()
    };
    let early = new("2026-12-24", "Christmette"); // entered on 1 December
    created(&conn, "service", &early, "2026-12-01");
    let same_day = new("2026-12-24", "nachgetragen"); // entered on the day itself
    created(&conn, "service", &same_day, "2026-12-24");
    let later = new("2026-12-31", "Silvester");
    created(&conn, "service", &later, "2026-12-01");

    // the Q4 request made in advance, and a payment announced for 24 December
    let ids = [early.clone(), same_day.clone(), later.clone()];
    let ex = Exceptions {
        advance: true,
        ..Exceptions::default()
    };
    requests::mark_manual(&conn, &ids, d("2026-12-10"), ex, Mode::Auto, d("2026-12-10")).unwrap();
    let request: String = conn.query_row("SELECT id FROM pay_request", [], |r| r.get(0)).unwrap();
    created(&conn, "pay_request", &request, "2026-12-10");
    let payment = payments::record(
        &conn,
        std::slice::from_ref(&early),
        &NewPayment {
            received_on: Some(d("2026-12-24")),
            amount: None,
            method: PaymentMethod::Transfer,
            reference: None,
            note: None,
        },
    )
    .unwrap();
    created(&conn, "payment", &payment, "2026-12-10");

    // today
    assert!(today::requests_today(&conn, d("2026-12-24")).unwrap().is_empty());
    assert_eq!(
        today::requests_today(&conn, d("2026-12-31")).unwrap(),
        [request.clone()].into()
    );
    assert_eq!(
        today::payments_today(&conn, d("2026-12-24")).unwrap(),
        [(payment.clone(), true)].into()
    );

    // arrived since the last check: only what was entered on an earlier day
    let found = today::arrived(&conn, d("2026-12-20"), d("2026-12-24")).unwrap();
    let got: Vec<(Kind, &str)> = found.iter().map(|a| (a.kind, a.id.as_str())).collect();
    assert_eq!(
        got,
        [(Kind::Service, early.as_str()), (Kind::Payment, payment.as_str())]
    );
    assert!(found[0].text.contains("Christmette"), "{}", found[0].text);
    assert!(found[1].text.contains("angekommen?"), "{}", found[1].text);
    let found = today::arrived(&conn, d("2026-12-24"), d("2027-01-02")).unwrap();
    let kinds: Vec<Kind> = found.iter().map(|a| a.kind).collect();
    assert_eq!(kinds, [Kind::Service, Kind::Request]);
    assert!(found[1].text.contains("Q4/2026"), "{}", found[1].text);
    assert!(
        today::arrived(&conn, d("2027-01-02"), d("2027-01-05"))
            .unwrap()
            .is_empty()
    );
}
