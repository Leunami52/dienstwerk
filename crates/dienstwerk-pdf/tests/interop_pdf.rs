//! Check-out PDFs between Python 1.x and Rust 2.0: each version reads the other's PDF (attached data) and scans
//! of the other's pages (QR codes). Runs when `DIENSTWERK_INTEROP=1` (CI job "interop").

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code: failing loudly is the point

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use dienstwerk_core::domain::checkouts::{self, canonical};
use dienstwerk_core::io::checkout_codec::read_files;
use dienstwerk_core::types::CheckoutKind;
use dienstwerk_pdf::Scanner;
use serde_json::{Value, json};

#[path = "../../dienstwerk-core/tests/interop/shared.rs"]
mod shared;
use shared::{enabled, python_built_database, python_script};

fn py(args: &[&OsStr]) -> Value {
    python_script("python_checkouts.py", args)
}

fn rust_read(paths: &[PathBuf]) -> Value {
    let refs: Vec<&Path> = paths.iter().map(PathBuf::as_path).collect();
    let read = read_files(&refs, "", Some(&Scanner));
    json!({"payloads": read.payloads.iter().map(canonical).collect::<Vec<_>>(), "problems": read.problems})
}

fn pages(value: &Value) -> Vec<PathBuf> {
    value["pages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| PathBuf::from(p.as_str().unwrap()))
        .collect()
}

#[test]
fn python_and_rust_read_each_others_pdfs_and_scans() {
    if !enabled() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let rich = python_built_database(dir);
    let (py_db, rs_db) = (dir.join("py.sqlite"), dir.join("rs.sqlite"));
    fs::copy(&rich, &py_db).unwrap();
    fs::copy(&rich, &rs_db).unwrap();
    let data = dir.join("data");

    // Python's PDF (WeasyPrint)
    let made = py(&[
        OsStr::new("create"),
        py_db.as_os_str(),
        data.as_os_str(),
        OsStr::new("full"),
    ]);
    let py_json = data.join(made["json_file"].as_str().unwrap());
    let py_pdf = py_json.with_extension("pdf");
    let py_payload: Value = serde_json::from_str(&fs::read_to_string(&py_json).unwrap()).unwrap();
    // Rust's PDF (Typst)
    let mut conn = dienstwerk_core::db::connect(&rs_db).unwrap();
    let tx = conn.transaction().unwrap();
    let created = checkouts::create(
        &tx,
        CheckoutKind::Full,
        &data.join("rs"),
        &[],
        dienstwerk_pdf::renderer("interop"),
    )
    .unwrap();
    tx.commit().unwrap();
    let rs_pdf = data.join("rs").join(&created.pdf_file);
    let rs_payload: Value =
        serde_json::from_str(&fs::read_to_string(data.join("rs").join(&created.json_file)).unwrap()).unwrap();

    // attached data
    let expect = |p: &Value| json!({"payloads": [canonical(p)], "problems": []});
    assert_eq!(
        rust_read(std::slice::from_ref(&py_pdf)),
        expect(&py_payload),
        "Rust reads Python's PDF"
    );
    let python = py(&[OsStr::new("read"), rs_pdf.as_os_str()]);
    assert_eq!(
        json!({"payloads": python["payloads"], "problems": python["problems"]}),
        expect(&rs_payload),
        "Python reads Rust's PDF"
    );

    // scans at 110 dpi, rendered by the other version's PDF library
    let scans = dir.join("scans");
    fs::create_dir_all(&scans).unwrap();
    let py_scans_of_rust = pages(&py(&[
        OsStr::new("scan"),
        rs_pdf.as_os_str(),
        scans.as_os_str(),
        OsStr::new("110"),
    ]));
    assert_eq!(
        rust_read(&py_scans_of_rust),
        expect(&rs_payload),
        "Rust reads scans of its PDF made by pdfium"
    );
    let mut args = vec![OsStr::new("read")];
    args.extend(py_scans_of_rust.iter().map(|p| p.as_os_str()));
    let python = py(&args);
    assert_eq!(
        python["payloads"],
        json!([canonical(&rs_payload)]),
        "Python reads scans of Rust's PDF"
    );
    // Rust renders Python's PDF itself (hayro) when the attachment is missing: search its pages directly
    let texts = dienstwerk_core::io::checkout_codec::FileScanner::qr_texts(&Scanner, &py_pdf).unwrap();
    let decoded = dienstwerk_core::io::checkout_codec::decode_qr_texts(&texts);
    assert_eq!(
        decoded.payloads,
        [py_payload],
        "Rust reads the QR codes on Python's PDF pages"
    );
}
