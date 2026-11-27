//! The command line on its own (the comparison with Python is in `conformance.rs`).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code

use std::path::Path;
use std::process::Command;

fn dienstwerk(root: &Path, args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_dienstwerk"))
        .args(args)
        .env("DIENSTWERK_CONFIG_DIR", root.join("config"))
        .env("DIENSTWERK_STATE_DIR", root.join("state"))
        .current_dir(root)
        .output()
        .unwrap();
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    (out.status.code().unwrap_or(-1), text(&out.stdout), text(&out.stderr))
}

#[test]
fn set_up_inspect_export_and_check_out() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let (code, _, err) = dienstwerk(root, &["status"]);
    assert_eq!(
        (code, err.as_str()),
        (
            1,
            "Fehler: Noch nicht eingerichtet. Zuerst: dienstwerk init <Datenordner> [--new]\n"
        )
    );
    let (code, _, err) = dienstwerk(root, &["init", "Daten"]);
    assert_eq!(code, 1);
    assert!(
        err.contains("wurde kein Datenbestand gefunden") && err.contains("dienstwerk init Daten --new"),
        "{err}"
    );
    let (code, out, _) = dienstwerk(root, &["init", "Daten", "--new", "--device-name", "Testgerät"]);
    assert_eq!(code, 0);
    assert!(out.starts_with("Neuer Datenbestand angelegt in "), "{out}");
    let (code, out, _) = dienstwerk(root, &["status"]);
    assert_eq!(code, 0);
    assert!(
        out.contains("Gerät:            Testgerät\n")
            && out.contains(&format!(
                "Schema-Version:   {}\n",
                dienstwerk_core::migrations::SCHEMA_VERSION
            )),
        "{out}"
    );
    let (code, out, _) = dienstwerk(root, &["list"]);
    assert_eq!(code, 0);
    assert!(
        out.ends_with("0 Dienste · Summe 0,00 € · offen 0,00 € · angefordert 0,00 € · bezahlt 0,00 €\n"),
        "{out}"
    );
    let (code, out, _) = dienstwerk(root, &["doctor"]);
    assert_eq!(code, 0);
    assert!(
        out.starts_with("Integrität der lokalen Kopie: ok\n") && out.ends_with("Keine Fehler gefunden.\n"),
        "{out}"
    );
    let (code, out, _) = dienstwerk(root, &["export", "--out", "Kopie"]);
    assert_eq!(code, 0);
    assert_eq!(out.lines().count(), 3, "{out}");
    assert!(root.join("Kopie/dienstwerk.json").exists());
    let (code, _, err) = dienstwerk(root, &["checkout"]);
    assert_eq!(
        (code, err.as_str()),
        (
            1,
            "Fehler: Seit dem letzten Check-out hat sich nichts geändert – es gibt nichts Neues zu drucken.\n"
        )
    );
    let (code, out, _) = dienstwerk(root, &["ack"]);
    assert_eq!((code, out.as_str()), (0, "0 Hinweis(e) bestätigt.\n"));
    let (code, out, _) = dienstwerk(root, &["--version"]);
    assert_eq!(
        (code, out.trim()),
        (
            0,
            format!(
                "dienstwerk {} (Schema {})",
                dienstwerk_core_version(),
                dienstwerk_core::migrations::SCHEMA_VERSION
            )
            .as_str()
        )
    );
}

fn dienstwerk_core_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}
