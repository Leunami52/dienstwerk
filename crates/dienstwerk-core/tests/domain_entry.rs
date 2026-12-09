//! Entering and editing services – ported from the service tests of tests/test_web.py and test_web_m3.py
//! (the logic moved from the web views into `domain::entry`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::doc_markdown,
    clippy::needless_pass_by_value,
    clippy::assert_is_empty
)] // test code

use dienstwerk_core::db;
use dienstwerk_core::domain::entry::{self, Filter, LimitAction, NoteKind, Parsed, ServiceForm, StatusFilter};
use dienstwerk_core::domain::{catalog, services};
use dienstwerk_core::types::{Cents, Date, ServiceStatus, Settlement};
use rusqlite::Connection;

const TODAY: &str = "2025-06-01";

fn d(iso: &str) -> Date {
    Date::parse_iso(iso).unwrap()
}

fn setup() -> (Connection, String) {
    let conn = Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    db::migrate(&conn).unwrap();
    let venue = catalog::ensure_venue(&conn, "Eidenberg").unwrap();
    catalog::ensure_venue(&conn, "Musterort").unwrap();
    (conn, venue)
}

fn form(venue: &str, date: &str, time: &str, note: &str) -> ServiceForm {
    ServiceForm {
        date: date.into(),
        start_time: time.into(),
        venue_id: venue.into(),
        note: note.into(),
        ..ServiceForm::default()
    }
}

fn parse(conn: &Connection, f: &ServiceForm, id: Option<&str>) -> Parsed {
    entry::parse_form(conn, f, id, d(TODAY)).unwrap().unwrap()
}

/// Save like the window does: refused (`None`) while the daily limit needs a decision and none was given.
fn enter(conn: &Connection, f: &ServiceForm, action: Option<LimitAction>) -> Option<entry::Saved> {
    let p = parse(conn, f, None);
    if action.is_none() && entry::limit_check(conn, &p, None, None).unwrap().is_some() {
        return None;
    }
    Some(entry::save(conn, p, None, action.as_ref()).unwrap())
}

fn rows(conn: &Connection, sql: &str) -> Vec<Vec<String>> {
    let mut stmt = conn.prepare(sql).unwrap();
    let n = stmt.column_count();
    stmt.query_map([], |r| {
        (0..n)
            .map(|i| {
                Ok(match r.get_ref(i)? {
                    rusqlite::types::ValueRef::Null => "NULL".to_owned(),
                    rusqlite::types::ValueRef::Integer(v) => v.to_string(),
                    v => v.as_str()?.to_owned(),
                })
            })
            .collect()
    })
    .unwrap()
    .map(Result::unwrap)
    .collect()
}

#[test]
fn quick_entry_creates_service_with_defaults() {
    let (conn, venue) = setup();
    let saved = enter(&conn, &form(&venue, "20.4.2025", "10:00", "Ostersonntag"), None).unwrap();
    assert_eq!(saved.number, 1);
    assert_eq!(
        rows(
            &conn,
            "SELECT number, date, start_time, fee_cents, note, settlement FROM service"
        ),
        [["1", "2025-04-20", "10:00", "2000", "Ostersonntag", "form"]]
    );
    // short forms as typed in the field
    let p = parse(&conn, &form(&venue, "6.1.", "930", ""), None);
    assert_eq!(
        (p.date, p.start_time.unwrap().text()),
        (d("2025-01-06"), "09:30".to_owned())
    );
}

#[test]
fn validation_errors_name_the_fields() {
    let (conn, venue) = setup();
    let f = ServiceForm {
        fee: "zwanzig".into(),
        ..form(&venue, "31.02.2025", "", "bleibt erhalten")
    };
    let errors = entry::parse_form(&conn, &f, None, d(TODAY)).unwrap().unwrap_err();
    assert!(errors["date"].contains("kein existierendes Datum"), "{errors:?}");
    assert!(errors["fee"].contains("kein gültiger Betrag"), "{errors:?}");
    let errors = entry::parse_form(&conn, &form("", "1.1.2025", "", ""), None, d(TODAY))
        .unwrap()
        .unwrap_err();
    assert_eq!(errors["venue_id"], "Bitte einen Ort wählen.");
}

#[test]
fn day_limit_suggests_saturday_and_shift_works() {
    let (conn, venue) = setup();
    enter(&conn, &form(&venue, "2025-04-20", "10:00", "Ostersonntag"), None).unwrap();
    let night = form(&venue, "2025-04-20", "05:30", "Osternacht");
    assert!(enter(&conn, &night, None).is_none(), "a decision is needed");
    let advice = entry::limit_check(&conn, &parse(&conn, &night, None), None, None)
        .unwrap()
        .unwrap();
    assert!(
        advice
            .text()
            .contains("auf den Vortag (Samstag, 19.04.2025) verschieben"),
        "{}",
        advice.text()
    );
    assert!(advice.text().contains("10,00 € weniger"));
    enter(&conn, &night, Some(LimitAction::Shift("pending".into()))).unwrap();
    assert_eq!(
        rows(&conn, "SELECT date, note, fee_cents FROM service ORDER BY number"),
        [
            ["2025-04-20", "Ostersonntag", "2000"],
            ["2025-04-19", "Osternacht", "2000"]
        ]
    );
}

#[test]
fn day_limit_can_move_the_existing_service() {
    let (conn, venue) = setup();
    let night = enter(&conn, &form(&venue, "2025-04-20", "21:00", "Osternacht"), None).unwrap();
    enter(
        &conn,
        &form(&venue, "2025-04-20", "10:00", "Ostersonntag"),
        Some(LimitAction::Shift(night.id)),
    )
    .unwrap();
    assert_eq!(
        rows(&conn, "SELECT note, date FROM service ORDER BY number"),
        [["Osternacht", "2025-04-19"], ["Ostersonntag", "2025-04-20"]]
    );
}

#[test]
fn day_limit_reduce_or_cash() {
    let (conn, venue) = setup();
    enter(&conn, &form(&venue, "2025-04-20", "10:00", "Ostersonntag"), None).unwrap();
    let saved = enter(
        &conn,
        &form(&venue, "2025-04-20", "05:30", "Osternacht"),
        Some(LimitAction::Reduce),
    )
    .unwrap();
    assert_eq!(
        rows(&conn, "SELECT fee_cents FROM service WHERE note = 'Osternacht'"),
        [["1000"]]
    );
    assert_eq!(saved.notes[0].0, NoteKind::Warning);
    assert!(saved.notes[0].1.contains("10,00 € weniger"));
    let saved = enter(
        &conn,
        &form(&venue, "2025-04-20", "18:00", "Vesper"),
        Some(LimitAction::Cash),
    )
    .unwrap();
    assert_eq!(
        rows(&conn, "SELECT settlement, fee_cents FROM service WHERE note = 'Vesper'"),
        [["cash", "2000"]]
    );
    assert!(saved.notes[0].1.contains("bar ohne Formular"));
}

#[test]
fn edit_and_number_change() {
    let (conn, venue) = setup();
    let first = enter(&conn, &form(&venue, "2025-04-20", "10:00", ""), None).unwrap();
    let second = enter(&conn, &form(&venue, "2025-05-01", "", ""), None).unwrap();
    let edited = ServiceForm {
        fee: "25".into(),
        ..form(&venue, "21.04.2025", "", "Ostermontag")
    };
    entry::save(&conn, parse(&conn, &edited, Some(&first.id)), Some(&first.id), None).unwrap();
    assert_eq!(
        rows(
            &conn,
            "SELECT date, start_time, fee_cents, note FROM service WHERE number = 1"
        ),
        [["2025-04-21", "NULL", "2500", "Ostermontag"]]
    );
    let taken = ServiceForm {
        change_number: true,
        number: "1".into(),
        ..form(&venue, "2025-05-01", "", "")
    };
    let errors = entry::parse_form(&conn, &taken, Some(&second.id), d(TODAY))
        .unwrap()
        .unwrap_err();
    assert!(errors["number"].contains("bereits vergeben"));
    let free = ServiceForm {
        number: "7".into(),
        ..taken
    };
    entry::save(&conn, parse(&conn, &free, Some(&second.id)), Some(&second.id), None).unwrap();
    assert_eq!(
        rows(&conn, "SELECT number FROM service ORDER BY number"),
        [["1"], ["7"]]
    );
}

#[test]
fn delete_restore_and_trash() {
    let (conn, venue) = setup();
    let saved = enter(&conn, &form(&venue, "2025-04-20", "10:00", ""), None).unwrap();
    assert_eq!(entry::delete(&conn, &saved.id).unwrap(), 1);
    assert_eq!(entry::trash(&conn).unwrap().len(), 1);
    assert_eq!(entry::list(&conn, &Filter::default()).unwrap().0.len(), 0);
    assert_eq!(entry::restore(&conn, &saved.id).unwrap(), 1);
    assert!(entry::trash(&conn).unwrap().is_empty());
    let next = enter(&conn, &form(&venue, "2025-06-01", "", ""), None).unwrap();
    assert_eq!(next.number, 2, "numbers are never reused");
    // a service of a deleted venue can't come back before the venue does
    entry::delete(&conn, &next.id).unwrap();
    conn.execute(
        "UPDATE venue SET deleted_at = '2025-06-02T00:00:00.000Z' WHERE id = ?1",
        [&venue],
    )
    .unwrap();
    let err = entry::restore(&conn, &next.id).unwrap_err().to_string();
    assert!(err.contains("wurde gelöscht"), "{err}");
}

#[test]
fn filters_and_totals() {
    let (conn, venue) = setup();
    enter(&conn, &form(&venue, "2025-04-20", "10:00", "Ostersonntag"), None).unwrap();
    enter(&conn, &form(&venue, "2024-12-25", "", "Christtag"), None).unwrap();
    let notes = |f: Filter| -> Vec<String> {
        entry::list(&conn, &f)
            .unwrap()
            .0
            .into_iter()
            .map(|r| r.note.unwrap_or_default())
            .collect()
    };
    assert_eq!(
        notes(Filter {
            year: Some(2024),
            ..Filter::default()
        }),
        ["Christtag"]
    );
    assert_eq!(
        notes(Filter {
            search: Some("OSTER".into()),
            ..Filter::default()
        }),
        ["Ostersonntag"]
    );
    let f = Filter {
        status: Some(StatusFilter::Only(ServiceStatus::Open)),
        date: Some(d("2024-12-25")),
        ..Filter::default()
    };
    assert_eq!(notes(f), ["Christtag"]);
    assert_eq!(
        notes(Filter::default()),
        ["Christtag", "Ostersonntag"],
        "newest number first"
    );
    assert_eq!(
        notes(Filter {
            sort: entry::Sort::DateAsc,
            ..Filter::default()
        }),
        ["Christtag", "Ostersonntag"]
    );
    let (_, totals) = entry::list(&conn, &Filter::default()).unwrap();
    assert_eq!((totals.count, totals.sum, totals.open), (2, Cents(4000), Cents(4000)));
    // when, compared with a day: both were entered today (in the test: after both dates)
    let when = |w| {
        notes(Filter {
            when: Some(w),
            ..Filter::default()
        })
    };
    assert_eq!(when(entry::When::Ahead(d("2025-01-01"))), ["Ostersonntag"]);
    assert_eq!(when(entry::When::Today(d("2025-04-20"))), ["Ostersonntag"]);
    assert!(
        when(entry::When::Arrived(d("2030-01-01"))).is_empty(),
        "entered after the day"
    );
    conn.execute("UPDATE service SET created_at = '2024-11-01T10:00:00.000Z'", [])
        .unwrap();
    assert_eq!(when(entry::When::Arrived(d("2025-01-06"))), ["Christtag"]);
    assert_eq!(
        when(entry::When::Arrived(d("2030-01-01"))),
        ["Christtag", "Ostersonntag"]
    );
    assert_eq!(
        notes(Filter {
            settlement: Some(Settlement::Cash),
            ..Filter::default()
        }),
        Vec::<String>::new()
    );
}

#[test]
fn live_warnings_report_duplicate_limit_and_future() {
    let (conn, venue) = setup();
    enter(&conn, &form(&venue, "2025-04-20", "10:00", "Ostersonntag"), None).unwrap();
    let p = parse(&conn, &form(&venue, "2025-04-20", "10:00", ""), None);
    let warnings = entry::warnings(&conn, &p, None, d(TODAY)).unwrap();
    assert!(warnings.iter().any(|w| w.contains("doppelt")), "{warnings:?}");
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("Tageslimit") && w.contains("Samstag")),
        "{warnings:?}"
    );
    let future = parse(&conn, &form(&venue, "2025-07-01", "", ""), None);
    assert!(
        entry::warnings(&conn, &future, None, d(TODAY))
            .unwrap()
            .contains(&"Das Datum liegt in der Zukunft.".to_owned())
    );
}

#[test]
fn resolve_existing_day_limit_from_the_overview() {
    let (conn, venue) = setup();
    enter(&conn, &form(&venue, "2025-04-20", "10:00", "Ostersonntag"), None).unwrap();
    let night = enter(
        &conn,
        &form(&venue, "2025-04-20", "05:30", "Osternacht"),
        Some(LimitAction::Cash),
    )
    .unwrap();
    conn.execute("UPDATE service SET settlement = 'form' WHERE id = ?1", [&night.id])
        .unwrap(); // now over the limit
    let (kind, text) = entry::resolve_day_limit(&conn, d("2025-04-20"), None, &format!("shift:{}", night.id)).unwrap();
    assert_eq!(kind, NoteKind::Info);
    assert!(text.contains("auf Samstag, 19.04.2025 verschoben"), "{text}");
    let (_, text) = entry::resolve_day_limit(&conn, d("2025-04-20"), None, "shift:x").unwrap();
    assert_eq!(text, "Für diesen Tag ist nichts mehr zu tun.");
}

#[test]
fn venue_entry_data_most_used_first_with_defaults() {
    let (conn, venue) = setup();
    enter(&conn, &form(&venue, "2025-04-20", "10:00", ""), None).unwrap();
    let venues = services::venue_entry_data(&conn, None).unwrap();
    assert_eq!(venues[0].name, "Eidenberg");
    assert_eq!(
        (venues[0].uses, venues[0].fee, venues[0].time.map(|t| t.text())),
        (1, Cents(2000), Some("10:00".into()))
    );
    assert_eq!(services::last_used_venue_id(&conn).unwrap(), Some(venue));
}
