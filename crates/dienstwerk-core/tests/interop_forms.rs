//! The Rust form filler produces the same XLSX parts as the Python version, for all three templates (ROADMAP.md
//! B5). Needs `uv` and the Python project; runs when `DIENSTWERK_INTEROP=1` (CI job "interop").

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code: failing loudly is the point

#[path = "common/local_forms.rs"]
mod local_forms;

use std::collections::BTreeMap;
use std::io::{Cursor, Read};
use std::path::Path;
use std::process::Command;

use dienstwerk_core::forms::{self, FormData};
use dienstwerk_core::types::{Cents, PaymentMethod};
use serde_json::{Value, json};

fn enabled() -> bool {
    std::env::var("DIENSTWERK_INTEROP").is_ok_and(|v| v == "1")
}

/// Every part of an XLSX file, decompressed, in archive order.
fn parts(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    (0..zip.len())
        .map(|i| {
            let mut f = zip.by_index(i).unwrap();
            let mut data = Vec::new();
            f.read_to_end(&mut data).unwrap();
            (f.name().unwrap().into_owned(), data)
        })
        .collect()
}

struct Case {
    template: &'static str,
    data: FormData,
}

fn person(method: PaymentMethod) -> FormData {
    FormData {
        name: "Muster Maria".into(),
        svnr: "1237010180".into(),
        birth_date: "01.01.1980".into(),
        address: "Hauptstraße 1 & 2, <4000> Musterort".into(),
        activity: "Organist:in".into(),
        payment_method: method,
        iban: "AT61 1904 3002 3457 3201".into(),
        bic: "BKAUATWW".into(),
        sign_date: "05.02.2026".into(),
        signature: "Maria Muster".into(),
        ..FormData::default()
    }
}

fn cases() -> Vec<Case> {
    let month = |method, days: &[(u8, i64)]| FormData {
        month_name: "Jänner".into(),
        year: 2026,
        day_amounts: days.iter().map(|&(d, c)| (d, Cents(c))).collect(),
        ..person(method)
    };
    let rows = |method, entries: &[(&str, i64)]| FormData {
        entries: entries.iter().map(|&(d, c)| (d.to_owned(), Cents(c))).collect(),
        ..person(method)
    };
    let all_days: Vec<(u8, i64)> = (1..=31).map(|d| (d, 1000 + i64::from(d) * 5)).collect();
    vec![
        Case {
            template: forms::DEFAULT_TEMPLATE,
            data: month(PaymentMethod::Transfer, &[(6, 2000), (11, 2000), (25, 1050)]),
        },
        Case {
            template: forms::DEFAULT_TEMPLATE,
            data: month(PaymentMethod::Cash, &[(1, 3000)]),
        },
        Case {
            template: forms::DEFAULT_TEMPLATE,
            data: month(PaymentMethod::Transfer, &all_days),
        },
        Case {
            template: forms::DEFAULT_TEMPLATE,
            data: FormData {
                svnr: "12 37 010180 x".into(),
                name: "Ünal\u{1}\u{b} Zoë".into(),
                activity: String::new(),
                address: "  ".into(),
                ..month(PaymentMethod::Transfer, &[(31, 5)])
            },
        },
        Case {
            template: forms::DEFAULT_TEMPLATE,
            data: FormData {
                svnr: "1237 010180".into(),
                ..month(PaymentMethod::Cash, &[])
            },
        },
        Case {
            template: forms::QUARTER_TEMPLATE,
            data: rows(
                PaymentMethod::Transfer,
                &[
                    ("04.01.2026", 2000),
                    ("06.01.2026", 2500),
                    ("01.02.2026", 1050),
                    ("02.02.2026", 3000),
                    ("01.03.2026", 1),
                    ("08.03.2026", 2000),
                    ("15.03.2026", 2000),
                    ("29.03.2026", 1999),
                ],
            ),
        },
        Case {
            template: forms::QUARTER_TEMPLATE,
            data: rows(PaymentMethod::Cash, &[("04.01.2026", 2000)]),
        },
        Case {
            template: forms::QUARTER_TEMPLATE,
            data: rows(PaymentMethod::Transfer, &[("04.01.2026", 0)]),
        },
        Case {
            template: forms::TWODAY_TEMPLATE,
            data: rows(PaymentMethod::Transfer, &[("12.06.2026", 2000), ("12.06.2026", 1000)]),
        },
        Case {
            template: forms::TWODAY_TEMPLATE,
            data: rows(PaymentMethod::Cash, &[("14.06.2026", 2000)]),
        },
        Case {
            template: forms::TWODAY_TEMPLATE,
            data: FormData {
                svnr: String::new(),
                ..rows(PaymentMethod::Transfer, &[])
            },
        },
    ]
}

fn as_json(case: &Case) -> Value {
    let d = &case.data;
    let days: BTreeMap<String, i64> = d.day_amounts.iter().map(|(k, v)| (k.to_string(), v.0)).collect();
    let entries: Vec<Value> = d.entries.iter().map(|(t, c)| json!([t, c.0])).collect();
    json!({
        "template": case.template, "name": d.name, "svnr": d.svnr, "birth_date": d.birth_date,
        "address": d.address, "activity": d.activity, "month_name": d.month_name, "year": d.year,
        "day_amounts": days, "entries": entries, "payment_method": d.payment_method.as_str(),
        "iban": d.iban, "bic": d.bic, "sign_date": d.sign_date, "signature": d.signature,
    })
}

#[test]
fn rust_and_python_fill_identical_forms() {
    if !enabled() {
        eprintln!("skipped: set DIENSTWERK_INTEROP=1");
        return;
    }
    let Some(dirs) = local_forms::dirs() else { return };
    let dir = tempfile::tempdir().unwrap();
    let cases = cases();
    let spec = dir.path().join("cases.json");
    std::fs::write(
        &spec,
        serde_json::to_vec(&cases.iter().map(as_json).collect::<Vec<_>>()).unwrap(),
    )
    .unwrap();
    python(&[spec.as_os_str(), dir.path().as_os_str()]);

    let mut rust_files = Vec::new();
    for (i, case) in cases.iter().enumerate() {
        let python = std::fs::read(dir.path().join(format!("{i}.xlsx"))).unwrap();
        let rust = forms::fill(&forms::load_template(case.template, &dirs).unwrap(), &case.data).unwrap();
        let rust_file = dir.path().join(format!("rust{i}.xlsx"));
        std::fs::write(&rust_file, &rust).unwrap();
        rust_files.push(rust_file);
        let (python, rust) = (parts(&python), parts(&rust));
        let names = |p: &[(String, Vec<u8>)]| p.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>();
        assert_eq!(names(&python), names(&rust), "case {i}: parts differ");
        for ((name, p), (_, r)) in python.iter().zip(&rust) {
            if p != r {
                pretty_assertions::assert_eq!(
                    String::from_utf8_lossy(p),
                    String::from_utf8_lossy(r),
                    "case {i} ({}): part {name} differs",
                    case.template
                );
            }
        }
    }
    // openpyxl reads every file Rust wrote (the container is valid, not just the XML parts).
    let mut args = vec![std::ffi::OsStr::new("--open")];
    args.extend(rust_files.iter().map(|p| p.as_os_str()));
    let names = python(&args);
    let expected: Vec<Value> = cases
        .iter()
        .map(|c| {
            if c.data.name.is_empty() {
                Value::Null
            } else {
                Value::from(c.data.name.replace(['\u{1}', '\u{b}'], ""))
            }
        })
        .collect();
    assert_eq!(names, Value::Array(expected));
}

fn python(args: &[&std::ffi::OsStr]) -> Value {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let out = Command::new("uv")
        .args(["run", "--quiet", "--project"])
        .arg(manifest.join("../.."))
        .arg("python")
        .arg(manifest.join("tests/interop/python_forms.py"))
        .args(args)
        .output()
        .expect("uv not found");
    assert!(
        out.status.success(),
        "python failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}
