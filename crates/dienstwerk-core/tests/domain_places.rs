//! Venues and payers as edited by the user – ported from the catalog tests of tests/test_web.py.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::doc_markdown)] // test code

use dienstwerk_core::db;
use dienstwerk_core::domain::catalog;
use dienstwerk_core::domain::entry::{self, ServiceForm};
use dienstwerk_core::domain::places::{self, NEW_PAYER, PayerForm, VenueForm};
use dienstwerk_core::types::{Cents, Date};
use rusqlite::Connection;

fn setup() -> (Connection, String) {
    let conn = Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    db::migrate(&conn).unwrap();
    let venue = catalog::ensure_venue(&conn, "Eidenberg").unwrap();
    catalog::ensure_venue(&conn, "Musterort").unwrap();
    (conn, venue)
}

fn payer_id(conn: &Connection, short: &str) -> String {
    conn.query_row("SELECT id FROM payer WHERE short_name = ?1", [short], |r| r.get(0))
        .unwrap()
}

fn add_service(conn: &Connection, venue: &str, date: &str) {
    let today = Date::parse_iso("2025-12-31").unwrap();
    let form = ServiceForm {
        date: date.into(),
        venue_id: venue.into(),
        ..ServiceForm::default()
    };
    let p = entry::parse_form(conn, &form, None, today).unwrap().unwrap();
    entry::save(conn, p, None, None).unwrap();
}

#[test]
fn create_venue_with_new_payer_and_change_payer() {
    let (conn, _) = setup();
    let form = VenueForm {
        name: "St. Anna".into(),
        default_payer_id: NEW_PAYER.into(),
        new_payer_short: "Nordtal".into(),
        new_payer_name: "Pfarrteilgemeinde Nordtal".into(),
        default_fee: "25".into(),
        default_time: "930".into(),
        ..VenueForm::default()
    };
    let saved = places::save_venue(&conn, &form, None).unwrap().unwrap();
    let anna = places::venues(&conn)
        .unwrap()
        .into_iter()
        .find(|v| v.name == "St. Anna")
        .unwrap();
    assert_eq!(
        (anna.payer_short.as_str(), anna.fee, anna.time.map(|t| t.text())),
        ("Nordtal", Some(Cents(2500)), Some("09:30".into()))
    );
    add_service(&conn, &saved.id, "2025-07-01");
    let fee: i64 = conn
        .query_row("SELECT fee_cents FROM service", [], |r| r.get(0))
        .unwrap();
    assert_eq!(fee, 2500, "the venue's default fee");

    let change = VenueForm {
        default_payer_id: payer_id(&conn, "Eidenberg"),
        active: true,
        apply_to_open: true,
        ..form
    };
    let again = places::save_venue(&conn, &change, Some(&saved.id)).unwrap().unwrap();
    assert!(again.payer_changed && again.moved == 1);
    let payer: String = conn
        .query_row(
            "SELECT p.short_name FROM service s JOIN payer p ON p.id = s.payer_id",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(payer, "Eidenberg");
}

#[test]
fn venue_name_unique_and_payer_short_name_safe_for_file_names() {
    let (conn, _) = setup();
    let form = VenueForm {
        name: "Eidenberg".into(),
        default_payer_id: NEW_PAYER.into(),
        new_payer_short: "X".into(),
        ..VenueForm::default()
    };
    let errors = places::save_venue(&conn, &form, None).unwrap().unwrap_err();
    assert!(errors["name"].contains("bereits einen Ort"), "{errors:?}");
    let errors = places::save_payer(
        &conn,
        &PayerForm {
            short_name: "A/B".into(),
            ..PayerForm::default()
        },
        None,
    )
    .unwrap()
    .unwrap_err();
    assert!(errors["short_name"].contains("Dateinamen"), "{errors:?}");
    let errors = places::save_payer(
        &conn,
        &PayerForm {
            short_name: "Musterort".into(),
            ..PayerForm::default()
        },
        None,
    )
    .unwrap()
    .unwrap_err();
    assert!(errors["short_name"].contains("bereits einen Zahler"), "{errors:?}");
}

#[test]
fn used_venues_and_payers_cannot_be_deleted() {
    let (conn, venue) = setup();
    add_service(&conn, &venue, "2025-04-20");
    assert!(
        places::delete_venue(&conn, &venue)
            .unwrap_err()
            .to_string()
            .contains("kann nicht gelöscht werden")
    );
    let musterort = places::venues(&conn)
        .unwrap()
        .into_iter()
        .find(|v| v.name == "Musterort")
        .unwrap();
    assert_eq!(places::delete_venue(&conn, &musterort.id).unwrap(), "Musterort");
    assert!(
        places::delete_payer(&conn, &payer_id(&conn, "Eidenberg"))
            .unwrap_err()
            .to_string()
            .contains("wird noch verwendet")
    );
    // the payer of the deleted venue is now unused
    assert_eq!(
        places::delete_payer(&conn, &payer_id(&conn, "Musterort")).unwrap(),
        "Musterort"
    );
    assert_eq!(places::payers(&conn).unwrap().len(), 1);
}

#[test]
fn payer_cycle_is_rejected() {
    let (conn, _) = setup();
    let (eid, must) = (payer_id(&conn, "Eidenberg"), payer_id(&conn, "Musterort"));
    let form = PayerForm {
        short_name: "Eidenberg".into(),
        parent_id: must.clone(),
        active: true,
        ..PayerForm::default()
    };
    places::save_payer(&conn, &form, Some(&eid)).unwrap().unwrap();
    let back = PayerForm {
        short_name: "Musterort".into(),
        parent_id: eid.clone(),
        active: true,
        ..PayerForm::default()
    };
    let errors = places::save_payer(&conn, &back, Some(&must)).unwrap().unwrap_err();
    assert!(errors["parent_id"].contains("Kreis"), "{errors:?}");
    let own = PayerForm {
        short_name: "Eidenberg".into(),
        parent_id: eid.clone(),
        ..PayerForm::default()
    };
    assert!(places::save_payer(&conn, &own, Some(&eid)).unwrap().unwrap_err()["parent_id"].contains("eigene Pfarre"));
    let rows = places::payers(&conn).unwrap();
    assert_eq!(
        rows.iter()
            .find(|p| p.short_name == "Eidenberg")
            .unwrap()
            .parent_short
            .as_deref(),
        Some("Musterort")
    );
}

#[test]
fn payer_contacts_are_saved_and_e_mail_addresses_checked() {
    let (conn, _) = setup();
    let id = payer_id(&conn, "Eidenberg");
    let form = PayerForm {
        short_name: "Eidenberg".into(),
        name: "Pfarrteilgemeinde Eidenberg".into(),
        active: true,
        contact_person: " Muster Maria ".into(),
        email: "pfarre@beispiel.at;  kanzlei@beispiel.at ".into(),
        phone: "0732 000000".into(),
        address: "Kirchenplatz 1\n4000 Musterort".into(),
        note: "Pfarrbüro Di und Do".into(),
        ..PayerForm::default()
    };
    places::save_payer(&conn, &form, Some(&id)).unwrap().unwrap();
    let payer = places::payers(&conn).unwrap().into_iter().find(|p| p.id == id).unwrap();
    assert_eq!(payer.contact.person.as_deref(), Some("Muster Maria"));
    assert_eq!(
        payer.contact.email.as_deref(),
        Some("pfarre@beispiel.at, kanzlei@beispiel.at")
    );
    assert_eq!(payer.contact.phone.as_deref(), Some("0732 000000"));
    assert_eq!(payer.contact.address.as_deref(), Some("Kirchenplatz 1\n4000 Musterort"));
    assert_eq!(payer.note.as_deref(), Some("Pfarrbüro Di und Do"));

    // empty fields are stored as empty (NULL), wrong addresses are refused
    let cleared = PayerForm {
        email: String::new(),
        contact_person: String::new(),
        ..form.clone()
    };
    places::save_payer(&conn, &cleared, Some(&id)).unwrap().unwrap();
    let payer = places::payers(&conn).unwrap().into_iter().find(|p| p.id == id).unwrap();
    assert_eq!((payer.contact.email, payer.contact.person), (None, None));
    for wrong in [
        "pfarre",
        "pfarre@beispiel",
        "a@b.at, @b.at",
        "zwei worte@b.at",
        "a@@b.at",
        "a@b.",
    ] {
        let errors = places::save_payer(
            &conn,
            &PayerForm {
                email: wrong.into(),
                ..form.clone()
            },
            Some(&id),
        )
        .unwrap()
        .unwrap_err();
        assert!(errors.contains_key("email"), "{wrong}");
    }
}

#[test]
fn e_mail_lists_are_tidied() {
    assert_eq!(places::email_list(""), Some(String::new()));
    assert_eq!(places::email_list(" a@b.at "), Some("a@b.at".to_owned()));
    assert_eq!(places::email_list("a@b.at;c@d.at,"), Some("a@b.at, c@d.at".to_owned()));
    assert_eq!(places::email_list("a@b"), None);
}
