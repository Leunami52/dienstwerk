//! Working copy + atomic publish + merge: safe storage in a folder synced by any file-sync tool (DESIGN.md §5).
//!
//! A port of `dienstwerk/sync/store.py` that is interchangeable with it on the same device and folder: same
//! `state.json`, same lock file (an OS-level `flock` on Unix, so both versions exclude each other), same file
//! names in the data folder. The program never opens the database inside the synced folder; it works on a
//! local working copy and publishes complete files by atomic rename.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use rusqlite::{Connection, MAIN_DB, params};
use serde::{Deserialize, Serialize};

use super::graph::Graph;
use super::merge::{MergeError, MergeReport, merge3};
use super::retention::{Snapshot, snapshots_to_delete};
use super::undo::{self, History, Parked, Step};
use crate::db::{self, DbError, get_meta, set_meta};
use crate::fsutil::{atomic_write, sync_dir};
use crate::migrations::SCHEMA_VERSION;
use crate::types::{Timestamp, new_id};

pub const APP_ID: &str = "dienstwerk";
/// Until 1.1 the program was called "Dienstbuch"; data written then is still accepted.
pub const LEGACY_APP_IDS: &[&str] = &["dienstbuch"];
pub const CANONICAL_NAME: &str = "dienstwerk.sqlite";
pub const LEGACY_CANONICAL_NAME: &str = "dienstbuch.sqlite";
pub const LEGACY_EXPORT_NAME: &str = "dienstbuch.json";
pub const TMP_NAME: &str = ".dienstwerk.sqlite.tmp";
const SQLITE_MAGIC: &[u8; 16] = b"SQLite format 3\0";
/// A history snapshot of an unknown generation is only treated as lost after this long (sync may be under way).
pub const ORPHAN_GRACE_SECONDS: i64 = 15 * 60;

/// This device: a stable id and a name shown in logs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub name: String,
}

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("{0}")]
    NotInitialized(String),
    #[error("{0}")]
    InvalidDatabase(String),
    #[error("{0}")]
    WrongDataset(String),
    #[error("Nur-Lese-Modus – Änderungen sind erst nach einem Update möglich.")]
    ReadOnly,
    #[error("{0}")]
    Other(String),
    #[error(transparent)]
    Db(DbError),
    #[error(transparent)]
    Merge(#[from] MergeError),
    #[error("Dateizugriff: {0}")]
    Io(#[from] io::Error),
}

impl From<DbError> for StoreError {
    fn from(e: DbError) -> Self {
        StoreError::Db(e)
    }
}

impl From<rusqlite::Error> for StoreError {
    fn from(e: rusqlite::Error) -> Self {
        StoreError::Db(DbError::Sqlite(e))
    }
}

impl StoreError {
    pub fn is_schema_too_new(&self) -> bool {
        matches!(self, StoreError::Db(DbError::SchemaTooNew { .. }))
    }
}

pub type Result<T, E = StoreError> = std::result::Result<T, E>;

/// Writes the human-readable exports into `export/` after each publish (plugged in by the caller). Thread-safe,
/// so a store can live in the desktop app's state.
pub type Exporter = Box<dyn Fn(&Connection, &Path) -> std::result::Result<(), String> + Send + Sync>;

/// `state.json` – shared with the Python version; unknown fields are kept.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct State {
    #[serde(default)]
    dirty: bool,
    #[serde(default)]
    pending_merged: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    ignored_snapshots: Vec<String>,
    #[serde(flatten)]
    other: serde_json::Map<String, serde_json::Value>,
}

struct Info {
    generation: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Conflict,
    Orphan,
}

/// The data of one device: working copy in `state_dir`, published copy in the synced `data_dir`.
/// Holds the device lock for its whole lifetime.
pub struct Store {
    data_dir: PathBuf,
    state_dir: PathBuf,
    device: Device,
    /// Notices for the user (German), collected during an operation.
    pub messages: Vec<String>,
    pub read_only: bool,
    /// Seconds before an unknown history snapshot counts as lost (tests set 0).
    pub orphan_grace_seconds: i64,
    /// Schema this store migrates to and accepts – [`SCHEMA_VERSION`]; the interop tests set 1.x's schema to
    /// check that the sync format still works together with the Python version.
    pub schema: u32,
    state: State,
    exporter: Option<Exporter>,
    /// Undo and redo of this session's changes.
    history: History,
    lock: File,
}

impl std::fmt::Debug for Store {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Store")
            .field("data_dir", &self.data_dir)
            .field("state_dir", &self.state_dir)
            .finish_non_exhaustive()
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(self.state_dir.join("tmp"));
        let _ = self.lock.unlock();
    }
}

fn ts_compact(ts: &Timestamp) -> String {
    ts.as_str().parse::<jiff::Timestamp>().map_or_else(
        |_| "00000000T000000".to_owned(),
        |t| t.strftime("%Y%m%dT%H%M%S").to_string(),
    )
}

/// `dienstwerk-20261126T204803Z-<uuid>.sqlite.gz` (also the old `dienstbuch-` prefix) → (time, generation).
pub fn parse_snapshot_name(name: &str) -> Option<(jiff::Timestamp, String)> {
    let rest = name
        .strip_prefix("dienstwerk-")
        .or_else(|| name.strip_prefix("dienstbuch-"))?;
    let rest = rest.strip_suffix(".sqlite.gz")?;
    let (ts, generation) = (rest.get(..15)?, rest.get(15..)?);
    let generation = generation.strip_prefix("Z-")?;
    let well_formed = ts.as_bytes().get(8) == Some(&b'T')
        && generation.len() == 36
        && generation
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b) || b == b'-');
    if !well_formed {
        return None;
    }
    let civil = jiff::civil::DateTime::strptime("%Y%m%dT%H%M%S", ts).ok()?;
    let written = jiff::tz::TimeZone::UTC.to_timestamp(civil).ok()?;
    Some((written, generation.to_owned()))
}

fn has_sqlite_magic(path: &Path) -> bool {
    let mut head = [0u8; 16];
    File::open(path).and_then(|mut f| f.read_exact(&mut head)).is_ok() && &head == SQLITE_MAGIC
}

/// Move a file, also between file systems (the data folder may live on another drive than the temp folder).
fn move_file(from: &Path, to: &Path) -> io::Result<()> {
    if let Some(dir) = to.parent() {
        fs::create_dir_all(dir)?;
    }
    if fs::rename(from, to).is_ok() {
        return Ok(());
    }
    fs::copy(from, to)?;
    fs::remove_file(from)
}

/// Consistent copy via SQLite's backup API (replaces the content of `dst`).
fn copy_db(src: &Path, dst: &Path) -> Result<()> {
    let conn = Connection::open(src)?;
    conn.backup(MAIN_DB, dst, None::<fn(rusqlite::backup::Progress)>)?;
    Ok(())
}

fn head(path: &Path) -> Result<Option<String>> {
    let conn = db::connect(path)?;
    Ok(get_meta(&conn, "generation")?.filter(|g| !g.is_empty()))
}

fn gzip(data: &[u8], level: u32) -> io::Result<Vec<u8>> {
    let mut enc = GzEncoder::new(Vec::new(), Compression::new(level));
    enc.write_all(data)?;
    enc.finish()
}

impl Store {
    /// Lock this device's state folder (waits while another Dienstwerk process – Rust or Python – holds it).
    pub fn new(data_dir: impl Into<PathBuf>, state_dir: impl Into<PathBuf>, device: Device) -> Result<Store> {
        let (data_dir, state_dir) = (data_dir.into(), state_dir.into());
        fs::create_dir_all(&state_dir)?;
        let lock = File::create(state_dir.join(".lock"))?;
        lock.lock()?; // flock on Unix – the same lock the Python version takes
        let state = fs::read_to_string(state_dir.join("state.json"))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        Ok(Store {
            data_dir,
            state_dir,
            device,
            messages: Vec::new(),
            read_only: false,
            orphan_grace_seconds: ORPHAN_GRACE_SECONDS,
            schema: SCHEMA_VERSION,
            state,
            exporter: Some(Box::new(|conn, dir| {
                crate::io::exports::write_all(conn, dir).map(|_| ())
            })),
            history: History::default(),
            lock,
        })
    }

    /// Replace (or with `None` switch off) writing the human-readable exports after each publish
    /// (default: `export/dienstwerk.json`, `services.csv`, `venues.csv`).
    pub fn set_exporter(&mut self, exporter: Option<Exporter>) {
        self.exporter = exporter;
    }

    // ------------------------------------------------------------ paths

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn state_dir(&self) -> &Path {
        &self.state_dir
    }

    pub fn device(&self) -> &Device {
        &self.device
    }

    pub fn canonical_path(&self) -> PathBuf {
        self.data_dir.join(CANONICAL_NAME)
    }

    pub fn history_dir(&self) -> PathBuf {
        self.data_dir.join("history")
    }

    pub fn export_dir(&self) -> PathBuf {
        self.data_dir.join("export")
    }

    pub fn working_path(&self) -> PathBuf {
        self.state_dir.join("working.sqlite")
    }

    pub fn base_path(&self) -> PathBuf {
        self.state_dir.join("base.sqlite")
    }

    pub fn data_dir_available(&self) -> bool {
        self.data_dir.is_dir()
    }

    pub fn has_working(&self) -> bool {
        self.working_path().exists()
    }

    // ------------------------------------------------------------ local state

    /// True while local changes have not been published to the data folder.
    /// Number of history snapshots in the data folder.
    pub fn snapshot_count(&self) -> usize {
        self.snapshot_entries().len()
    }

    pub fn dirty(&self) -> bool {
        self.state.dirty
    }

    fn save_state(&self) -> Result<()> {
        let text = serde_json::to_string(&self.state).map_err(|e| StoreError::Other(e.to_string()))?;
        atomic_write(&self.state_dir.join("state.json"), text.as_bytes())?;
        Ok(())
    }

    fn set_dirty(&mut self, value: bool) -> Result<()> {
        self.state.dirty = value;
        if !value {
            self.state.pending_merged.clear();
        }
        self.save_state()
    }

    fn add_pending_merge(&mut self, generation: Option<String>) -> Result<()> {
        if let Some(g) = generation {
            self.state.pending_merged.push(g);
        }
        self.set_dirty(true)
    }

    fn msg(&mut self, text: impl Into<String>) {
        let text = text.into();
        if !self.messages.contains(&text) {
            self.messages.push(text);
        }
    }

    // ------------------------------------------------------------ file helpers

    fn tmp_path(&self) -> Result<PathBuf> {
        let dir = self.state_dir.join("tmp");
        fs::create_dir_all(&dir)?;
        Ok(dir.join(format!("{}.sqlite", new_id())))
    }

    /// Copy a database out of the data folder into a local temp file and validate it.
    fn fetch(&self, path: &Path, gz: bool) -> Result<PathBuf> {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let tmp = self.tmp_path()?;
        let copied = if gz {
            File::open(path)
                .and_then(|f| io::copy(&mut GzDecoder::new(f), &mut File::create(&tmp)?))
                .map(|_| ())
        } else {
            fs::copy(path, &tmp).map(|_| ())
        };
        copied.map_err(|e| StoreError::InvalidDatabase(format!("{name}: nicht lesbar ({e})")))?;
        if !has_sqlite_magic(&tmp) {
            return Err(StoreError::InvalidDatabase(format!("{name}: keine SQLite-Datenbank")));
        }
        let check = || -> std::result::Result<(String, Option<String>), DbError> {
            let conn = db::connect(&tmp)?;
            let result: String = conn.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
            Ok((result, get_meta(&conn, "app_id")?))
        };
        let (result, app_id) = check().map_err(|e| StoreError::InvalidDatabase(format!("{name}: beschädigt ({e})")))?;
        if result != "ok" {
            return Err(StoreError::InvalidDatabase(format!("{name}: beschädigt ({result})")));
        }
        let accepted = app_id
            .as_deref()
            .is_some_and(|id| id == APP_ID || LEGACY_APP_IDS.contains(&id));
        if !accepted {
            return Err(StoreError::InvalidDatabase(format!(
                "{name}: kein Dienstwerk-Datenbestand"
            )));
        }
        Ok(tmp)
    }

    fn inspect(&self, path: &Path) -> Result<Info> {
        let conn = db::connect(path)?;
        let dataset_id = get_meta(&conn, "dataset_id")?;
        let generation = get_meta(&conn, "generation")?.filter(|g| !g.is_empty());
        let schema = db::schema_version(&conn)?;
        drop(conn);
        if self.has_working() {
            let mine = self.dataset_id()?;
            if mine.is_some() && dataset_id != mine {
                return Err(StoreError::WrongDataset(format!(
                    "Der Datenordner {} enthält einen anderen Datenbestand als dieses Gerät.",
                    self.data_dir.display()
                )));
            }
        }
        if schema > self.schema {
            return Err(DbError::SchemaTooNew {
                found: schema,
                supported: self.schema,
            }
            .into());
        }
        Ok(Info { generation })
    }

    fn move_aside(&self, path: &Path, sub: &str) -> Result<()> {
        let dest_dir = self.history_dir().join(sub);
        fs::create_dir_all(&dest_dir)?;
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let (stem, suffix) = match name.rfind('.') {
            Some(i) if i > 0 => (name[..i].to_owned(), name[i..].to_owned()),
            _ => (name.clone(), String::new()),
        };
        let mut dest = dest_dir.join(&name);
        let mut n = 1;
        while dest.exists() {
            n += 1;
            dest = dest_dir.join(format!("{stem}-{n}{suffix}"));
        }
        fs::rename(path, dest)?;
        Ok(())
    }

    pub fn dataset_id(&self) -> Result<Option<String>> {
        Ok(get_meta(&self.read()?, "dataset_id")?)
    }

    // ------------------------------------------------------------ setup

    fn backup_local_dbs(&mut self) -> Result<()> {
        let existing: Vec<PathBuf> = [self.working_path(), self.base_path()]
            .into_iter()
            .filter(|p| p.exists())
            .collect();
        if existing.is_empty() {
            return Ok(());
        }
        let stamp = jiff::Timestamp::now().strftime("%Y%m%d-%H%M%S").to_string();
        let dest = self.state_dir.join("replaced").join(stamp);
        fs::create_dir_all(&dest)?;
        for p in existing {
            if let Some(name) = p.file_name() {
                fs::rename(&p, dest.join(name))?;
            }
        }
        self.msg(format!(
            "Bisherige lokale Daten wurden nach {} gesichert.",
            dest.display()
        ));
        Ok(())
    }

    /// Create a new, empty dataset in the data folder.
    pub fn create_new(&mut self) -> Result<()> {
        if self.canonical_path().exists() {
            return Err(StoreError::Other(format!(
                "Im Datenordner {} existiert bereits ein Datenbestand.",
                self.data_dir.display()
            )));
        }
        fs::create_dir_all(&self.data_dir)?;
        self.backup_local_dbs()?;
        let mut conn = db::connect(&self.working_path())?;
        db::migrate_to(&conn, self.schema)?;
        db::transaction(&mut conn, |tx| -> std::result::Result<(), DbError> {
            set_meta(tx, "app_id", Some(APP_ID))?;
            set_meta(tx, "dataset_id", Some(&new_id()))?;
            set_meta(tx, "created_at", Some(Timestamp::now().as_str()))?;
            set_meta(tx, "generation", Some(""))?;
            Ok(())
        })?;
        drop(conn);
        self.state = State {
            dirty: true,
            ..State::default()
        };
        self.save_state()?;
        self.publish_now()?;
        Ok(())
    }

    /// Create a new dataset in an empty data folder from a JSON export.
    pub fn restore(&mut self, export: &serde_json::Value) -> Result<()> {
        if self.canonical_path().exists() {
            return Err(StoreError::Other(format!(
                "Im Datenordner {} existiert bereits ein Datenbestand.",
                self.data_dir.display()
            )));
        }
        fs::create_dir_all(&self.data_dir)?;
        self.backup_local_dbs()?;
        let mut conn = db::connect(&self.working_path())?;
        crate::io::json_export::restore(&mut conn, export).map_err(|e| StoreError::Other(e.to_string()))?;
        drop(conn);
        self.state = State {
            dirty: true,
            ..State::default()
        };
        self.save_state()?;
        self.publish_now()?;
        Ok(())
    }

    fn adopt_legacy_app_id(&mut self) -> Result<()> {
        let conn = db::connect(&self.working_path())?;
        let legacy = get_meta(&conn, "app_id")?.is_some_and(|id| LEGACY_APP_IDS.contains(&id.as_str()));
        if legacy {
            set_meta(&conn, "app_id", Some(APP_ID))?;
        }
        drop(conn);
        if legacy {
            self.set_dirty(true)?;
        }
        Ok(())
    }

    /// Take over a data folder from the time the program was called "Dienstbuch" (≤ 1.1).
    fn adopt_legacy_files(&mut self) {
        let legacy = self.data_dir.join(LEGACY_CANONICAL_NAME);
        if legacy.is_file() && !self.canonical_path().exists() {
            match fs::rename(&legacy, self.canonical_path()).and_then(|()| sync_dir(&self.data_dir)) {
                Ok(()) => self.msg(format!(
                    "Datenbank {LEGACY_CANONICAL_NAME} wurde in {CANONICAL_NAME} umbenannt (neuer Programmname)."
                )),
                Err(e) => self.msg(format!(
                    "Alte Dateinamen im Datenordner konnten nicht übernommen werden: {e}"
                )),
            }
        }
    }

    /// Set this device up with the dataset already present in the data folder.
    pub fn join(&mut self) -> Result<()> {
        if self.data_dir_available() {
            self.adopt_legacy_files();
        }
        if !self.canonical_path().exists() {
            return Err(StoreError::NotInitialized(format!(
                "Im Datenordner {} wurde kein Datenbestand gefunden.",
                self.data_dir.display()
            )));
        }
        let incoming = self.fetch(&self.canonical_path(), false)?;
        self.backup_local_dbs()?;
        self.inspect(&incoming)?;
        copy_db(&incoming, &self.base_path())?;
        copy_db(&incoming, &self.working_path())?;
        self.state = State::default();
        self.save_state()?;
        self.migrate_working()?;
        self.sync()
    }

    fn migrate_working(&mut self) -> Result<()> {
        let version = db::schema_version(&db::connect(&self.working_path())?)?;
        if version > self.schema {
            return Err(DbError::SchemaTooNew {
                found: version,
                supported: self.schema,
            }
            .into());
        }
        self.adopt_legacy_app_id()?;
        if version == self.schema {
            return Ok(());
        }
        self.snapshot(&format!("pre-migration-v{version}"))?;
        db::migrate_to(&db::connect(&self.working_path())?, self.schema)?;
        self.set_dirty(true)?;
        self.msg(format!("Datenbestand auf Schema-Version {} aktualisiert.", self.schema));
        Ok(())
    }

    /// Prepare for use: migrate the working copy and synchronise with the data folder. A newer schema in the
    /// data folder switches to read-only mode instead of failing.
    pub fn open(&mut self) -> Result<()> {
        if !self.has_working() {
            return Err(StoreError::NotInitialized(
                "Auf diesem Gerät ist noch kein Datenbestand eingerichtet. Zuerst: dienstwerk init <Datenordner>"
                    .into(),
            ));
        }
        self.migrate_working()?;
        match self.sync() {
            Err(e) if e.is_schema_too_new() => {
                self.read_only = true;
                self.msg(format!("{e} Bis dahin ist nur Lesen möglich."));
                Ok(())
            }
            other => other,
        }
    }

    // ------------------------------------------------------------ public API

    /// A connection to the working copy for reading.
    pub fn read(&self) -> Result<Connection> {
        Ok(db::connect(&self.working_path())?)
    }

    /// Write transaction on the working copy, published to the data folder on success. On error nothing is
    /// changed and nothing is published.
    pub fn transaction<T, E>(
        &mut self,
        f: impl FnOnce(&rusqlite::Transaction<'_>) -> std::result::Result<T, E>,
    ) -> std::result::Result<T, E>
    where
        E: From<StoreError> + From<rusqlite::Error>,
    {
        if self.read_only {
            return Err(StoreError::ReadOnly.into());
        }
        self.integrate_inputs()?;
        let was_dirty = self.dirty();
        self.set_dirty(true)?;
        let before = self.copy_working();
        let outcome = (|| {
            let mut conn = db::connect(&self.working_path()).map_err(StoreError::from)?;
            db::transaction(&mut conn, f)
        })();
        match outcome {
            Ok(value) => {
                if let Some(before) = before {
                    self.record_step(before);
                }
                self.integrate_inputs()?;
                self.publish_now()?;
                Ok(value)
            }
            Err(e) => {
                if let Some(before) = before {
                    let _ = fs::remove_file(before);
                }
                if !was_dirty {
                    self.set_dirty(false)?;
                }
                Err(e)
            }
        }
    }

    // ------------------------------------------------------------ undo / redo (sync/undo.rs)

    /// A copy of the working database for the history (`None` if it can't be made: then that change simply
    /// can't be undone).
    fn copy_working(&self) -> Option<PathBuf> {
        let path = self.tmp_path().ok()?;
        match copy_db(&self.working_path(), &path) {
            Ok(()) => Some(path),
            Err(e) => {
                log::warn!("Kopie für „Rückgängig“ nicht möglich: {e}");
                None
            }
        }
    }

    fn record_step(&mut self, before: PathBuf) {
        let Some(after) = self.copy_working() else {
            let _ = fs::remove_file(before);
            return;
        };
        let label = db::connect(&before)
            .and_then(|b| Ok((b, db::connect(&after)?)))
            .map_err(StoreError::from)
            .and_then(|(b, a)| Ok(undo::describe(&b, &a)?));
        match label {
            Ok(Some(label)) => self.history.push(Step {
                label,
                before,
                after,
                parked: Vec::new(),
            }),
            outcome => {
                if let Err(e) = outcome {
                    log::warn!("Änderung für „Rückgängig“ nicht lesbar: {e}");
                }
                let _ = fs::remove_file(before);
                let _ = fs::remove_file(after);
            }
        }
    }

    /// What the next undo would revert (German, e.g. "Dienst Nr. 12 angelegt").
    pub fn undo_label(&self) -> Option<&str> {
        self.history.undo.last().map(|s| s.label.as_str())
    }

    /// What the next redo would repeat.
    pub fn redo_label(&self) -> Option<&str> {
        self.history.redo.last().map(|s| s.label.as_str())
    }

    /// Revert the newest change of this session (keeping everything that happened since); returns what it was.
    /// Form files generated by it are moved out of the data folder if unchanged (and back on redo).
    pub fn undo(&mut self) -> Result<Option<String>> {
        let Some(mut step) = self.history.undo.pop() else {
            return Ok(None);
        };
        if let Err(e) = self.apply_change(&step.after, &step.before) {
            self.history.undo.push(step);
            return Err(e);
        }
        step.parked = self.park_forms(&step.after);
        let label = step.label.clone();
        self.history.redo.push(step);
        Ok(Some(label))
    }

    /// Repeat the change undone last; returns what it was.
    pub fn redo(&mut self) -> Result<Option<String>> {
        let Some(mut step) = self.history.redo.pop() else {
            return Ok(None);
        };
        if let Err(e) = self.apply_change(&step.before, &step.after) {
            self.history.redo.push(step);
            return Err(e);
        }
        for p in step.parked.drain(..) {
            if !p.target.exists()
                && let Err(e) = move_file(&p.parked, &p.target)
            {
                log::warn!("Formular {} nicht zurückgelegt: {e}", p.target.display());
            }
        }
        let label = step.label.clone();
        self.history.undo.push(step);
        Ok(Some(label))
    }

    /// Merge the change from `from` to `to` into the working copy and publish it.
    fn apply_change(&mut self, from: &Path, to: &Path) -> Result<()> {
        if self.read_only {
            return Err(StoreError::ReadOnly);
        }
        self.integrate_inputs()?;
        self.set_dirty(true)?;
        let report = {
            let base = db::connect(from)?;
            let other = db::connect(to)?;
            let mut wc = db::connect(&self.working_path())?;
            merge3(Some(&base), &mut wc, &other, &self.device.name, "Rückgängig")?
        };
        for line in report.summary() {
            self.msg(line);
        }
        self.integrate_inputs()?;
        self.publish_now()?;
        Ok(())
    }

    /// Requests in `after` that are gone now: move their form files away if nobody changed them.
    fn park_forms(&self, after: &Path) -> Vec<Parked> {
        let found = (|| -> Result<Vec<(String, String, Option<String>)>> {
            let ac = db::connect(after)?;
            let wc = db::connect(&self.working_path())?;
            let mut stmt =
                ac.prepare("SELECT id, file_name, file_sha256 FROM pay_request WHERE file_name IS NOT NULL")?;
            let rows: Vec<(String, String, Option<String>)> = stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<rusqlite::Result<_>>()?;
            let mut gone = Vec::new();
            for row in rows {
                let exists: bool = wc.query_row(
                    "SELECT EXISTS (SELECT 1 FROM pay_request WHERE id = ?1)",
                    [&row.0],
                    |r| r.get(0),
                )?;
                if !exists {
                    gone.push(row);
                }
            }
            Ok(gone)
        })();
        let mut parked = Vec::new();
        for (_, file, sha) in found.unwrap_or_default() {
            let target = self.data_dir.join(&file);
            let unchanged =
                fs::read(&target).is_ok_and(|data| sha.as_deref() == Some(crate::forms::sha256_hex(&data).as_str()));
            if !unchanged {
                continue;
            }
            let Ok(place) = self.tmp_path() else { continue };
            match move_file(&target, &place) {
                Ok(()) => parked.push(Parked { target, parked: place }),
                Err(e) => log::warn!("Formular {} nicht weggeräumt: {e}", target.display()),
            }
        }
        parked
    }

    pub fn sync(&mut self) -> Result<()> {
        self.integrate_inputs()?;
        if self.dirty() {
            self.publish_now()?;
        }
        Ok(())
    }

    /// Compressed backup of the working copy, e.g. before a migration or an import.
    pub fn snapshot(&mut self, label: &str) -> Result<Option<PathBuf>> {
        if !self.has_working() {
            return Ok(None);
        }
        let now = Timestamp::now();
        let root = if self.data_dir_available() {
            self.history_dir()
        } else {
            self.state_dir.join("backups")
        };
        let generation = head(&self.working_path())?.unwrap_or_else(|| "none".to_owned());
        let tmp = self.tmp_path()?;
        copy_db(&self.working_path(), &tmp)?;
        let dest = root
            .join(label)
            .join(format!("{label}-{}Z-{generation}.sqlite.gz", ts_compact(&now)));
        atomic_write(&dest, &gzip(&fs::read(&tmp)?, 9)?)?;
        Ok(Some(dest))
    }

    // ------------------------------------------------------------ integrating changes from elsewhere

    fn integrate_inputs(&mut self) -> Result<()> {
        if !self.data_dir_available() {
            self.msg(format!(
                "Datenordner {} ist nicht erreichbar – Änderungen bleiben vorerst lokal gespeichert.",
                self.data_dir.display()
            ));
            return Ok(());
        }
        self.adopt_legacy_files();
        self.integrate_canonical()?;
        for path in self.conflict_copies() {
            self.integrate_file(&path, Kind::Conflict)?;
        }
        for path in self.orphan_snapshots()? {
            self.integrate_file(&path, Kind::Orphan)?;
        }
        Ok(())
    }

    fn integrate_canonical(&mut self) -> Result<()> {
        if !self.canonical_path().exists() {
            self.msg("Die Datenbank im Datenordner fehlt – sie wird aus der lokalen Kopie neu geschrieben.");
            return self.set_dirty(true);
        }
        let incoming = match self.fetch(&self.canonical_path(), false) {
            Ok(path) => path,
            Err(StoreError::InvalidDatabase(e)) => {
                self.msg(format!(
                    "Die Datenbank im Datenordner ist unbrauchbar ({e}) – sie wird aus der lokalen Kopie neu geschrieben."
                ));
                return self.set_dirty(true);
            }
            Err(e) => return Err(e),
        };
        let theirs = self.inspect(&incoming)?.generation; // WrongDataset / SchemaTooNew
        let base = if self.base_path().exists() {
            head(&self.base_path())?
        } else {
            None
        };
        if theirs == base {
            return Ok(());
        }
        let mine = head(&self.working_path())?;
        let graph = Graph::load(&[&db::connect(&self.working_path())?, &db::connect(&incoming)?])?;

        if theirs
            .as_ref()
            .is_some_and(|t| graph.ancestors(mine.as_deref()).contains(t))
        {
            if theirs != mine {
                self.msg("Die Datenbank im Datenordner ist älter als der lokale Stand – sie wird aktualisiert.");
                self.set_dirty(true)?;
            }
            return copy_db(&incoming, &self.base_path());
        }
        if !self.dirty()
            && mine
                .as_ref()
                .is_some_and(|m| graph.ancestors(theirs.as_deref()).contains(m))
        {
            // Fast-forward: the folder simply has a newer version.
            copy_db(&incoming, &self.working_path())?;
            copy_db(&incoming, &self.base_path())?;
            return self.migrate_working();
        }
        self.merge_from(&incoming, "Datenordner")?;
        copy_db(&incoming, &self.base_path())?;
        self.add_pending_merge(theirs)
    }

    fn integrate_file(&mut self, path: &Path, kind: Kind) -> Result<()> {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let fetched = self
            .fetch(path, kind == Kind::Orphan)
            .and_then(|tmp| self.inspect(&tmp).map(|info| (tmp, info)));
        let (incoming, info) = match fetched {
            Ok(v) => v,
            Err(e @ (StoreError::InvalidDatabase(_) | StoreError::WrongDataset(_))) => {
                self.msg(format!("{name} wird ignoriert: {e}"));
                if kind == Kind::Orphan {
                    self.state.ignored_snapshots.push(name);
                    self.save_state()?;
                }
                return Ok(());
            }
            Err(e) => return Err(e),
        };
        let wc = db::connect(&self.working_path())?;
        let graph = Graph::load(&[&wc, &db::connect(&incoming)?])?;
        let mine = get_meta(&wc, "generation")?.filter(|g| !g.is_empty());
        drop(wc);
        let contained = info
            .generation
            .as_ref()
            .is_some_and(|t| graph.ancestors(mine.as_deref()).contains(t));
        if !contained {
            let source = if kind == Kind::Conflict {
                "Konfliktkopie"
            } else {
                "verlorene Version aus dem Verlauf"
            };
            self.merge_from(&incoming, source)?;
            self.add_pending_merge(info.generation)?;
        }
        if kind == Kind::Conflict {
            self.move_aside(path, "merged")?;
            self.msg(format!("Konfliktkopie {name} wurde eingearbeitet."));
        } else {
            self.msg(format!(
                "Eine verlorene Version ({name}) wurde aus dem Verlauf wiederhergestellt."
            ));
        }
        Ok(())
    }

    fn merge_from(&mut self, incoming: &Path, source: &str) -> Result<MergeReport> {
        let other = self.tmp_path()?;
        copy_db(incoming, &other)?; // `incoming` may become the new base; keep it unmodified
        let oc = db::connect(&other)?;
        let mut wc = db::connect(&self.working_path())?;
        db::migrate_to(&oc, self.schema)?;
        let graph = Graph::load(&[&wc, &oc])?;
        let mine = get_meta(&wc, "generation")?.filter(|g| !g.is_empty());
        let theirs = get_meta(&oc, "generation")?.filter(|g| !g.is_empty());
        let base_path = match graph.common_ancestor(mine.as_deref(), theirs.as_deref()) {
            Some(lca) => self.locate_generation(&lca)?,
            None => None,
        };
        let bc = base_path.map(|p| db::connect(&p)).transpose()?;
        if let Some(bc) = &bc {
            db::migrate_to(bc, self.schema)?;
        }
        let report = merge3(bc.as_ref(), &mut wc, &oc, &self.device.name, source)?;
        for line in report.summary() {
            self.msg(line);
        }
        Ok(report)
    }

    fn locate_generation(&self, generation: &str) -> Result<Option<PathBuf>> {
        let mut candidates = vec![self.base_path()];
        if !self.dirty() {
            candidates.push(self.working_path());
        }
        for p in candidates {
            if p.exists() && head(&p)?.as_deref() == Some(generation) {
                let tmp = self.tmp_path()?;
                copy_db(&p, &tmp)?;
                return Ok(Some(tmp));
            }
        }
        for s in self.snapshot_entries() {
            if s.generation == generation
                && let Ok(tmp) = self.fetch(&s.path, true)
            {
                return Ok(Some(tmp));
            }
        }
        Ok(None)
    }

    /// Any non-hidden SQLite file next to the canonical one – independent of the sync tool's naming.
    fn conflict_copies(&self) -> Vec<PathBuf> {
        let Ok(entries) = fs::read_dir(&self.data_dir) else {
            return Vec::new();
        };
        let mut found: Vec<PathBuf> = entries
            .filter_map(std::result::Result::ok)
            .map(|e| e.path())
            .filter(|p| {
                let name = p
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                name != CANONICAL_NAME
                    && !name.starts_with('.')
                    && p.is_file()
                    && !["-journal", "-wal", "-shm", ".tmp"].iter().any(|s| name.ends_with(s))
                    && has_sqlite_magic(p)
            })
            .collect();
        found.sort();
        found
    }

    /// History snapshots `history/<year>/<month>/dienstwerk-…sqlite.gz`, oldest first.
    fn snapshot_entries(&self) -> Vec<Snapshot> {
        let mut entries = Vec::new();
        let dirs = |p: &Path| -> Vec<PathBuf> {
            fs::read_dir(p)
                .map(|rd| rd.filter_map(std::result::Result::ok).map(|e| e.path()).collect())
                .unwrap_or_default()
        };
        for year in dirs(&self.history_dir()).into_iter().filter(|p| p.is_dir()) {
            for month in dirs(&year).into_iter().filter(|p| p.is_dir()) {
                for file in dirs(&month) {
                    let name = file
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    if let Some((written, generation)) = parse_snapshot_name(&name) {
                        entries.push(Snapshot {
                            written,
                            generation,
                            path: file,
                        });
                    }
                }
            }
        }
        entries.sort_by(|a, b| (a.written, &a.generation, &a.path).cmp(&(b.written, &b.generation, &b.path)));
        entries
    }

    fn known_generations(&self) -> Result<BTreeSet<String>> {
        let conn = self.read()?;
        let mut stmt = conn.prepare("SELECT id FROM generation_log")?;
        let ids = stmt.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        Ok(ids)
    }

    fn orphan_snapshots(&self) -> Result<Vec<PathBuf>> {
        let known = self.known_generations()?;
        let now = jiff::Timestamp::now().as_second();
        Ok(self
            .snapshot_entries()
            .into_iter()
            .filter(|s| {
                let name = s
                    .path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                !known.contains(&s.generation)
                    && !self.state.ignored_snapshots.contains(&name)
                    && now - s.written.as_second() >= self.orphan_grace_seconds
            })
            .map(|s| s.path)
            .collect())
    }

    // ------------------------------------------------------------ publishing

    fn publish_now(&mut self) -> Result<bool> {
        if !self.data_dir_available() {
            self.msg(format!(
                "Datenordner {} ist nicht erreichbar – Änderungen bleiben vorerst lokal gespeichert.",
                self.data_dir.display()
            ));
            return Ok(false);
        }
        let now = Timestamp::now();
        let generation = new_id();
        let tmp = self.data_dir.join(TMP_NAME);
        let merged = self.state.pending_merged.clone();
        let device = self.device.name.clone();
        let mut conn = db::connect(&self.working_path())?;
        db::transaction(&mut conn, |tx| -> std::result::Result<(), DbError> {
            let parent = get_meta(tx, "generation")?.filter(|g| !g.is_empty());
            let merged_json = if merged.is_empty() {
                None
            } else {
                serde_json::to_string(&merged).ok()
            };
            tx.execute(
                "INSERT INTO generation_log (id, parent_id, merged_ids, device, written_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![generation, parent, merged_json, device, now],
            )?;
            set_meta(tx, "generation", Some(&generation))?;
            set_meta(tx, "parent_generation", parent.as_deref())?;
            set_meta(tx, "written_by_device", Some(&device))?;
            set_meta(tx, "written_at", Some(now.as_str()))?;
            set_meta(tx, "app_version", Some(crate::VERSION))?;
            Ok(())
        })?;
        match fs::remove_file(&tmp) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
        conn.backup(MAIN_DB, &tmp, None::<fn(rusqlite::backup::Progress)>)?;
        drop(conn);
        crate::fsutil::sync_file(&tmp)?;
        fs::rename(&tmp, self.canonical_path())?;
        sync_dir(&self.data_dir)?;
        copy_db(&self.working_path(), &self.base_path())?;
        self.set_dirty(false)?;

        if let Some(exporter) = &self.exporter {
            let result = self
                .read()
                .map_err(|e| e.to_string())
                .and_then(|rc| exporter(&rc, &self.export_dir()));
            match result {
                Ok(()) => {
                    let _ = fs::remove_file(self.export_dir().join(LEGACY_EXPORT_NAME)); // replaced by the new file
                }
                Err(e) => self.msg(format!("Export konnte nicht geschrieben werden: {e}")),
            }
        }
        let ts = ts_compact(&now);
        let snap = self
            .history_dir()
            .join(&ts[..4])
            .join(&ts[4..6])
            .join(format!("dienstwerk-{ts}Z-{generation}.sqlite.gz"));
        let written = fs::read(self.working_path())
            .and_then(|bytes| gzip(&bytes, 6))
            .and_then(|gz| atomic_write(&snap, &gz));
        match written.map_err(StoreError::from).and_then(|()| self.prune_history()) {
            Ok(()) => {}
            Err(e) => self.msg(format!("Verlaufssicherung konnte nicht geschrieben werden: {e}")),
        }
        Ok(true)
    }

    fn prune_history(&self) -> Result<()> {
        let known = self.known_generations()?;
        for path in snapshots_to_delete(&self.snapshot_entries(), &known, jiff::Timestamp::now()) {
            let _ = fs::remove_file(path);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_names() {
        let gen_ = "01a2187e-d0df-70d6-95bf-4e51dcd82e0f";
        let (ts, g) = parse_snapshot_name(&format!("dienstwerk-20261126T204803Z-{gen_}.sqlite.gz")).unwrap();
        assert_eq!(g, gen_);
        assert_eq!(ts.to_string(), "2026-11-26T20:48:03Z");
        assert!(parse_snapshot_name(&format!("dienstbuch-20261126T204803Z-{gen_}.sqlite.gz")).is_some());
        assert!(parse_snapshot_name(&format!("pre-migration-v4-20261126T204803Z-{gen_}.sqlite.gz")).is_none());
        assert!(parse_snapshot_name("dienstwerk-20261126T204803Z-none.sqlite.gz").is_none());
        assert!(parse_snapshot_name(&format!("dienstwerk-20261326T204803Z-{gen_}.sqlite.gz")).is_none());
    }

    #[test]
    fn compact_timestamps() {
        assert_eq!(
            ts_compact(&Timestamp::from_stored("2026-11-26T20:48:03.123Z")),
            "20261126T204803"
        );
    }
}
