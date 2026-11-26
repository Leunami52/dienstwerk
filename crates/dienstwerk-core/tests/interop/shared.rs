//! Helpers shared by the interop tests (included with `#[path]`).

#![allow(dead_code)] // not every test file uses every helper

use std::path::{Path, PathBuf};
use std::process::Command;

pub fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A richer database than the fixture: the shipped CSV templates imported by the Python version, plus
/// quarterly, monthly and two-day requests, overlaps and payments.
pub fn python_built_database(dir: &Path) -> PathBuf {
    let path = dir.join("rich.sqlite");
    let script = format!(
        r#"
import datetime as dt
from pathlib import Path
from dienstwerk.db.connection import connect
from dienstwerk.db.migrate import migrate
from dienstwerk.domain import catalog, payments, requests, services
from dienstwerk.io.csv_import import import_csv

conn = connect(Path({path}))
migrate(conn)
root = Path({templates})
report = import_csv(conn, root / "services.csv", root / "venues.csv")
assert report.ok, report.errors
v = catalog.ensure_venue(conn, "Interop")
d = lambda s: services.create_service(conn, date=s, venue_id=v)
q = [d(x) for x in ("2025-07-06", "2025-07-13", "2025-08-03", "2025-08-10", "2025-08-17", "2025-08-24", "2025-09-07", "2025-09-14", "2025-09-21")]
requests.mark_manual(conn, q, "2025-10-02", today=dt.date(2025, 10, 2))
m = [d("2025-10-05"), d("2025-10-12")]
requests.mark_manual(conn, m[:1], "2025-11-01", mode="month", today=dt.date(2025, 11, 1))
two = [d("2025-11-02"), d("2025-11-09"), d("2025-11-16")]
requests.mark_manual(conn, two, "2025-12-01", mode="twoday", today=dt.date(2025, 12, 1))
requests.mark_manual(conn, [d("2025-09-28")], "2025-10-10", mode="month", include_requested=True, today=dt.date(2025, 10, 10))
d("2025-12-24"); d("2025-12-24"); d("2026-01-06"); d("2026-03-01")
payments.record(conn, q[:3], received_on="2025-11-15", amount_cents=5000, method="transfer", reference="R-7")
conn.commit()
"#,
        path = serde_json::to_string(&path.to_string_lossy()).unwrap(),
        templates = serde_json::to_string(&repo().join("csv-templates").to_string_lossy()).unwrap(),
    );
    let out = Command::new("uv")
        .args(["run", "--quiet", "--project"])
        .arg(repo())
        .args(["python", "-c", &script])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    path
}

/// Run a Python script of `tests/interop` with the project's environment; returns its JSON output.
pub fn python_script(script: &str, args: &[&std::ffi::OsStr]) -> serde_json::Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/interop").join(script);
    let out = Command::new("uv")
        .args(["run", "--quiet", "--project"])
        .arg(repo())
        .arg("python")
        .arg(path)
        .args(args)
        .output()
        .expect("uv not found");
    assert!(
        out.status.success(),
        "python {script} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

pub fn enabled() -> bool {
    if std::env::var("DIENSTWERK_INTEROP").as_deref() == Ok("1") {
        return true;
    }
    eprintln!("skipped (set DIENSTWERK_INTEROP=1 to run against the Python version)");
    false
}
