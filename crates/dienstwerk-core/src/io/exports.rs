//! The human-readable exports written into the data folder after every publish.

use std::path::{Path, PathBuf};

use rusqlite::Connection;

use super::{csv_export, json_export};
use crate::fsutil::atomic_write;

/// Write `dienstwerk.json`, `services.csv` and `venues.csv` into `out_dir`.
pub fn write_all(conn: &Connection, out_dir: &Path) -> Result<Vec<PathBuf>, String> {
    let files = [
        (
            out_dir.join("dienstwerk.json"),
            json_export::dumps(conn).map_err(|e| e.to_string())?,
        ),
        (
            out_dir.join("services.csv"),
            csv_export::services_csv(conn).map_err(|e| e.to_string())?,
        ),
        (
            out_dir.join("venues.csv"),
            csv_export::venues_csv(conn).map_err(|e| e.to_string())?,
        ),
    ];
    for (path, text) in &files {
        atomic_write(path, text.as_bytes()).map_err(|e| e.to_string())?;
    }
    Ok(files.into_iter().map(|(p, _)| p).collect())
}
