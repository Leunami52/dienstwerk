//! The Rust and Python versions share assets: migrations, form templates and the frozen sample data of every
//! released schema version. These tests fail as soon as the two drift apart.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code: failing loudly is the point

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use dienstwerk_core::migrations::{MIGRATIONS, SCHEMA_VERSION_1X};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn file_names(dir: &Path, suffix: &str) -> BTreeSet<String> {
    fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(suffix))
        .collect()
}

#[test]
fn every_python_migration_is_embedded() {
    let on_disk = file_names(&repo().join("src/dienstwerk/db/migrations"), ".sql");
    let embedded: BTreeSet<String> = MIGRATIONS
        .iter()
        .filter(|m| m.number <= SCHEMA_VERSION_1X)
        .map(|m| m.name.to_owned())
        .collect();
    assert_eq!(on_disk, embedded);
}

#[test]
fn every_2_0_migration_is_embedded() {
    let on_disk = file_names(&repo().join("crates/dienstwerk-core/migrations"), ".sql");
    let embedded: BTreeSet<String> = MIGRATIONS
        .iter()
        .filter(|m| m.number > SCHEMA_VERSION_1X)
        .map(|m| m.name.to_owned())
        .collect();
    assert_eq!(on_disk, embedded);
}

#[test]
fn frozen_sample_data_exists_for_every_released_schema() {
    // (a 2.0 release adds its own – checked by fixtures_compat::there_is_a_fixture_for_the_current_schema)
    let fixtures = repo().join("tests/fixtures");
    for version in 3..=SCHEMA_VERSION_1X {
        for name in [
            format!("schema_v{version}.sqlite"),
            format!("export_v{version}.json"),
            format!("expected_v{version}.json"),
        ] {
            assert!(fixtures.join(&name).is_file(), "missing fixture {name}");
        }
    }
}

#[test]
fn form_descriptions_are_present_and_the_forms_themselves_not_in_git() {
    // the forms belong to the diocese: only their descriptions are part of Dienstwerk
    let templates = repo().join("src/dienstwerk/forms/templates");
    for id in ["linz_kfp_v1", "linz_kfp_q_v1", "linz_kfp_2t_v1"] {
        assert!(templates.join(id).join("spec.toml").is_file(), "{id}");
    }
    let Ok(tracked) = std::process::Command::new("git")
        .args(["ls-files", "--", "*.xlsx", "*.xls"])
        .current_dir(repo())
        .output()
    else {
        eprintln!("skipped: no git here (e.g. the Windows tests under Wine)");
        return;
    };
    assert_eq!(
        String::from_utf8_lossy(&tracked.stdout),
        "",
        "form files must not be committed"
    );
}
