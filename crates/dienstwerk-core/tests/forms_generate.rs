//! The XLSX filler and generating request files – ported from tests/test_forms.py and the file parts of
//! test_requests_payments.py, test_quarters.py and test_twoday.py.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::doc_markdown,
    clippy::assert_is_empty
)] // test code

#[path = "common/local_forms.rs"]
mod local_forms;

use std::collections::BTreeSet;
use std::io::{Cursor, Read};
use std::path::Path;

use dienstwerk_core::db;
use dienstwerk_core::domain::form_rules::{Exceptions, Mode};
use dienstwerk_core::domain::requests::{self, FormGroup, FormOptions};
use dienstwerk_core::domain::services::{self, NewService};
use dienstwerk_core::domain::{DomainError, catalog, settings};
use dienstwerk_core::forms::{self, FormData, FormError};
use dienstwerk_core::profile::Profile;
use dienstwerk_core::types::{Cents, Date, FormType, PaymentMethod, TimeOfDay};
use regex::Regex;
use rusqlite::Connection;
use serde_json::json;

const MONTH: Mode = Mode::Fixed(FormType::Month);

fn profile() -> Profile {
    Profile {
        surname: "Muster".into(),
        given_name: "Maria".into(),
        svnr: "1237010180".into(),
        birth_date: "01.01.1980".into(),
        address: "Hauptstraße 1, 4000 Musterort".into(),
        iban: "AT61 1904 3002 3457 3201".into(),
        ..Profile::default()
    }
}

fn fake(method: PaymentMethod) -> FormData {
    FormData {
        name: "Muster Maria".into(),
        svnr: "1237010180".into(),
        birth_date: "01.01.1980".into(),
        address: "Hauptstraße 1 & 2, 4000 Musterort".into(),
        activity: "Organist:in".into(),
        month_name: "Jänner".into(),
        year: 2026,
        payment_method: method,
        iban: "AT61 1904 3002 3457 3201".into(),
        sign_date: "05.02.2026".into(),
        signature: "Maria Muster".into(),
        ..FormData::default()
    }
}

/// (name, decompressed content) of every part, plus the raw compressed bytes.
fn parts(bytes: &[u8]) -> Vec<(String, Vec<u8>, Vec<u8>)> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    (0..zip.len())
        .map(|i| {
            let mut raw = Vec::new();
            zip.by_index_raw(i).unwrap().read_to_end(&mut raw).unwrap();
            let mut f = zip.by_index(i).unwrap();
            let mut data = Vec::new();
            f.read_to_end(&mut data).unwrap();
            (f.name().unwrap().into_owned(), data, raw)
        })
        .collect()
}

fn part(bytes: &[u8], name: &str) -> String {
    let (_, data, _) = parts(bytes).into_iter().find(|(n, _, _)| n == name).unwrap();
    String::from_utf8(data).unwrap()
}

/// The value of a cell: inline text or number, `None` when empty.
fn cell(sheet: &str, r: &str) -> Option<String> {
    let re = Regex::new(&format!(r#"(?s)<c r="{r}"[^>]*?(?:/>|>(.*?)</c>)"#)).unwrap();
    let body = re.captures(sheet)?.get(1)?.as_str().to_owned();
    let value = Regex::new(r"<t[^>]*>(.*?)</t>|<v>(.*?)</v>").unwrap();
    let c = value.captures(&body)?;
    Some(c.get(1).or(c.get(2))?.as_str().to_owned())
}

fn checked_boxes(bytes: &[u8]) -> (BTreeSet<String>, usize) {
    let ctrl = parts(bytes)
        .into_iter()
        .filter(|(n, d, _)| {
            n.starts_with("xl/ctrlProps/") && String::from_utf8_lossy(d).contains(r#"checked="Checked""#)
        })
        .map(|(n, _, _)| n)
        .collect();
    (
        ctrl,
        part(bytes, "xl/drawings/vmlDrawing1.vml")
            .matches("<x:Checked>1</x:Checked>")
            .count(),
    )
}

fn set(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|s| (*s).to_owned()).collect()
}

// ---------------------------------------------------------------- filler

#[test]
fn fill_transfer() {
    let Some(dirs) = local_forms::dirs() else { return };
    let tpl = forms::load_template(forms::DEFAULT_TEMPLATE, &dirs).unwrap();
    let data = FormData {
        day_amounts: [(6, Cents(2000)), (11, Cents(2000)), (25, Cents(1050))].into(),
        ..fake(PaymentMethod::Transfer)
    };
    let content = forms::fill(&tpl, &data).unwrap();
    let sheet = part(&content, "xl/worksheets/sheet1.xml");
    let get = |r| cell(&sheet, r);
    assert_eq!(get("E3").as_deref(), Some("Muster Maria"));
    assert!(sheet.contains(r#"<c r="E4" s="#) && get("E4").as_deref() == Some("1237010180"));
    assert!(!Regex::new(r#"<c r="E4"[^>]*t="inlineStr""#).unwrap().is_match(&sheet)); // numeric
    assert_eq!(get("E6").as_deref(), Some("Hauptstraße 1 &amp; 2, 4000 Musterort"));
    assert_eq!(
        (get("B9"), get("C10"), get("L10")),
        (Some("Organist:in".into()), Some("Jänner".into()), Some("2026".into()))
    );
    assert_eq!(
        (get("S11"), get("D12"), get("P13")),
        (Some("20".into()), Some("20".into()), Some("10.5".into()))
    );
    assert_eq!(get("E26").as_deref(), Some("AT61 1904 3002 3457 3201"));
    assert_eq!(
        (get("B31"), get("Q31")),
        (Some("05.02.2026".into()), Some("Maria Muster".into()))
    );
    assert!(
        Regex::new(r#"<c r="M15"[^>]*><f>D11\+[^<]+</f><v>50.5</v></c>"#)
            .unwrap()
            .is_match(&sheet)
    );
    assert!(part(&content, "xl/workbook.xml").contains(r#"fullCalcOnLoad="1""#));
    assert_eq!(
        checked_boxes(&content),
        (set(&["xl/ctrlProps/ctrlProp3.xml", "xl/ctrlProps/ctrlProp4.xml"]), 2)
    );
}

#[test]
fn fill_cash_checks_cash_box_and_omits_iban() {
    let Some(dirs) = local_forms::dirs() else { return };
    let tpl = forms::load_template(forms::DEFAULT_TEMPLATE, &dirs).unwrap();
    let data = FormData {
        day_amounts: [(1, Cents(2000))].into(),
        ..fake(PaymentMethod::Cash)
    };
    let content = forms::fill(&tpl, &data).unwrap();
    assert_eq!(
        checked_boxes(&content),
        (set(&["xl/ctrlProps/ctrlProp2.xml", "xl/ctrlProps/ctrlProp4.xml"]), 2)
    );
    assert_eq!(cell(&part(&content, "xl/worksheets/sheet1.xml"), "E26"), None);
}

#[test]
fn only_the_intended_parts_change_and_the_rest_is_copied_raw() {
    let Some(dirs) = local_forms::dirs() else { return };
    for (id, data, changed) in [
        (
            forms::DEFAULT_TEMPLATE,
            FormData {
                day_amounts: [(2, Cents(2000))].into(),
                ..fake(PaymentMethod::Transfer)
            },
            ["xl/ctrlProps/ctrlProp3.xml", "xl/ctrlProps/ctrlProp4.xml"],
        ),
        (
            forms::TWODAY_TEMPLATE,
            FormData {
                entries: vec![("12.06.2026".into(), Cents(2000))],
                ..fake(PaymentMethod::Cash)
            },
            ["xl/ctrlProps/ctrlProp2.xml", "xl/ctrlProps/ctrlProp4.xml"],
        ),
    ] {
        let tpl = forms::load_template(id, &dirs).unwrap();
        let content = forms::fill(&tpl, &data).unwrap();
        let (original, filled) = (parts(&tpl.bytes), parts(&content));
        let names = |p: &[(String, Vec<u8>, Vec<u8>)]| p.iter().map(|(n, _, _)| n.clone()).collect::<Vec<_>>();
        assert_eq!(names(&original), names(&filled));
        let differ: BTreeSet<String> = original
            .iter()
            .zip(&filled)
            .filter(|(a, b)| a.1 != b.1)
            .map(|(a, _)| a.0.clone())
            .collect();
        let mut expected = set(&[
            "xl/workbook.xml",
            "xl/worksheets/sheet1.xml",
            "xl/drawings/vmlDrawing1.vml",
        ]);
        expected.extend(changed.iter().map(|s| (*s).to_owned()));
        assert_eq!(differ, expected, "{id}");
        for ((name, _, raw_a), (_, _, raw_b)) in original.iter().zip(&filled) {
            // the three checkbox parts are always rewritten (an unchecked one recompressed) – as in Python
            let rewritten =
                expected.contains(name) || ["ctrlProp2", "ctrlProp3", "ctrlProp4"].iter().any(|c| name.contains(c));
            if !rewritten {
                assert_eq!(raw_a, raw_b, "{id}: {name} not copied raw");
            }
        }
        assert!(names(&filled).contains(&"xl/media/image1.jpeg".to_owned())); // logo still there
    }
}

fn form_error(result: Result<Vec<u8>, FormError>) -> String {
    match result {
        Err(FormError::Invalid(text)) => text,
        other => panic!("expected a form error, got {other:?}"),
    }
}

#[test]
fn amounts_and_rows_beyond_the_form_are_refused() {
    let Some(dirs) = local_forms::dirs() else { return };
    let month = forms::load_template(forms::DEFAULT_TEMPLATE, &dirs).unwrap();
    let over = FormData {
        day_amounts: [(3, Cents(4000))].into(),
        ..fake(PaymentMethod::Transfer)
    };
    assert_eq!(
        form_error(forms::fill(&month, &over)),
        "Am 3. ergäben sich 40 € – das Formular erlaubt höchstens 30 € pro Tag."
    );
    let quarter = forms::load_template(forms::QUARTER_TEMPLATE, &dirs).unwrap();
    let nine = FormData {
        entries: (1..=9).map(|i| (format!("0{i}.01.2026"), Cents(2000))).collect(),
        ..fake(PaymentMethod::Transfer)
    };
    assert!(form_error(forms::fill(&quarter, &nine)).contains("nur 8 Zeilen"));
    let twoday = forms::load_template(forms::TWODAY_TEMPLATE, &dirs).unwrap();
    let three = FormData {
        entries: vec![("12.06.2026".into(), Cents(1000)); 3],
        ..fake(PaymentMethod::Transfer)
    };
    assert!(form_error(forms::fill(&twoday, &three)).contains("nur 2 Zeilen"));
    let over_row = FormData {
        entries: vec![("12.06.2026".into(), Cents(3050))],
        ..fake(PaymentMethod::Transfer)
    };
    assert!(form_error(forms::fill(&twoday, &over_row)).starts_with("Am 12.06.2026 ergäben sich 30.5 €"));
    let unknown = FormData {
        payment_method: PaymentMethod::Unknown,
        ..fake(PaymentMethod::Transfer)
    };
    assert_eq!(
        form_error(forms::fill(&month, &unknown)),
        "Unbekannte Zahlungsart unknown"
    );
}

#[test]
fn quarter_and_two_day_cached_totals() {
    let Some(dirs) = local_forms::dirs() else { return };
    let tpl = forms::load_template(forms::TWODAY_TEMPLATE, &dirs).unwrap();
    let data = FormData {
        entries: vec![("12.06.2026".into(), Cents(2000))],
        ..fake(PaymentMethod::Cash)
    };
    let sheet = part(&forms::fill(&tpl, &data).unwrap(), "xl/worksheets/sheet1.xml");
    assert!(
        Regex::new(r#"<c r="M13"[^>]*><f>I11\+I12</f><v>20</v></c>"#)
            .unwrap()
            .is_match(&sheet)
    );
}

// ---------------------------------------------------------------- generating requests

fn db() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    db::migrate(&conn).unwrap();
    conn
}

fn d(iso: &str) -> Date {
    Date::parse_iso(iso).unwrap()
}

fn svc(conn: &Connection, venue: &str, date: &str, time: Option<&str>, fee: Option<i64>) -> String {
    services::create_service(
        conn,
        &NewService {
            start_time: time.and_then(TimeOfDay::parse),
            fee: fee.map(Cents),
            ..NewService::new(d(date), venue)
        },
    )
    .unwrap()
}

fn options(sign: &str) -> FormOptions {
    FormOptions {
        activity: "Organist:in".into(),
        sign_date: d(sign),
        payment_method: PaymentMethod::Transfer,
    }
}

fn groups(conn: &Connection, ids: &[String], mode: Mode, today: &str) -> Vec<FormGroup> {
    requests::build_groups(conn, ids, Exceptions::default(), mode, d(today)).unwrap()
}

fn statuses(conn: &Connection) -> Vec<(i64, String)> {
    let mut stmt = conn
        .prepare("SELECT number, status FROM v_service ORDER BY number")
        .unwrap();
    stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn xlsx_files(dir: &Path) -> Vec<String> {
    fn walk(dir: &Path, out: &mut Vec<String>) {
        for e in std::fs::read_dir(dir).unwrap().map(Result::unwrap) {
            if e.path().is_dir() {
                if e.file_name() != forms::TEMPLATE_FOLDER {
                    walk(&e.path(), out);
                }
            } else if e.path().extension().is_some_and(|x| x == "xlsx") {
                out.push(e.file_name().to_string_lossy().into_owned());
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, &mut out);
    out
}

#[test]
fn create_void_and_unique_file_names() {
    let (conn, dir) = (db(), tempfile::tempdir().unwrap());
    if !local_forms::install(dir.path()) {
        return;
    }
    let a = catalog::ensure_venue(&conn, "Eidenberg").unwrap();
    let b = catalog::ensure_venue(&conn, "Musterort").unwrap();
    let ids = vec![
        svc(&conn, &a, "2026-01-06", None, None),
        svc(&conn, &a, "2026-01-11", None, None),
        svc(&conn, &b, "2026-01-18", None, None),
    ];
    let created = requests::create_requests(
        &conn,
        &groups(&conn, &ids, MONTH, "2026-02-02"),
        &profile(),
        &options("2026-02-02"),
        dir.path(),
    )
    .unwrap();
    let names: Vec<&str> = created.iter().map(|c| c.file_name.as_str()).collect();
    assert_eq!(
        names,
        [
            "requests/2026/Muster_Eidenberg_2026_Jän.xlsx",
            "requests/2026/Muster_Musterort_2026_Jän.xlsx"
        ]
    );
    assert!(created.iter().all(|c| dir.path().join(&c.file_name).exists()));
    assert_eq!(statuses(&conn)[0].1, "draft");
    let (sha, template, form_json): (String, String, String) = conn
        .query_row(
            "SELECT file_sha256, template_id, form_json FROM pay_request WHERE id = ?1",
            [&created[0].request_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(
        sha,
        forms::sha256_hex(&std::fs::read(dir.path().join(&created[0].file_name)).unwrap())
    );
    assert_eq!(template, "linz_kfp_v1");
    assert_eq!(
        form_json,
        r#"{"activity": "Organist:in", "sign_date": "2026-02-02", "payment_method": "transfer"}"#
    );
    let content = std::fs::read(dir.path().join(&created[0].file_name)).unwrap();
    let sheet = part(&content, "xl/worksheets/sheet1.xml");
    assert_eq!(
        (cell(&sheet, "S11"), cell(&sheet, "D12")),
        (Some("20".into()), Some("20".into()))
    );
    assert_eq!(cell(&sheet, "B31").as_deref(), Some("02.02.2026"));

    requests::submit(&conn, &created[0].request_id, d("2026-02-03")).unwrap();
    requests::void(&conn, &created[1].request_id).unwrap();
    let again = requests::create_requests(
        &conn,
        &groups(&conn, &ids[2..], MONTH, "2026-02-02"),
        &profile(),
        &options("2026-02-02"),
        dir.path(),
    )
    .unwrap();
    assert_eq!(again[0].file_name, "requests/2026/Muster_Musterort_2026_Jän_2.xlsx");
}

#[test]
fn day_limit_blocks_generation_and_failures_remove_written_files() {
    let (conn, dir) = (db(), tempfile::tempdir().unwrap());
    if !local_forms::install(dir.path()) {
        return;
    }
    let a = catalog::ensure_venue(&conn, "Eidenberg").unwrap();
    let b = catalog::ensure_venue(&conn, "Musterort").unwrap();
    let ids = vec![
        svc(&conn, &a, "2026-01-06", None, None),
        svc(&conn, &a, "2026-01-06", Some("18:00"), None),
    ];
    let g = groups(&conn, &ids, MONTH, "2026-02-02");
    match requests::create_requests(&conn, &g, &profile(), &options("2026-02-02"), dir.path()) {
        Err(DomainError::Invalid(text)) => assert!(text.contains("Tageslimit"), "{text}"),
        other => panic!("{other:?}"),
    }
    assert!(xlsx_files(dir.path()).is_empty());

    // The second form fails (more than the form allows per day, with a raised limit setting): the first file
    // is removed again and nothing is recorded.
    settings::set(&conn, "limit_day_cents", &json!(5000)).unwrap();
    let ids = vec![
        svc(&conn, &a, "2026-01-11", None, None),
        svc(&conn, &b, "2026-01-18", None, Some(4000)),
    ];
    let g = groups(&conn, &ids, MONTH, "2026-02-02");
    assert_eq!(g.len(), 2);
    assert!(matches!(
        requests::create_requests(&conn, &g, &profile(), &options("2026-02-02"), dir.path()),
        Err(DomainError::Form(FormError::Invalid(_)))
    ));
    assert!(xlsx_files(dir.path()).is_empty());
}

#[test]
fn regenerate_a_paper_request() {
    let (conn, dir) = (db(), tempfile::tempdir().unwrap());
    if !local_forms::install(dir.path()) {
        return;
    }
    let a = catalog::ensure_venue(&conn, "Eidenberg").unwrap();
    // paper request → regenerate creates a file with the stored amounts
    let ids = vec![
        svc(&conn, &a, "2025-10-05", None, None),
        svc(&conn, &a, "2025-10-12", None, None),
    ];
    assert_eq!(
        requests::mark_manual(
            &conn,
            &ids,
            d("2025-11-01"),
            Exceptions::default(),
            MONTH,
            d("2025-11-01")
        )
        .unwrap(),
        1
    );
    let rid: String = conn.query_row("SELECT id FROM pay_request", [], |r| r.get(0)).unwrap();
    let rel = requests::regenerate(&conn, &rid, &profile(), dir.path(), None, d("2025-11-02")).unwrap();
    assert_eq!(rel, "requests/2025/Muster_Eidenberg_2025_Okt.xlsx");
    let form_json: String = conn
        .query_row("SELECT form_json FROM pay_request", [], |r| r.get(0))
        .unwrap();
    assert!(form_json.contains(r#""sign_date": "2025-11-02""#), "{form_json}");
}

#[test]
fn quarterly_parts_and_a_lost_part_is_recreated_byte_for_byte() {
    let (conn, dir) = (db(), tempfile::tempdir().unwrap());
    if !local_forms::install(dir.path()) {
        return;
    }
    let a = catalog::ensure_venue(&conn, "Eidenberg").unwrap();
    let dates: Vec<String> = (1..=3)
        .flat_map(|m| [4, 11, 18].map(|day| format!("2026-0{m}-{day:02}")))
        .collect();
    let ids: Vec<String> = dates.iter().map(|date| svc(&conn, &a, date, None, None)).collect();
    let created = requests::create_requests(
        &conn,
        &groups(&conn, &ids, Mode::Auto, "2026-04-05"),
        &profile(),
        &options("2026-04-05"),
        dir.path(),
    )
    .unwrap();
    let names: Vec<&str> = created.iter().map(|c| c.file_name.as_str()).collect();
    assert_eq!(
        names,
        [
            "requests/2026/Muster_Eidenberg_2026_Q1_Teil1.xlsx",
            "requests/2026/Muster_Eidenberg_2026_Q1_Teil2.xlsx"
        ]
    );
    let first = part(
        &std::fs::read(dir.path().join(names[0])).unwrap(),
        "xl/worksheets/sheet1.xml",
    );
    let cells: Vec<Option<String>> = ["B11", "B12", "B13", "B14", "O11", "O14"]
        .iter()
        .map(|c| cell(&first, c))
        .collect();
    let expected = [
        "04.01.2026",
        "11.01.2026",
        "18.01.2026",
        "04.02.2026",
        "11.02.2026",
        "11.03.2026",
    ];
    assert_eq!(cells, expected.map(|s| Some(s.to_owned())));
    assert_eq!(
        (cell(&first, "D11"), cell(&first, "V14")),
        (Some("20".into()), Some("20".into()))
    );
    let second_path = dir.path().join(names[1]);
    let original = std::fs::read(&second_path).unwrap();
    assert_eq!(cell(&part(&original, "xl/worksheets/sheet1.xml"), "B12"), None);
    std::fs::remove_file(&second_path).unwrap();
    requests::regenerate(
        &conn,
        &created[1].request_id,
        &profile(),
        dir.path(),
        None,
        d("2026-05-01"),
    )
    .unwrap();
    assert_eq!(std::fs::read(&second_path).unwrap(), original);
}

#[test]
fn two_day_forms_share_a_day_and_carry_the_dates_in_the_name() {
    let (conn, dir) = (db(), tempfile::tempdir().unwrap());
    if !local_forms::install(dir.path()) {
        return;
    }
    let a = catalog::ensure_venue(&conn, "Eidenberg").unwrap();
    let ids = vec![
        svc(&conn, &a, "2026-06-12", None, Some(1500)),
        svc(&conn, &a, "2026-06-12", Some("10:00"), Some(1500)),
        svc(&conn, &a, "2026-06-14", None, None),
    ];
    let created = requests::create_requests(
        &conn,
        &groups(&conn, &ids, Mode::Fixed(FormType::TwoDay), "2026-07-02"),
        &profile(),
        &options("2026-07-02"),
        dir.path(),
    )
    .unwrap();
    let names: Vec<&str> = created.iter().map(|c| c.file_name.as_str()).collect();
    assert_eq!(
        names,
        [
            "requests/2026/Muster_Eidenberg_12.06.2026_2T01.xlsx",
            "requests/2026/Muster_Eidenberg_14.06.2026_2T02.xlsx"
        ]
    );
    let sheet = part(
        &std::fs::read(dir.path().join(names[0])).unwrap(),
        "xl/worksheets/sheet1.xml",
    );
    let cells: Vec<Option<String>> = ["B11", "B12", "I11", "I12", "E24", "B29"]
        .iter()
        .map(|c| cell(&sheet, c))
        .collect();
    let expected = [
        "12.06.2026",
        "12.06.2026",
        "15",
        "15",
        "AT61 1904 3002 3457 3201",
        "02.07.2026",
    ];
    assert_eq!(cells, expected.map(|s| Some(s.to_owned())));
}

#[test]
fn form_options_json_round_trip() {
    let o = FormOptions {
        activity: "Organist:in \"Kantor\"".into(),
        sign_date: d("2026-02-02"),
        payment_method: PaymentMethod::Cash,
    };
    assert_eq!(
        o.to_json(),
        r#"{"activity": "Organist:in \"Kantor\"", "sign_date": "2026-02-02", "payment_method": "cash"}"#
    );
    assert_eq!(FormOptions::from_json(Some(&o.to_json()), d("2030-01-01")), o);
    let empty = FormOptions::from_json(None, d("2030-01-01"));
    assert_eq!(
        (empty.activity.as_str(), empty.sign_date, empty.payment_method),
        ("", d("2030-01-01"), PaymentMethod::Transfer)
    );
}
