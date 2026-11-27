//! E-mail to a payer (ROADMAP D-3): placeholder values of real requests of every form type.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code

use std::path::Path;

use dienstwerk_core::db;
use dienstwerk_core::domain::mail::{self, DEFAULT_SUBJECTS, render};
use dienstwerk_core::domain::settings;

fn sample_db(dir: &Path) -> rusqlite::Connection {
    let path = dir.join("v5.sqlite");
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/schema_v5.sqlite"),
        &path,
    )
    .unwrap();
    let conn = db::connect(&path).unwrap();
    db::migrate(&conn).unwrap();
    conn
}

#[test]
fn periods_are_worded_per_form_type() {
    let dir = tempfile::tempdir().unwrap();
    let conn = sample_db(dir.path());
    let requests: Vec<(String, String)> = conn
        .prepare("SELECT id, form_type FROM pay_request WHERE deleted_at IS NULL ORDER BY number")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let quarter = regex::Regex::new(r"^Q[1-4]/\d{4}$").unwrap();
    let month = regex::Regex::new(
        r"^(Jänner|Februar|März|April|Mai|Juni|Juli|August|September|Oktober|November|Dezember) \d{4}$",
    )
    .unwrap();
    let dates = regex::Regex::new(r"^\d{2}\.\d{2}\.\d{4}( und \d{2}\.\d{2}\.\d{4})?$").unwrap();
    let mut seen = std::collections::BTreeSet::new();
    for (id, form_type) in &requests {
        let r = mail::recipient(&conn, std::slice::from_ref(id), "Muster", "Maria").unwrap();
        let period = &r.context.period;
        let ok = match form_type.as_str() {
            "quarter" => quarter.is_match(period) && r.context.form == "Quartalsformular",
            "month" => month.is_match(period) && r.context.form == "Monatsformular",
            "twoday" => dates.is_match(period) && r.context.form == "2-Tage-Formular",
            other => panic!("{other}"),
        };
        assert!(ok, "{form_type}: {period:?} / {}", r.context.form);
        assert_eq!(
            r.context.year,
            period
                .chars()
                .rev()
                .take(4)
                .collect::<String>()
                .chars()
                .rev()
                .collect::<String>()
        );
        seen.insert(form_type.clone());
    }
    assert_eq!(seen.len(), 3, "{seen:?}");
}

#[test]
fn several_requests_of_a_payer_make_one_mail() {
    let dir = tempfile::tempdir().unwrap();
    let conn = sample_db(dir.path());
    // the requests of the payer with the most of them
    let (payer, ids): (String, String) = conn
        .query_row(
            "SELECT payer_id, group_concat(id) FROM pay_request WHERE deleted_at IS NULL \
             GROUP BY payer_id ORDER BY COUNT(*) DESC LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    let ids: Vec<String> = ids.split(',').map(str::to_owned).collect();
    assert!(ids.len() > 1);
    let r = mail::recipient(&conn, &ids, "Muster", "Maria").unwrap();
    assert_eq!(r.payer_id, payer);
    assert!(
        r.context.period.contains(", ") || r.context.form.contains(" und "),
        "{:?}",
        r.context
    );
    let subject = render(DEFAULT_SUBJECTS[0], &r.context);
    assert!(
        subject.starts_with(&format!(
            "Muster - Freiwilligenpauschale - {} - ",
            r.context.payer_short
        )),
        "{subject}"
    );
}

#[test]
fn presets_default_to_the_built_in_ones_and_keep_the_chosen_one() {
    let dir = tempfile::tempdir().unwrap();
    let conn = sample_db(dir.path());
    let (list, chosen) = mail::subjects(&conn).unwrap();
    assert_eq!(list, DEFAULT_SUBJECTS);
    assert_eq!(chosen, DEFAULT_SUBJECTS[0]);
    let own = vec!["{payer_short} {period}".to_owned(), DEFAULT_SUBJECTS[1].to_owned()];
    settings::set(&conn, "mail.subjects", &serde_json::json!(own)).unwrap();
    settings::set(&conn, "mail.subject", &serde_json::json!(own[0])).unwrap();
    assert_eq!(mail::subjects(&conn).unwrap(), (own.clone(), own[0].clone()));
    // a chosen subject no longer in the list falls back to the first
    settings::set(&conn, "mail.subject", &serde_json::json!("weg")).unwrap();
    assert_eq!(mail::subjects(&conn).unwrap().1, own[0]);
    assert!(mail::body(&conn).unwrap().contains("{period}"));
}
