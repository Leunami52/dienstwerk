//! The diocese's form templates of the developer's working copy (`src/dienstwerk/forms/templates/*/template.xlsx`,
//! not in git: they are not ours to distribute). Tests that fill forms skip where they are missing – e.g. in CI
//! unless the templates are provided there.

#![allow(dead_code)] // each test binary uses a part

use std::path::{Path, PathBuf};

use dienstwerk_core::forms::{self, TEMPLATE_FOLDER};

/// The folder to look in, if all supported forms are there; otherwise `None` (and a note why the test skips).
pub fn dirs() -> Option<Vec<PathBuf>> {
    let dirs = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("../../src/dienstwerk/forms/templates")];
    let complete = forms::template_status(&dirs).unwrap().iter().all(|t| t.found.is_some());
    if !complete {
        eprintln!("skipped: the diocese's form templates are not in this working copy (they are not distributed)");
    }
    complete.then_some(dirs)
}

/// Copy the forms into `vorlagen/` of a data folder, as a user's import would; `false` if they are missing.
pub fn install(data_dir: &Path) -> bool {
    let Some(dirs) = dirs() else { return false };
    let target = data_dir.join(TEMPLATE_FOLDER);
    std::fs::create_dir_all(&target).unwrap();
    for status in forms::template_status(&dirs).unwrap() {
        let source = status.found.unwrap();
        std::fs::copy(&source, target.join(format!("{}.xlsx", status.id))).unwrap();
    }
    true
}
