//! The check-out PDF: data attached, QR codes readable from the PDF itself, from mediocre scans and photos –
//! ported from test_pdf_contains_data_and_scans_restore_it in tests/test_checkouts.py.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::doc_markdown,
    clippy::assert_is_empty,
    clippy::float_arithmetic,
    clippy::cloned_ref_to_slice_refs
)] // test code

use std::path::{Path, PathBuf};

use dienstwerk_core::db;
use dienstwerk_core::domain::checkouts::{self, Created};
use dienstwerk_core::domain::form_rules::{Exceptions, Mode};
use dienstwerk_core::domain::payments::{self, NewPayment};
use dienstwerk_core::domain::services::{self, NewService};
use dienstwerk_core::domain::{catalog, requests};
use dienstwerk_core::io::checkout_codec::{FileScanner, read_files};
use dienstwerk_core::types::{CheckoutKind, Date, PaymentMethod, Settlement};
use dienstwerk_pdf::Scanner;
use rusqlite::Connection;
use serde_json::Value;

fn d(iso: &str) -> Date {
    Date::parse_iso(iso).unwrap()
}

/// A dataset like the Python test's, plus enough services for several QR codes when `many` is set.
fn database(many: usize) -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    db::migrate(&conn).unwrap();
    let a = catalog::ensure_venue(&conn, "Eidenberg").unwrap();
    let b = catalog::ensure_venue(&conn, "Musterort").unwrap();
    let mk = |date: &str, venue: &str, note: Option<&str>, settlement: Option<Settlement>| {
        services::create_service(
            &conn,
            &NewService {
                note,
                settlement,
                ..NewService::new(d(date), venue)
            },
        )
        .unwrap()
    };
    let ids = [
        mk("2025-01-06", &a, Some("Dreikönig"), None),
        mk("2025-01-12", &a, None, None),
        mk("2025-01-19", &b, Some("Hochzeit"), Some(Settlement::Cash)),
    ];
    requests::mark_manual(
        &conn,
        &ids[..2],
        d("2025-02-01"),
        Exceptions::default(),
        Mode::Auto,
        d("2025-04-01"),
    )
    .unwrap();
    payments::record(
        &conn,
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
    for i in 0..many {
        let note = format!("Gottesdienst {i} – Gedenken an die Verstorbenen der Pfarre, Chor und Bläser");
        let day = format!("2025-{:02}-{:02}", 2 + i % 10, 1 + i % 27);
        services::create_service(
            &conn,
            &NewService {
                note: Some(&note),
                ..NewService::new(d(&day), &a)
            },
        )
        .unwrap();
    }
    conn
}

fn create(conn: &Connection, dir: &Path, kind: CheckoutKind) -> (Created, Value) {
    let created = checkouts::create(conn, kind, dir, &[], dienstwerk_pdf::renderer("laptop")).unwrap();
    let payload = serde_json::from_str(&std::fs::read_to_string(dir.join(&created.json_file)).unwrap()).unwrap();
    if let Ok(out) = std::env::var("DIENSTWERK_PDF_OUT") {
        std::fs::copy(
            dir.join(&created.pdf_file),
            Path::new(&out).join(format!("checkout-{kind}.pdf")),
        )
        .unwrap();
    }
    (created, payload)
}

#[test]
fn pdf_has_the_data_attached_and_printed_as_qr_codes() {
    let dir = tempfile::tempdir().unwrap();
    let conn = database(0);
    let (created, payload) = create(&conn, dir.path(), CheckoutKind::Full);
    let pdf = dir.path().join(&created.pdf_file);
    assert!(std::fs::read(&pdf).unwrap().starts_with(b"%PDF-"));
    assert_eq!(Scanner.embedded(&pdf).unwrap(), [payload.clone()]);
    let read = read_files(&[pdf.as_path()], "", Some(&Scanner));
    assert_eq!(read.payloads, [payload.clone()]);
    assert_eq!(
        read.sources,
        [format!(
            "{} (eingebettete Daten)",
            pdf.file_name().unwrap().to_string_lossy()
        )]
    );
    // the QR codes on the pages alone are enough
    let texts = Scanner.qr_texts(&pdf).unwrap();
    assert!(!texts.is_empty());
    let decoded = dienstwerk_core::io::checkout_codec::decode_qr_texts(&texts);
    assert_eq!(decoded.payloads, [payload]);
}

/// Pages rendered like a mediocre greyscale scan (110 dpi, as in the Python test).
fn scans(pdf: &Path, dir: &Path, dpi: f32) -> Vec<PathBuf> {
    let data = std::fs::read(pdf).unwrap();
    let doc = hayro::hayro_syntax::Pdf::new(data).unwrap();
    let pages = hayro::render_pdf(
        &doc,
        dpi / 72.0,
        hayro::hayro_interpret::InterpreterSettings::default(),
        None,
    )
    .unwrap();
    pages
        .into_iter()
        .enumerate()
        .map(|(i, p)| {
            let (w, h) = (u32::from(p.width()), u32::from(p.height()));
            let luma: Vec<u8> = p
                .data()
                .iter()
                .map(|px| {
                    u8::try_from((u32::from(px.r) * 299 + u32::from(px.g) * 587 + u32::from(px.b) * 114) / 1000)
                        .unwrap()
                })
                .collect();
            let path = dir.join(format!("scan{i}.png"));
            image::GrayImage::from_raw(w, h, luma).unwrap().save(&path).unwrap();
            path
        })
        .collect()
}

#[test]
fn scans_of_several_qr_pages_restore_the_data() {
    let dir = tempfile::tempdir().unwrap();
    let conn = database(160);
    let (created, payload) = create(&conn, dir.path(), CheckoutKind::Delta);
    let pages = scans(&dir.path().join(&created.pdf_file), dir.path(), 110.0);
    let paths: Vec<&Path> = pages.iter().map(PathBuf::as_path).collect();
    let read = read_files(&paths, "", Some(&Scanner));
    assert!(read.problems.is_empty(), "{:?}", read.problems);
    assert_eq!(read.payloads, [payload]);
    assert!(
        read.sources[0].contains("QR-Codes"),
        "several codes: {:?}",
        read.sources
    );
}

/// The last page (QR codes) as JPEG bytes, after `degrade`.
fn qr_page_jpeg(
    pdf: &Path,
    dir: &Path,
    dpi: f32,
    quality: u8,
    degrade: impl Fn(image::GrayImage) -> image::GrayImage,
) -> Vec<u8> {
    let pages = scans(pdf, dir, dpi);
    let last = image::open(pages.last().unwrap()).unwrap().to_luma8();
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, quality)
        .encode_image(&degrade(last))
        .unwrap();
    jpeg
}

#[test]
fn photos_rotated_small_and_compressed_are_read() {
    let dir = tempfile::tempdir().unwrap();
    let conn = database(0);
    let (created, payload) = create(&conn, dir.path(), CheckoutKind::Full);
    let jpeg = qr_page_jpeg(&dir.path().join(&created.pdf_file), dir.path(), 150.0, 55, |page| {
        let turned = image::imageops::rotate90(&page);
        let (w, h) = turned.dimensions();
        image::imageops::resize(&turned, w * 3 / 4, h * 3 / 4, image::imageops::FilterType::Triangle)
    });
    let photo = dir.path().join("Foto.JPG");
    std::fs::write(&photo, jpeg).unwrap();
    let read = read_files(&[photo.as_path()], "", Some(&Scanner));
    assert!(read.problems.is_empty(), "{:?}", read.problems);
    assert_eq!(read.payloads, [payload]);
    // an image without codes is reported
    let blank = dir.path().join("leer.png");
    image::GrayImage::from_pixel(400, 300, image::Luma([255]))
        .save(&blank)
        .unwrap();
    let read = read_files(&[blank.as_path()], "", Some(&Scanner));
    assert!(
        read.payloads.is_empty() && read.problems[0].contains("weder eingebettete Daten noch QR-Codes"),
        "{read:?}"
    );
}

/// A PDF as a scanner writes it: one JPEG image per page, nothing else.
fn scanner_pdf(jpeg: &[u8], width: u32, height: u32) -> Vec<u8> {
    let mut out: Vec<u8> = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    let content = "q 842 0 0 595 0 0 cm /Im0 Do Q";
    let objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 842 595] /Resources << /XObject << /Im0 4 0 R >> >> /Contents 5 0 R >>"
            .to_vec(),
        [
            format!(
                "<< /Type /XObject /Subtype /Image /Width {width} /Height {height} /ColorSpace /DeviceGray \
                 /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n",
                jpeg.len()
            )
            .into_bytes(),
            jpeg.to_vec(),
            b"\nendstream".to_vec(),
        ]
        .concat(),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()).into_bytes(),
    ];
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n", i + 1).into_bytes());
        out.extend(body);
        out.extend(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).into_bytes());
    for o in offsets {
        out.extend(format!("{o:010} 00000 n \n").into_bytes());
    }
    out.extend(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .into_bytes(),
    );
    out
}

#[test]
fn scanned_pdfs_without_attachment_are_searched_for_codes() {
    let dir = tempfile::tempdir().unwrap();
    let conn = database(0);
    let (created, payload) = create(&conn, dir.path(), CheckoutKind::Full);
    let pdf = dir.path().join(&created.pdf_file);
    let page = image::open(scans(&pdf, dir.path(), 150.0).last().unwrap())
        .unwrap()
        .to_luma8();
    let jpeg = qr_page_jpeg(&pdf, dir.path(), 150.0, 70, |p| p);
    let scanned = dir.path().join("Scan_0001.pdf");
    std::fs::write(&scanned, scanner_pdf(&jpeg, page.width(), page.height())).unwrap();
    assert_eq!(Scanner.embedded(&scanned).unwrap(), Vec::<Value>::new());
    let read = read_files(&[scanned.as_path()], "", Some(&Scanner));
    assert!(read.problems.is_empty(), "{:?}", read.problems);
    assert_eq!(read.payloads, [payload]);
    assert!(
        read.sources[0].starts_with("Check-out Nr. 1 (aus 1 QR-Code)"),
        "{:?}",
        read.sources
    );
}

#[test]
fn delta_with_changed_and_removed_services_renders() {
    use dienstwerk_core::domain::repo;
    let dir = tempfile::tempdir().unwrap();
    let conn = database(0);
    checkouts::create(
        &conn,
        CheckoutKind::Delta,
        dir.path(),
        &[],
        dienstwerk_pdf::renderer(""),
    )
    .unwrap();
    let ids: Vec<String> = {
        let mut stmt = conn.prepare("SELECT id FROM service ORDER BY number").unwrap();
        stmt.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
    };
    repo::update(&conn, "service", &ids[2], dienstwerk_core::values![("fee_cents", 2500)]).unwrap();
    repo::soft_delete(&conn, "service", &ids[1]).unwrap();
    let (created, payload) = create(&conn, dir.path(), CheckoutKind::Delta);
    assert_eq!(created.count, 2);
    let read = read_files(&[dir.path().join(&created.pdf_file).as_path()], "", Some(&Scanner));
    assert_eq!(read.payloads, [payload]);
}
