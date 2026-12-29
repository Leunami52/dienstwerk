//! Requests, form rules, quarters, payments, cash services and file names – ported from tests/test_form_rules.py,
//! test_twoday.py, test_quarters.py, test_requests_payments.py, test_payment_edit.py, test_cash.py and
//! test_filenames.py (the parts without XLSX files and web pages).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::doc_markdown,
    clippy::assert_is_empty
)] // test code

use std::collections::BTreeSet;

use dienstwerk_core::db;
use dienstwerk_core::domain::form_rules::{self, Exceptions, Mode, Occupied, choose, collide, frame_months};
use dienstwerk_core::domain::payments::{self, NewPayment};
use dienstwerk_core::domain::requests::{self, FormGroup, NameParts};
use dienstwerk_core::domain::services::{self, NewService};
use dienstwerk_core::domain::{DomainError, catalog, quarters, rules, settings, stats};
use dienstwerk_core::types::{Cents, Date, FormType, PaymentMethod, RequestStatus, Settlement, TimeOfDay};
use rusqlite::Connection;
use serde_json::json;

const AFTER_Q1: &str = "2026-04-05"; // Q1/2026 ended, April running
const AFTER_APRIL: &str = "2026-05-03"; // April ended, Q2 still running
const AFTER_Q2: &str = "2026-07-02";

fn db() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    db::migrate(&conn).unwrap();
    conn
}

fn d(iso: &str) -> Date {
    Date::parse_iso(iso).unwrap()
}

fn venues(conn: &Connection) -> (String, String) {
    (
        catalog::ensure_venue(conn, "Eidenberg").unwrap(),
        catalog::ensure_venue(conn, "Musterort").unwrap(),
    )
}

fn svc(conn: &Connection, venue: &str, dates: &[&str]) -> Vec<String> {
    dates
        .iter()
        .map(|date| services::create_service(conn, &NewService::new(d(date), venue)).unwrap())
        .collect()
}

fn svc_with(conn: &Connection, venue: &str, date: &str, time: &str, fee: i64) -> String {
    services::create_service(
        conn,
        &NewService {
            start_time: TimeOfDay::parse(time),
            fee: Some(Cents(fee)),
            ..NewService::new(d(date), venue)
        },
    )
    .unwrap()
}

fn groups(conn: &Connection, ids: &[String], mode: Mode, today: &str) -> Vec<FormGroup> {
    requests::build_groups(conn, ids, NONE, mode, d(today)).unwrap()
}

fn error(result: dienstwerk_core::domain::Result<impl std::fmt::Debug>) -> String {
    match result {
        Err(DomainError::Invalid(text)) => text,
        other => panic!("expected a user error, got {other:?}"),
    }
}

/// Record services as requested on paper (the cheapest way to occupy a time frame), keeping the groups.
fn occupy(conn: &Connection, ids: &[String], mode: Mode, today: &str, exceptions: Exceptions) -> Vec<FormGroup> {
    let groups = requests::build_groups(conn, ids, exceptions, mode, d(today)).unwrap();
    let opts = requests::RecordOptions {
        status: RequestStatus::Submitted,
        submitted_on: Some(d(today)),
        origin: dienstwerk_core::types::RequestOrigin::Manual,
        file_name: None,
        file_sha256: None,
        template_id: None,
        form_json: None,
    };
    for g in &groups {
        requests::record(conn, g, &opts).unwrap();
    }
    groups
}

fn choices(
    conn: &Connection,
    ids: &[String],
    mode: Mode,
    today: &str,
    exceptions: Exceptions,
) -> Vec<form_rules::Choice> {
    let rows: Vec<_> = ids
        .iter()
        .map(|id| {
            conn.query_row(
                "SELECT * FROM v_service WHERE id = ?1",
                [id],
                dienstwerk_core::model::ServiceView::from_row,
            )
            .unwrap()
        })
        .collect();
    let plan = requests::plan(conn, &rows, mode, exceptions, d(today)).unwrap();
    ids.iter().map(|id| plan[id].clone()).collect()
}

const NONE: Exceptions = Exceptions {
    emergency: false,
    advance: false,
};
const EMERGENCY: Exceptions = Exceptions {
    emergency: true,
    advance: false,
};
const ADVANCE: Exceptions = Exceptions {
    emergency: false,
    advance: true,
};
const AUTO: Mode = Mode::Auto;
const MONTH: Mode = Mode::Fixed(FormType::Month);
const QUARTER: Mode = Mode::Fixed(FormType::Quarter);
const TWODAY: Mode = Mode::Fixed(FormType::TwoDay);

// ---------------------------------------------------------------- time frames (test_form_rules.py)

#[test]
fn frame_arithmetic() {
    assert_eq!(
        frame_months(FormType::Quarter, "2026-04", &[]),
        ["2026-04", "2026-05", "2026-06"].map(String::from).into()
    );
    assert_eq!(
        frame_months(FormType::TwoDay, "2026-05", &[d("2026-05-31"), d("2026-06-01")]),
        ["2026-05", "2026-06"].map(String::from).into()
    );
    assert_eq!(
        form_rules::frame_end(FormType::Month, "2026-02", &[]),
        Some(d("2026-02-28"))
    );
    assert_eq!(
        form_rules::frame_end(FormType::Month, "2026-12", &[]),
        Some(d("2026-12-31"))
    );
    assert_eq!(
        form_rules::frame_end(FormType::Quarter, "2026-10", &[]),
        Some(d("2026-12-31"))
    );
    assert_eq!(
        form_rules::available_from(FormType::TwoDay, "2026-06", &[d("2026-06-12"), d("2026-06-07")]),
        Some(d("2026-06-13"))
    );
}

#[test]
fn monthly_form_only_after_the_month() {
    let conn = db();
    let (a, _) = venues(&conn);
    let ids = svc(&conn, &a, &["2026-04-02"]);
    let c = &choices(&conn, &ids, AUTO, AFTER_Q1, NONE)[0];
    assert_eq!(c.available_on, Some(d("2026-05-01")));
    assert!(c.blocked.as_ref().unwrap().contains("erst ab 01.05.2026"));
    assert!(choices(&conn, &ids, AUTO, "2026-04-30", NONE)[0].blocked.is_some());
    let c = &choices(&conn, &ids, AUTO, "2026-05-01", NONE)[0];
    assert_eq!(
        (c.blocked.as_deref(), c.form_type, c.period.as_str()),
        (None, FormType::Month, "2026-04")
    );
    assert!(error(requests::build_groups(&conn, &ids, NONE, AUTO, d(AFTER_Q1))).contains("erst ab 01.05.2026"));
    assert!(error(requests::mark_manual(&conn, &ids, d(AFTER_Q1), NONE, AUTO, d(AFTER_Q1))).contains("erst ab"));
    assert_eq!(
        requests::mark_manual(&conn, &ids, d("2026-05-02"), NONE, AUTO, d("2026-05-02")).unwrap(),
        1
    );
}

#[test]
fn quarterly_form_only_after_the_quarter_and_auto_mode() {
    let conn = db();
    let (a, _) = venues(&conn);
    let ids = svc(&conn, &a, &["2026-04-02"]);
    let c = &choices(&conn, &ids, QUARTER, AFTER_APRIL, NONE)[0];
    assert_eq!(c.available_on, Some(d("2026-07-01")));
    assert!(choices(&conn, &ids, QUARTER, "2026-07-01", NONE)[0].blocked.is_none());
    let ids = svc(&conn, &a, &["2026-03-15", "2026-04-02", "2026-05-06"]);
    let c = choices(&conn, &ids, AUTO, AFTER_APRIL, NONE);
    assert_eq!(
        (c[0].form_type, c[0].period.as_str(), c[0].blocked.is_none()),
        (FormType::Quarter, "2026-01", true)
    );
    assert_eq!(
        (c[1].form_type, c[1].period.as_str(), c[1].blocked.is_none()),
        (FormType::Month, "2026-04", true)
    );
    assert!(c[2].blocked.is_some() && c[2].form_type == FormType::Month);
}

// ---------------------------------------------------------------- in advance

const DECEMBER: &str = "2026-12-08"; // Q4 running; the parish wants all forms by 22 December

#[test]
fn in_advance_the_running_quarter_goes_on_one_quarterly_form() {
    let conn = db();
    let (a, _) = venues(&conn);
    let ids = svc(&conn, &a, &["2026-10-04", "2026-12-06", "2026-12-24"]);
    // without the option: October on a monthly form, December not yet
    let c = choices(&conn, &ids, AUTO, DECEMBER, NONE);
    assert_eq!((c[0].form_type, c[0].blocked.is_none()), (FormType::Month, true));
    assert!(c[1].blocked.is_some() && c[2].blocked.is_some());
    // the emergency option (overlaps) does not lift the time frame rule
    assert!(choices(&conn, &ids, AUTO, DECEMBER, EMERGENCY)[2].blocked.is_some());

    let c = choices(&conn, &ids, AUTO, DECEMBER, ADVANCE);
    for c in &c {
        assert_eq!((c.form_type, c.period.as_str()), (FormType::Quarter, "2026-10"));
        assert_eq!((c.blocked.as_deref(), c.available_on), (None, Some(d("2027-01-01"))));
    }
    let g = occupy(&conn, &ids, AUTO, DECEMBER, ADVANCE);
    assert_eq!((g.len(), g[0].services.len()), (1, 3));

    // marked until the quarter is over
    assert_eq!(requests::ahead(&conn, d(DECEMBER)).unwrap().len(), 1);
    assert_eq!(requests::ahead(&conn, d("2026-12-31")).unwrap().len(), 1);
    assert!(requests::ahead(&conn, d("2027-01-01")).unwrap().is_empty());
    // nothing left to remind about
    let q = quarters::quarter_status(&conn, d("2027-01-02")).unwrap();
    assert!(q.reminders.is_empty());

    // a service added afterwards collides as usual; only the emergency option helps
    let late = svc(&conn, &a, &["2026-12-26"]);
    let c = &choices(&conn, &late, AUTO, DECEMBER, ADVANCE)[0];
    assert!(c.blocked.as_ref().unwrap().contains("Überschneidung bei Eidenberg"));
    let both = Exceptions {
        emergency: true,
        advance: true,
    };
    let c = &choices(&conn, &late, AUTO, DECEMBER, both)[0];
    assert!(c.blocked.is_none() && c.warning.is_some());
}

#[test]
fn in_advance_monthly_and_two_day_forms() {
    let conn = db();
    let (a, b) = venues(&conn);
    let month = svc(&conn, &a, &["2026-12-24"]);
    occupy(&conn, &month, MONTH, DECEMBER, ADVANCE);
    assert_eq!(requests::ahead(&conn, d("2026-12-31")).unwrap().len(), 1);
    assert!(requests::ahead(&conn, d("2027-01-01")).unwrap().is_empty());
    // the lock still holds: one monthly form keeps the quarter monthly
    let c = &choices(&conn, &svc(&conn, &a, &["2026-11-01"]), AUTO, DECEMBER, ADVANCE)[0];
    assert_eq!((c.form_type, c.available_on), (FormType::Month, None));

    let two = svc(&conn, &b, &["2026-12-10", "2026-12-13"]);
    occupy(&conn, &two, TWODAY, DECEMBER, ADVANCE);
    assert_eq!(requests::ahead(&conn, d("2026-12-13")).unwrap().len(), 2);
    assert_eq!(requests::ahead(&conn, d("2026-12-14")).unwrap().len(), 1); // only the monthly one

    // a voided request is nothing in advance
    for id in requests::ahead(&conn, d(DECEMBER)).unwrap() {
        requests::void(&conn, &id).unwrap();
    }
    assert!(requests::ahead(&conn, d(DECEMBER)).unwrap().is_empty());
}

#[test]
fn payments_in_advance() {
    let conn = db();
    let (a, _) = venues(&conn);
    let ids = svc(&conn, &a, &["2026-11-01", "2026-11-08", "2026-12-24"]);
    let pay = |service: &String, received: Option<&str>| {
        let payment = NewPayment {
            received_on: received.map(d),
            amount: None,
            method: PaymentMethod::Transfer,
            reference: None,
            note: None,
        };
        payments::record(&conn, std::slice::from_ref(service), &payment).unwrap()
    };
    let unknown = pay(&ids[0], None); // date unknown, service held: nothing in advance
    let later = pay(&ids[1], Some("2026-12-15"));
    let early = pay(&ids[2], Some("2026-12-01"));
    let ahead = |today: &str| payments::ahead(&conn, d(today)).unwrap();
    assert_eq!(ahead(DECEMBER), [later, early.clone()].into());
    assert_eq!(ahead("2026-12-15"), [early].into());
    assert!(ahead("2026-12-24").is_empty() && !ahead("2026-01-01").is_empty());
    assert!(!ahead(DECEMBER).contains(&unknown));

    let sums = stats::ahead(&conn, Some(2026), d(DECEMBER)).unwrap();
    let one: Cents = conn
        .query_row("SELECT fee_cents FROM service WHERE id = ?1", [&ids[2]], |r| r.get(0))
        .unwrap();
    assert_eq!(
        (sums.count, sums.requested, sums.paid),
        (1, Cents::ZERO, Cents(2 * one.0))
    );
    assert_eq!(
        stats::ahead(&conn, Some(2025), d(DECEMBER)).unwrap(),
        stats::Ahead::default()
    );
}

#[test]
fn a_request_is_paid_as_a_whole() {
    let conn = db();
    let (a, _) = venues(&conn);
    let ids = svc(&conn, &a, &["2026-04-05", "2026-05-10", "2026-06-14", "2026-06-21"]);
    requests::mark_manual(&conn, &ids, d(AFTER_Q2), NONE, AUTO, d(AFTER_Q2)).unwrap();
    let request: String = conn.query_row("SELECT id FROM pay_request", [], |r| r.get(0)).unwrap();
    let unpaid = || -> Vec<String> {
        payments::unpaid_of_request(&conn, &request)
            .unwrap()
            .into_iter()
            .map(|(id, _)| id)
            .collect()
    };
    assert_eq!(unpaid(), ids);
    // one paid before, one deleted: the rest is paid together
    let single = NewPayment {
        received_on: Some(d("2026-07-10")),
        amount: None,
        method: PaymentMethod::Transfer,
        reference: None,
        note: None,
    };
    let before = payments::record(&conn, &ids[..1], &single).unwrap();
    conn.execute(
        "UPDATE service SET deleted_at = '2026-07-11T10:00:00.000Z' WHERE id = ?1",
        [&ids[1]],
    )
    .unwrap();
    assert_eq!(unpaid(), ids[2..]);
    let payment = payments::record_request(&conn, &request, d("2026-07-20"), PaymentMethod::Transfer).unwrap();
    let (amount, day): (Cents, Date) = conn
        .query_row(
            "SELECT amount_cents, received_on FROM payment WHERE id = ?1",
            [&payment],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(
        (amount, day),
        (payments::expected(&conn, &payment).unwrap(), d("2026-07-20"))
    );
    let of = |id: &String| -> Option<String> {
        conn.query_row("SELECT payment_id FROM service WHERE id = ?1", [id], |r| r.get(0))
            .unwrap()
    };
    assert_eq!(of(&ids[0]), Some(before), "the earlier payment stays");
    assert_eq!(of(&ids[1]), None, "deleted services aren't paid");
    assert_eq!(
        (of(&ids[2]), of(&ids[3])),
        (Some(payment.clone()), Some(payment.clone()))
    );

    let again = |day: &str| {
        error(payments::record_request(
            &conn,
            &request,
            d(day),
            PaymentMethod::Transfer,
        ))
    };
    assert!(again("2026-07-21").contains("bereits bezahlt"));
    // a deleted payment makes them payable again – but not on a void request
    payments::delete(&conn, &payment).unwrap();
    assert_eq!(unpaid(), ids[2..]);
    requests::void(&conn, &request).unwrap();
    assert!(again("2026-07-21").contains("verworfen"));
}

// ---------------------------------------------------------------- overlaps per venue

#[test]
fn monthly_form_keeps_the_whole_quarter_monthly_for_that_venue() {
    let conn = db();
    let (a, b) = venues(&conn);
    occupy(&conn, &svc(&conn, &a, &["2026-04-02"]), AUTO, AFTER_APRIL, NONE);
    let rest = svc(&conn, &a, &["2026-05-10", "2026-06-14"]);
    let other = svc(&conn, &b, &["2026-05-10"]);
    let c = choices(&conn, &rest, AUTO, AFTER_Q2, NONE);
    assert!(c.iter().all(|c| c.form_type == FormType::Month && c.blocked.is_none()));
    let c = &choices(&conn, &other, AUTO, AFTER_Q2, NONE)[0];
    assert!(c.form_type == FormType::Quarter && c.blocked.is_none());
    let c = &choices(&conn, &rest[..1], QUARTER, AFTER_Q2, NONE)[0];
    let text = c.blocked.as_ref().unwrap();
    assert!(
        text.contains("Überschneidung bei Eidenberg") && text.contains("Anforderung Nr. 1"),
        "{text}"
    );
    let all: Vec<String> = rest.iter().chain(&other).cloned().collect();
    let mut got: Vec<(String, FormType, String)> = groups(&conn, &all, AUTO, AFTER_Q2)
        .into_iter()
        .map(|g| (g.payer_short, g.form_type, g.period))
        .collect();
    got.sort();
    assert_eq!(
        got,
        [
            ("Eidenberg".into(), FormType::Month, "2026-05".into()),
            ("Eidenberg".into(), FormType::Month, "2026-06".into()),
            ("Musterort".into(), FormType::Quarter, "2026-04".into()),
        ]
    );
}

#[test]
fn second_form_for_the_same_period_is_blocked_unless_emergency() {
    let conn = db();
    let (a, _) = venues(&conn);
    occupy(&conn, &svc(&conn, &a, &["2026-04-02"]), AUTO, AFTER_APRIL, NONE);
    let c = &choices(&conn, &svc(&conn, &a, &["2026-04-26"]), AUTO, AFTER_APRIL, NONE)[0];
    assert!(
        c.blocked
            .as_ref()
            .unwrap()
            .contains("Monatsformular 04/2026 überschneidet sich")
    );
    occupy(&conn, &svc(&conn, &a, &["2026-01-11"]), AUTO, AFTER_APRIL, NONE); // quarterly form Q1
    let c = &choices(&conn, &svc(&conn, &a, &["2026-03-01"]), MONTH, AFTER_APRIL, NONE)[0];
    assert!(c.blocked.as_ref().unwrap().contains("Quartalsformular Q1/2026"));
    let emergency = svc(&conn, &a, &["2026-02-01"]);
    let g = requests::build_groups(&conn, &emergency, EMERGENCY, AUTO, d(AFTER_APRIL)).unwrap();
    assert!(g.len() == 1 && g[0].warnings[0].contains("Anforderung Nr. 2"));
}

#[test]
fn voided_requests_occupy_nothing_and_overlap_is_per_venue() {
    let conn = db();
    let (a, _) = venues(&conn);
    occupy(&conn, &svc(&conn, &a, &["2026-01-11"]), AUTO, AFTER_Q1, NONE);
    let rid: String = conn.query_row("SELECT id FROM pay_request", [], |r| r.get(0)).unwrap();
    requests::void(&conn, &rid).unwrap();
    let c = &choices(&conn, &svc(&conn, &a, &["2026-02-01"]), AUTO, AFTER_Q1, NONE)[0];
    assert!(c.blocked.is_none() && c.form_type == FormType::Quarter);

    let payer = catalog::create_payer(
        &conn,
        &catalog::NewPayer {
            short_name: "Pfarre",
            ..Default::default()
        },
    )
    .unwrap();
    let kirche = catalog::create_venue(&conn, &catalog::NewVenue::new("Kirche", &payer)).unwrap();
    let kapelle = catalog::create_venue(&conn, &catalog::NewVenue::new("Kapelle", &payer)).unwrap();
    occupy(&conn, &svc(&conn, &kirche, &["2026-04-02"]), AUTO, AFTER_APRIL, NONE);
    let ca = &choices(&conn, &svc(&conn, &kirche, &["2026-05-03"]), AUTO, AFTER_Q2, NONE)[0];
    let cb = &choices(&conn, &svc(&conn, &kapelle, &["2026-05-03"]), AUTO, AFTER_Q2, NONE)[0];
    assert_eq!((ca.form_type, cb.form_type), (FormType::Month, FormType::Quarter));
}

#[test]
fn collision_matrix_and_two_day_locks() {
    let q2 = frame_months(FormType::Quarter, "2026-04", &[]);
    let may = frame_months(FormType::Month, "2026-05", &[]);
    let two: BTreeSet<String> = ["2026-05".to_owned()].into();
    assert!(
        collide(FormType::Quarter, &q2, FormType::Month, &may)
            && collide(FormType::Month, &may, FormType::Quarter, &q2)
    );
    assert!(
        collide(FormType::Month, &may, FormType::TwoDay, &two)
            && collide(FormType::Quarter, &q2, FormType::TwoDay, &two)
    );
    assert!(!collide(FormType::TwoDay, &two, FormType::TwoDay, &two));
    assert!(!collide(
        FormType::Month,
        &may,
        FormType::Month,
        &frame_months(FormType::Month, "2026-06", &[])
    ));

    let occupied = Occupied {
        request_id: "r1".into(),
        number: 1,
        payer_id: "p".into(),
        form_type: FormType::TwoDay,
        period: "2026-05".into(),
        part: None,
        parts: None,
        status: RequestStatus::Submitted,
        venue_id: "v".into(),
        venue_name: "Eidenberg".into(),
        months: two,
        dates: vec![d("2026-05-10")],
    };
    let occ = [("v".to_owned(), vec![occupied])].into_iter().collect();
    let today = d(AFTER_Q2);
    let c = choose(&occ, d("2026-05-24"), "v", AUTO, NONE, today);
    assert_eq!((c.form_type, c.blocked), (FormType::TwoDay, None));
    let c = choose(&occ, d("2026-06-07"), "v", AUTO, NONE, today);
    assert_eq!((c.form_type, c.blocked), (FormType::Month, None));
    assert!(choose(&occ, d("2026-05-24"), "v", MONTH, NONE, today).blocked.is_some());
    assert!(
        choose(&occ, d("2026-06-07"), "v", QUARTER, NONE, today)
            .blocked
            .is_some()
    );
    assert_eq!(
        choose(&occ, d("2026-05-24"), "other", AUTO, NONE, today).form_type,
        FormType::Quarter
    );
    let c = choose(&occ, d("2026-06-12"), "v", TWODAY, NONE, d("2026-06-12"));
    assert_eq!(c.available_on, Some(d("2026-06-13")));
}

#[test]
fn existing_overlaps_are_reported_but_quarter_parts_are_not() {
    let conn = db();
    let (a, _) = venues(&conn);
    let nine = [
        "2026-01-04",
        "2026-01-11",
        "2026-01-18",
        "2026-02-01",
        "2026-02-08",
        "2026-02-15",
        "2026-03-01",
        "2026-03-08",
        "2026-03-15",
    ];
    let g = occupy(&conn, &svc(&conn, &a, &nine), AUTO, AFTER_Q1, NONE);
    assert_eq!(g.iter().map(|g| g.parts).collect::<Vec<_>>(), [Some(2), Some(2)]);
    assert_eq!(form_rules::overlaps(&conn).unwrap(), []);
    occupy(&conn, &svc(&conn, &a, &["2026-02-22"]), MONTH, AFTER_Q1, EMERGENCY);
    let found = form_rules::overlaps(&conn).unwrap();
    assert_eq!(found.len(), 2);
    assert!(
        found
            .iter()
            .all(|o| o.text().contains("Eidenberg") && o.text().contains("Anforderung Nr. 3"))
    );
}

// ---------------------------------------------------------------- grouping (test_quarters / test_twoday)

#[test]
fn quarters_split_and_rows() {
    let conn = db();
    let (a, b) = venues(&conn);
    let ids = svc(&conn, &a, &["2026-01-11", "2026-02-08", "2026-03-15", "2026-04-02"]);
    let g = groups(&conn, &ids, AUTO, AFTER_APRIL);
    assert_eq!(
        g.iter()
            .map(|g| (g.form_type, g.label(), g.services.len()))
            .collect::<Vec<_>>(),
        [
            (FormType::Quarter, "Q1/2026".to_owned(), 3),
            (FormType::Month, "04/2026".to_owned(), 1)
        ]
    );
    let ten = [
        "2026-03-08",
        "2026-03-01",
        "2026-02-15",
        "2026-02-08",
        "2026-02-01",
        "2026-01-25",
        "2026-01-18",
        "2026-01-11",
        "2026-01-06",
        "2026-01-04",
    ];
    let ids = svc(&conn, &b, &ten);
    let g = groups(&conn, &ids, AUTO, AFTER_Q1);
    assert_eq!(
        g.iter().map(|g| (g.label(), g.dates().len())).collect::<Vec<_>>(),
        [
            ("Q1/2026 – Teil 1/2".to_owned(), 8),
            ("Q1/2026 – Teil 2/2".to_owned(), 2)
        ]
    );
    assert_eq!(g[0].entries()[0], (d("2026-01-04"), Cents(2000)));
    let conn = db();
    let (a, _) = venues(&conn);
    let ids = vec![
        svc_with(&conn, &a, "2026-02-08", "10:00", 1500),
        svc_with(&conn, &a, "2026-02-08", "18:00", 1000),
    ];
    assert_eq!(
        groups(&conn, &ids, AUTO, AFTER_Q1)[0].entries(),
        [(d("2026-02-08"), Cents(2500))]
    );
}

#[test]
fn two_day_forms_pair_per_payer_and_month_with_running_numbers() {
    let conn = db();
    let (a, b) = venues(&conn);
    let mut ids = svc(&conn, &a, &["2026-06-19", "2026-06-07", "2026-06-12", "2026-05-31"]);
    ids.extend(svc(&conn, &b, &["2026-06-07"]));
    let g = groups(&conn, &ids, TWODAY, AFTER_Q2);
    let got: Vec<(String, Vec<String>, Option<i64>)> = g
        .iter()
        .map(|g| (g.payer_short.clone(), g.dates().iter().map(Date::iso).collect(), g.seq))
        .collect();
    assert_eq!(
        got,
        [
            ("Eidenberg".into(), vec!["2026-05-31".into()], Some(1)),
            (
                "Eidenberg".into(),
                vec!["2026-06-07".into(), "2026-06-12".into()],
                Some(2)
            ),
            ("Eidenberg".into(), vec!["2026-06-19".into()], Some(3)),
            ("Musterort".into(), vec!["2026-06-07".into()], Some(1)),
        ]
    );
    assert_eq!(g[1].label(), "07.06.2026 + 12.06.2026 (2T02)");

    let conn = db();
    let (a, _) = venues(&conn);
    let ids = vec![
        svc_with(&conn, &a, "2026-06-12", "18:00", 1000),
        svc_with(&conn, &a, "2026-06-12", "08:00", 1500),
    ];
    assert_eq!(
        groups(&conn, &ids, TWODAY, AFTER_Q2)[0].entries(),
        [(d("2026-06-12"), Cents(1500)), (d("2026-06-12"), Cents(1000))]
    );
    let first = occupy(&conn, &ids, TWODAY, AFTER_Q2, NONE);
    assert_eq!(first[0].seq, Some(1));
    let rid: String = conn.query_row("SELECT id FROM pay_request", [], |r| r.get(0)).unwrap();
    requests::void(&conn, &rid).unwrap(); // voided forms keep their number
    assert_eq!(
        groups(&conn, &svc(&conn, &a, &["2026-06-19"]), TWODAY, AFTER_Q2)[0].seq,
        Some(2)
    );
    assert_eq!(
        groups(&conn, &svc(&conn, &a, &["2025-12-28"]), TWODAY, AFTER_Q2)[0].seq,
        Some(1)
    );
}

#[test]
fn zero_fee_cash_and_paid_services_are_rejected() {
    let conn = db();
    let (a, _) = venues(&conn);
    let zero = services::create_service(
        &conn,
        &NewService {
            fee: Some(Cents(0)),
            ..NewService::new(d("2026-01-06"), &a)
        },
    )
    .unwrap();
    assert!(error(requests::build_groups(&conn, &[zero], NONE, MONTH, d(AFTER_Q1))).contains("0 €"));
    let cash = services::create_service(
        &conn,
        &NewService {
            settlement: Some(Settlement::Cash),
            ..NewService::new(d("2026-01-06"), &a)
        },
    )
    .unwrap();
    assert!(error(requests::build_groups(&conn, &[cash], NONE, MONTH, d(AFTER_Q1))).contains("bar ohne Formular"));
    let paid = svc(&conn, &a, &["2026-01-13"]);
    payments::record(
        &conn,
        &paid,
        &NewPayment {
            received_on: None,
            amount: None,
            method: PaymentMethod::Transfer,
            reference: None,
            note: None,
        },
    )
    .unwrap();
    assert_eq!(
        error(requests::build_groups(&conn, &paid, NONE, MONTH, d(AFTER_Q1))),
        "Nr. 3 ist bereits bezahlt."
    );
    assert!(error(requests::build_groups(&conn, &[], NONE, MONTH, d(AFTER_Q1))).contains("mindestens einen Dienst"));
}

#[test]
fn lifecycle_and_day_limit_problems() {
    let conn = db();
    let (a, _) = venues(&conn);
    let ids = svc(&conn, &a, &["2026-01-06", "2026-01-06"]);
    let g = groups(&conn, &ids, MONTH, AFTER_Q1);
    assert_eq!(g[0].problems.len(), 1); // 40 € on one day
    assert!(g[0].problems[0].text().contains("höchstens 30,00 €"));
    let ok = svc(&conn, &a, &["2026-02-01"]);
    let g = occupy(&conn, &ok, MONTH, AFTER_Q1, NONE);
    assert!(g[0].problems.is_empty());
    let rid: String = conn.query_row("SELECT id FROM pay_request", [], |r| r.get(0)).unwrap();
    requests::unsubmit(&conn, &rid).unwrap();
    requests::void(&conn, &rid).unwrap();
    assert!(error(requests::submit(&conn, &rid, d(AFTER_Q1))).contains("verworfene"));
    assert!(error(requests::submit(&conn, "nope", d(AFTER_Q1))).contains("gibt es nicht"));
}

#[test]
fn file_names_per_form_type() {
    let conn = db();
    let (a, _) = venues(&conn);
    let dir = tempfile::tempdir().unwrap();
    let person = NameParts {
        surname: "Muster",
        given_name: "Maria",
    };
    let name = |ids: &[String], mode: Mode| -> Vec<String> {
        let mut reserved = BTreeSet::new();
        groups(&conn, ids, mode, AFTER_Q2)
            .iter()
            .map(|g| {
                let n = requests::file_name(&conn, &person, g, dir.path(), &reserved).unwrap();
                reserved.insert(n.clone());
                n
            })
            .collect()
    };
    let june = svc(&conn, &a, &["2026-06-07"]);
    assert_eq!(name(&june, MONTH), ["requests/2026/Muster_Eidenberg_2026_Jun.xlsx"]);
    assert_eq!(
        name(&june, TWODAY),
        ["requests/2026/Muster_Eidenberg_07.06.2026_2T01.xlsx"]
    );
    let nine = svc(
        &conn,
        &a,
        &[
            "2026-04-03",
            "2026-04-10",
            "2026-04-17",
            "2026-05-03",
            "2026-05-10",
            "2026-05-17",
            "2026-06-03",
            "2026-06-10",
            "2026-06-17",
        ],
    );
    assert_eq!(
        name(&nine, QUARTER),
        [
            "requests/2026/Muster_Eidenberg_2026_Q2_Teil1.xlsx",
            "requests/2026/Muster_Eidenberg_2026_Q2_Teil2.xlsx"
        ]
    );
    let two = svc(&conn, &a, &["2026-06-12", "2026-06-14"]);
    assert_eq!(
        name(&two, TWODAY),
        ["requests/2026/Muster_Eidenberg_12.06.2026+14.06.2026_2T01.xlsx"]
    );
    settings::set(
        &conn,
        "form.filename_month",
        &json!("{year}-{month} {payer_short}.xlsx"),
    )
    .unwrap();
    settings::set(
        &conn,
        "form.filename_quarter",
        &json!("{payer_short} {quarter}-{year}.xlsx"),
    )
    .unwrap();
    assert_eq!(name(&june, MONTH), ["requests/2026/2026-06 Eidenberg.xlsx"]);
    assert_eq!(
        name(&nine, QUARTER),
        [
            "requests/2026/Eidenberg Q2-2026_Teil1.xlsx",
            "requests/2026/Eidenberg Q2-2026_Teil2.xlsx"
        ]
    );
}

// ---------------------------------------------------------------- quarter reminders

#[test]
fn quarter_status_due_then_overdue_and_submitted_no_longer_reminded() {
    let conn = db();
    let (a, _) = venues(&conn);
    let ids = svc(&conn, &a, &["2026-02-08", "2026-03-15"]);
    svc(&conn, &a, &["2026-04-02"]);
    let s = quarters::quarter_status(&conn, d("2026-04-05")).unwrap();
    assert_eq!((s.label(), s.days_left, s.current_count), ("Q2/2026".to_owned(), 86, 1));
    assert_eq!(s.deadline(), Some(d("2026-07-14")));
    assert_eq!(s.due().len(), 1);
    assert_eq!(
        (s.due()[0].label(), s.due()[0].count, s.due()[0].total),
        ("Q1/2026".to_owned(), 2, Cents(4000))
    );
    let s = quarters::quarter_status(&conn, d("2026-04-15")).unwrap();
    assert_eq!((s.due().len(), s.overdue().len()), (0, 1));
    requests::mark_manual(&conn, &ids, d("2026-04-15"), NONE, AUTO, d("2026-04-15")).unwrap();
    assert!(
        quarters::quarter_status(&conn, d("2026-04-15"))
            .unwrap()
            .reminders
            .is_empty()
    );
    assert_eq!(quarters::parse_quarter_key("2026-Q3"), Some((2026, 3)));
    assert_eq!(quarters::parse_quarter_key("x"), None);
    assert_eq!(
        quarters::quarter_bounds(2026, 4),
        Some((d("2026-10-01"), d("2026-12-31")))
    );
}

// ---------------------------------------------------------------- payments (test_payment_edit / test_requests_payments)

fn pay(conn: &Connection, ids: &[String], amount: Option<i64>) -> String {
    payments::record(
        conn,
        ids,
        &NewPayment {
            received_on: Some(d("2026-03-01")),
            amount: amount.map(Cents),
            method: PaymentMethod::Transfer,
            reference: Some("R-1"),
            note: None,
        },
    )
    .unwrap()
}

#[test]
fn bulk_payment_mismatch_and_editing() {
    let conn = db();
    let (a, b) = venues(&conn);
    let ida = svc(&conn, &a, &["2026-01-06", "2026-01-13"]);
    let idb = svc(&conn, &b, &["2026-01-20"]);
    let all: Vec<String> = ida.iter().chain(&idb).cloned().collect();
    let pid = pay(&conn, &all, Some(4000));
    let payer: Option<String> = conn
        .query_row("SELECT payer_id FROM payment WHERE id = ?1", [&pid], |r| r.get(0))
        .unwrap();
    assert_eq!(payer, None); // several payers
    let m = rules::payment_mismatches(&conn).unwrap();
    assert_eq!((m.len(), m[0].amount, m[0].expected), (1, Cents(4000), Cents(6000)));
    assert!(
        error(payments::record(
            &conn,
            &ida,
            &NewPayment {
                received_on: None,
                amount: None,
                method: PaymentMethod::Cash,
                reference: None,
                note: None
            }
        ))
        .starts_with("Bereits bezahlt: Nr. 1, 2")
    );
    payments::unlink(&conn, &pid, &idb[0]).unwrap();
    let payer: Option<String> = conn
        .query_row("SELECT payer_id FROM payment WHERE id = ?1", [&pid], |r| r.get(0))
        .unwrap();
    assert!(payer.is_some(), "single payer again");
    assert_eq!(payments::match_amount(&conn, &pid).unwrap(), Cents(4000));
    assert!(rules::payment_mismatches(&conn).unwrap().is_empty());

    let other = pay(&conn, &idb, None);
    assert!(
        error(payments::add_services(&conn, &pid, &idb, false))
            .contains("Bereits in einer anderen Zahlung: Nr. 3 (Zahlung vom 01.03.2026)")
    );
    let result = payments::add_services(&conn, &pid, &idb, true).unwrap();
    assert_eq!(
        (result.added.clone(), result.emptied.clone()),
        (vec![3], vec![other.clone()])
    );
    assert_eq!(result.moved_from[&other], [3]);
    assert_eq!(
        payments::add_services(&conn, &pid, &idb, false).unwrap().added,
        Vec::<i64>::new()
    ); // already here
    services::create_service(&conn, &NewService::new(d("2026-02-01"), &a)).unwrap();
    let deleted = svc(&conn, &a, &["2026-02-08"]);
    dienstwerk_core::domain::repo::soft_delete(&conn, "service", &deleted[0]).unwrap();
    assert!(error(payments::add_services(&conn, &pid, &deleted, false)).contains("existiert nicht mehr"));
    assert_eq!(payments::delete(&conn, &pid).unwrap(), 3);
    assert!(error(payments::match_amount(&conn, &pid)).contains("gibt es nicht"));
}
