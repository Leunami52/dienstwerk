//! Conformance gate (ROADMAP.md B6): the Rust command line and the Python 1.x command line give the same
//! results on the same data – same exit codes, same output, same exports. Runs when `DIENSTWERK_INTEROP=1`
//! (CI job "interop"); with `DIENSTWERK_INTEROP_DB=/path/to/copy.sqlite` also on a copy of real data.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code: failing loudly is the point

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[path = "../../dienstwerk-core/tests/interop/shared.rs"]
mod shared;
use shared::{enabled, python_built_database, repo};

/// Configuration, state and data folder of one simulated device.
struct Env {
    root: PathBuf,
}

#[derive(Debug, PartialEq, Eq)]
struct Run {
    code: i32,
    stdout: String,
    stderr: String,
}

impl Env {
    fn new(root: PathBuf) -> Env {
        fs::create_dir_all(&root).unwrap();
        Env { root }
    }

    fn data(&self) -> PathBuf {
        self.root.join("Sync/Dienstwerk")
    }

    fn run(&self, mut cmd: Command, args: &[&str]) -> Run {
        let out = cmd
            .args(args)
            .env("DIENSTWERK_CONFIG_DIR", self.root.join("config"))
            .env("DIENSTWERK_STATE_DIR", self.root.join("state"))
            .current_dir(&self.root)
            .output()
            .unwrap();
        Run {
            code: out.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        }
    }

    fn python(&self, args: &[&str]) -> Run {
        let mut cmd = Command::new("uv");
        cmd.args(["run", "--quiet", "--project"])
            .arg(repo())
            .args(["python", "-m", "dienstwerk"]);
        self.run(cmd, args)
    }

    fn rust(&self, args: &[&str]) -> Run {
        self.run(Command::new(env!("CARGO_BIN_EXE_dienstwerk")), args)
    }

    /// Run a command with both versions (Python first) and require identical results.
    fn same(&self, args: &[&str]) -> Run {
        let python = self.python(args);
        let rust = self.rust(args);
        pretty_assertions::assert_eq!(rust, python, "`dienstwerk {}` differs", args.join(" "));
        rust
    }

    /// Like [`Env::same`], for errors that end in an operating-system message (worded differently by Python
    /// and Rust): the output must agree up to and including `prefix`.
    fn same_up_to(&self, args: &[&str], prefix: &str) {
        let cut = |run: Run| {
            let stderr = run
                .stderr
                .find(prefix)
                .map_or(run.stderr.clone(), |i| run.stderr[..i + prefix.len()].to_owned());
            assert!(
                stderr.ends_with(prefix),
                "`dienstwerk {}`: {:?}",
                args.join(" "),
                run.stderr
            );
            Run { stderr, ..run }
        };
        let (python, rust) = (cut(self.python(args)), cut(self.rust(args)));
        pretty_assertions::assert_eq!(rust, python, "`dienstwerk {}` differs", args.join(" "));
    }
}

/// Write the JSON export of a database file (with the Python version, as `dienstwerk export` would).
fn export_of(db: &Path, out: &Path) {
    let script = format!(
        "from pathlib import Path\nfrom dienstwerk.db.connection import connect\nfrom dienstwerk.io import json_export\n\
         Path({out:?}).write_text(json_export.dumps(connect({db:?})), encoding='utf-8')",
        out = out.to_string_lossy(),
        db = db.to_string_lossy()
    );
    let status = Command::new("uv")
        .args(["run", "--quiet", "--project"])
        .arg(repo())
        .args(["python", "-c", &script])
        .status()
        .unwrap();
    assert!(status.success());
}

/// Random ids and timestamps replaced: each distinct id by `#n` in order of first appearance (so links between
/// records still have to match), timestamps by `<Zeit>`.
fn normalize(text: &str) -> String {
    let ids =
        regex::Regex::new(r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}|Z-[0-9a-f]{12}").unwrap();
    let times = regex::Regex::new(r"\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}\.\d{3}Z").unwrap();
    let mut seen: Vec<String> = Vec::new();
    let text = ids.replace_all(text, |c: &regex::Captures<'_>| {
        let id = c[0].to_owned();
        let n = seen.iter().position(|s| *s == id).unwrap_or_else(|| {
            seen.push(id);
            seen.len() - 1
        });
        format!("#{n}")
    });
    times.replace_all(&text, "<Zeit>").into_owned()
}

/// The export files of a data folder without the program version (the only intended difference), with random
/// ids and timestamps normalised.
fn exports(data: &Path) -> Vec<(String, String)> {
    let mut files: Vec<(String, String)> = fs::read_dir(data.join("export"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .map(|p| {
            let text = fs::read_to_string(&p).unwrap();
            let kept: Vec<&str> = text.lines().filter(|l| !l.starts_with(" \"app_version\"")).collect();
            (
                p.file_name().unwrap().to_string_lossy().into_owned(),
                normalize(&kept.join("\n")),
            )
        })
        .collect();
    files.sort();
    files
}

/// All read-only commands, on the dataset of `env`; returns the `doctor` output.
fn read_only_commands_agree(env: &Env) -> String {
    let status = env.same(&["status"]);
    assert!(status.stdout.contains("Dienste:"), "{}", status.stdout);
    env.same(&["sync"]);
    let doctor = env.same(&["doctor"]);
    let list = env.same(&["list"]);
    assert!(list.stdout.lines().count() > 3, "{}", list.stdout);
    for args in [
        &["list", "--year", "2025"][..],
        &["list", "--status", "offen"],
        &["list", "--status", "bezahlt"],
        &["list", "--status", "angefordert"],
        &["list", "--status", "entwurf"],
        &["list", "--status", "erledigt"],
        &["list", "--venue", "Eidenberg"],
        &["list", "--venue", "Gibt es nicht"],
    ] {
        env.same(args);
    }
    doctor.stdout
}

#[test]
fn rust_command_line_conforms_to_python() {
    if !enabled() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();

    // Errors before setting up, and wrong folders.
    let fresh = Env::new(dir.join("fresh"));
    fresh.same(&["list"]);
    fresh.same(&["init", "Sync/Dienstwerk"]);
    fresh.same_up_to(
        &["restore", "keine-datei.json", "Sync/Leer"],
        "Fehler: Exportdatei kann nicht gelesen werden: ",
    );

    // A new dataset, CSV import (dry run, errors, real import) in twin environments.
    let templates = repo().join("csv-templates");
    let (services, venues) = (templates.join("services.csv"), templates.join("venues.csv"));
    let (services, venues) = (services.to_str().unwrap(), venues.to_str().unwrap());
    let (py_env, rs_env) = (Env::new(dir.join("py")), Env::new(dir.join("rs")));
    assert_eq!(
        py_env
            .python(&["init", "Sync/Dienstwerk", "--new", "--device-name", "Laptop"])
            .code,
        0
    );
    assert_eq!(
        rs_env
            .rust(&["init", "Sync/Dienstwerk", "--new", "--device-name", "Laptop"])
            .code,
        0
    );
    for env in [&py_env, &rs_env] {
        env.same(&["init", "Sync/Dienstwerk", "--new"]);
        env.same(&["import", services, "--dry-run"]); // unknown venues → errors, exit 2
        env.same(&["import", services, "--venues", venues, "--dry-run"]);
    }
    let py_import = py_env.python(&["import", services, "--venues", venues]);
    let rs_import = rs_env.rust(&["import", services, "--venues", venues]);
    assert_eq!(rs_import, py_import, "import differs");
    assert_eq!(
        exports(&rs_env.data()),
        exports(&py_env.data()),
        "exports after import differ"
    );
    read_only_commands_agree(&py_env);
    py_env.same(&["import", services, "--venues", venues, "--dry-run"]); // now: duplicates

    // Check-outs: one version creates, the other finds nothing new (and vice versa in the twin).
    let made = py_env.python(&["checkout"]);
    assert_eq!(made.code, 0, "{made:?}");
    py_env.same(&["checkout"]); // "nichts geändert"
    assert_eq!(rs_env.rust(&["checkout", "--full"]).code, 0);
    rs_env.same(&["checkout"]);
    py_env.same(&["ack"]);

    // Richer data (requests of all form types, overlaps, payment mismatches) and the frozen fixture, restored
    // from exports; the restore command itself is compared through the resulting exports.
    let rich = python_built_database(dir);
    let mut sources = vec![
        ("rich", rich),
        ("fixture", repo().join("tests/fixtures/schema_v5.sqlite")),
    ];
    if let Ok(real) = std::env::var("DIENSTWERK_INTEROP_DB") {
        sources.push(("real", PathBuf::from(real)));
    }
    for (label, db) in sources {
        let export = dir.join(format!("{label}.json"));
        export_of(&db, &export);
        let export = export.to_str().unwrap();
        let (py_env, rs_env) = (
            Env::new(dir.join(format!("{label}-py"))),
            Env::new(dir.join(format!("{label}-rs"))),
        );
        let py_restore = py_env.python(&["restore", export, "Sync/Dienstwerk"]);
        let rs_restore = rs_env.rust(&["restore", export, "Sync/Dienstwerk"]);
        assert_eq!(
            (rs_restore.code, &rs_restore.stderr),
            (py_restore.code, &py_restore.stderr),
            "{label}: restore"
        );
        assert_eq!(py_restore.code, 0, "{py_restore:?}");
        let tables = |env: &Env| -> serde_json::Value {
            let text = fs::read_to_string(env.data().join("export/dienstwerk.json")).unwrap();
            let mut tables = serde_json::from_str::<serde_json::Value>(&text).unwrap()["tables"].clone();
            // every restore starts a new sync history (new generation id and time) – expected to differ
            tables.as_object_mut().unwrap().remove("generation_log");
            tables
        };
        assert_eq!(tables(&rs_env), tables(&py_env), "{label}: restored data differs");
        let doctor = read_only_commands_agree(&py_env);
        read_only_commands_agree(&rs_env);
        if label == "rich" {
            // the comparison must not be trivially equal
            assert!(
                doctor.contains("Warnung: Überschneidung") && doctor.contains("Warnung: Zahlung vom"),
                "{doctor}"
            );
            assert!(doctor.contains("Warnung: Tageslimit"), "{doctor}");
        }
        py_env.same(&["restore", export, "Sync/Dienstwerk"]); // folder not empty
        py_env.same(&["export", "--out", "export-copy"]);
        assert_eq!(
            fs::read_to_string(py_env.root.join("export-copy/dienstwerk.csv")).ok(),
            fs::read_to_string(py_env.data().join("export/dienstwerk.csv")).ok()
        );
    }
}
