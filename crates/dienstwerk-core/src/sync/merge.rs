//! Three-way merge of two database copies against their common ancestor (DESIGN.md §5.4).
//!
//! A line-by-line port of `dienstwerk/sync/merge.py`: same rules, same report, same German messages. All copies
//! must already be migrated to the same schema. The result is written into `mine`.
//!
//! Rules per row (by primary key): unchanged on one side → the other side's version; changed on both → per
//! column: a column changed on one side only takes that change, a column changed on both sides goes to the
//! newer row (`updated_at`) and is reported as a conflict. Deleted on one side but edited on the other → the
//! edit wins and the row is restored. Afterwards duplicate running numbers are renumbered and payers/venues
//! created twice under the same name are combined.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use rusqlite::Connection;
use rusqlite::types::{ToSql, ToSqlOutput, Value as SqlValue, ValueRef};
use serde::Serialize;
use serde_json::{Value as Json, json};

use crate::db::{self, TABLES, Table};
use crate::types::{Date, Timestamp, new_id};

// ---------------------------------------------------------------- raw cells

/// One stored value, compared exactly like the Python version compares them.
#[derive(Debug, Clone)]
pub enum Cell {
    Null,
    Int(i64),
    Real(f64),
    Text(String),
    Blob(Vec<u8>),
}

impl Cell {
    fn rank(&self) -> u8 {
        match self {
            Cell::Null => 0,
            Cell::Int(_) | Cell::Real(_) => 1,
            Cell::Text(_) => 2,
            Cell::Blob(_) => 3,
        }
    }

    pub fn is_null(&self) -> bool {
        matches!(self, Cell::Null)
    }

    pub fn as_text(&self) -> Option<&str> {
        match self {
            Cell::Text(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_int(&self) -> Option<i64> {
        match self {
            Cell::Int(i) => Some(*i),
            _ => None,
        }
    }

    pub(crate) fn from_ref(value: ValueRef<'_>) -> Cell {
        match value {
            ValueRef::Null => Cell::Null,
            ValueRef::Integer(i) => Cell::Int(i),
            ValueRef::Real(f) => Cell::Real(f),
            ValueRef::Text(t) => Cell::Text(String::from_utf8_lossy(t).into_owned()),
            ValueRef::Blob(b) => Cell::Blob(b.to_vec()),
        }
    }

    fn to_json(&self) -> Json {
        match self {
            Cell::Null => Json::Null,
            Cell::Int(i) => json!(i),
            Cell::Real(f) => json!(f),
            Cell::Text(s) => json!(s),
            Cell::Blob(b) => json!(b),
        }
    }
}

impl PartialEq for Cell {
    fn eq(&self, other: &Cell) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Cell {}

impl PartialOrd for Cell {
    fn partial_cmp(&self, other: &Cell) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Cell {
    /// Total order (SQLite's: NULL < numbers < text < blobs) so cells can be map keys.
    fn cmp(&self, other: &Cell) -> Ordering {
        match (self, other) {
            (Cell::Int(a), Cell::Int(b)) => a.cmp(b),
            (Cell::Real(a), Cell::Real(b)) => a.total_cmp(b),
            #[allow(clippy::cast_precision_loss)] // only for ordering mixed numbers, never stored
            (Cell::Int(a), Cell::Real(b)) => (*a as f64).total_cmp(b),
            #[allow(clippy::cast_precision_loss)]
            (Cell::Real(a), Cell::Int(b)) => a.total_cmp(&(*b as f64)),
            (Cell::Text(a), Cell::Text(b)) => a.cmp(b),
            (Cell::Blob(a), Cell::Blob(b)) => a.cmp(b),
            _ => self.rank().cmp(&other.rank()),
        }
    }
}

impl fmt::Display for Cell {
    /// Like Python's `str()` of the value (used in conflict messages).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Cell::Null => f.write_str("None"),
            Cell::Int(i) => write!(f, "{i}"),
            Cell::Real(x) => write!(f, "{x}"),
            Cell::Text(s) => f.write_str(s),
            Cell::Blob(b) => write!(f, "<{} Bytes>", b.len()),
        }
    }
}

impl ToSql for Cell {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        Ok(match self {
            Cell::Null => ToSqlOutput::Owned(SqlValue::Null),
            Cell::Int(i) => ToSqlOutput::from(*i),
            Cell::Real(f) => ToSqlOutput::from(*f),
            Cell::Text(s) => ToSqlOutput::from(s.as_str()),
            Cell::Blob(b) => ToSqlOutput::from(b.as_slice()),
        })
    }
}

type Key = Vec<Cell>;
type Row = Vec<Cell>;
type TableRows = BTreeMap<Key, Row>;

/// Column layout of one table.
struct Layout {
    table: Table,
    cols: Vec<String>,
}

impl Layout {
    fn idx(&self, column: &str) -> Option<usize> {
        self.cols.iter().position(|c| c == column)
    }

    fn get<'a>(&self, row: &'a Row, column: &str) -> Option<&'a Cell> {
        self.idx(column).map(|i| &row[i])
    }

    fn key_of(&self, row: &Row) -> Key {
        self.table.pk.iter().filter_map(|c| self.get(row, c).cloned()).collect()
    }
}

fn load(conn: &Connection, layout: &Layout) -> rusqlite::Result<TableRows> {
    let mut stmt = conn.prepare(&format!("SELECT {} FROM {}", layout.cols.join(", "), layout.table.name))?;
    let n = layout.cols.len();
    let rows = stmt.query_map([], |r| {
        (0..n)
            .map(|i| r.get_ref(i).map(Cell::from_ref))
            .collect::<rusqlite::Result<Row>>()
    })?;
    let mut out = BTreeMap::new();
    for row in rows {
        let row = row?;
        out.insert(layout.key_of(&row), row);
    }
    Ok(out)
}

// ---------------------------------------------------------------- report

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Conflict {
    pub table: String,
    pub key: Vec<Json>,
    /// `*` = whole row decided (no common ancestor).
    pub column: String,
    pub mine: Json,
    pub theirs: Json,
    pub chosen: Json,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Renumbered {
    pub table: String,
    pub id: String,
    pub old: i64,
    pub new: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Deduplicated {
    pub table: String,
    pub value: String,
    pub kept: String,
    pub removed: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Restored {
    pub table: String,
    pub key: Vec<Json>,
}

/// What a merge did; stored in `merge_log` (as JSON, same shape as the Python version) when noteworthy.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct MergeReport {
    pub source: String,
    pub two_way: bool,
    pub conflicts: Vec<Conflict>,
    pub renumbered: Vec<Renumbered>,
    pub deduplicated: Vec<Deduplicated>,
    pub restored: Vec<Restored>,
    #[serde(skip)]
    pub changed: bool,
}

fn label(table: &str) -> &str {
    match table {
        "setting" => "Einstellung",
        "payer" => "Zahler",
        "venue" => "Ort",
        "payment" => "Zahlung",
        "service" => "Dienst",
        "pay_request" => "Anforderung",
        "request_item" => "Anforderungsposten",
        "checkout" => "Check-out",
        "checkout_item" => "Check-out-Posten",
        "merge_log" => "Merge-Protokoll",
        "generation_log" => "Versionsprotokoll",
        other => other,
    }
}

fn json_text(value: &Json) -> String {
    match value {
        Json::Null => "None".to_owned(),
        Json::String(s) => s.clone(),
        other => other.to_string(),
    }
}

impl MergeReport {
    pub fn noteworthy(&self) -> bool {
        !(self.conflicts.is_empty()
            && self.renumbered.is_empty()
            && self.deduplicated.is_empty()
            && self.restored.is_empty())
    }

    /// Human-readable lines (German), identical to the Python version's.
    pub fn summary(&self) -> Vec<String> {
        let prefix = if self.source.is_empty() {
            "Zusammenführung: ".to_owned()
        } else {
            format!("Zusammenführung ({}): ", self.source)
        };
        let mut lines = Vec::new();
        if self.two_way && !self.conflicts.is_empty() {
            lines.push(format!(
                "{prefix}kein gemeinsamer Stand gefunden – Unterschiede nach Zeitstempel entschieden."
            ));
        }
        for c in &self.conflicts {
            if c.column == "*" {
                let id: String = c
                    .key
                    .first()
                    .map(json_text)
                    .unwrap_or_default()
                    .chars()
                    .take(8)
                    .collect();
                lines.push(format!(
                    "{prefix}{} {id}… auf beiden Geräten geändert – neuere Version übernommen.",
                    label(&c.table)
                ));
            } else {
                lines.push(format!(
                    "{prefix}{}, Feld „{}“ auf beiden Geräten geändert: „{}“ (hier) / „{}“ (anderes Gerät) → „{}“ übernommen.",
                    label(&c.table),
                    c.column,
                    json_text(&c.mine),
                    json_text(&c.theirs),
                    json_text(&c.chosen)
                ));
            }
        }
        for r in &self.renumbered {
            if r.table == "service" {
                let date = r
                    .date
                    .as_deref()
                    .and_then(Date::parse_iso)
                    .map(|d| d.german())
                    .unwrap_or_default();
                lines.push(format!(
                    "{prefix}Nr. {} war doppelt vergeben – der Dienst vom {date} hat jetzt Nr. {}.",
                    r.old, r.new
                ));
            } else {
                lines.push(format!(
                    "{prefix}{} Nr. {} → Nr. {} (doppelt vergeben).",
                    label(&r.table),
                    r.old,
                    r.new
                ));
            }
        }
        for d in &self.deduplicated {
            lines.push(format!(
                "{prefix}{} „{}“ war doppelt angelegt – zusammengelegt.",
                label(&d.table),
                d.value
            ));
        }
        for r in &self.restored {
            lines.push(format!(
                "{prefix}Ein gelöschter Eintrag ({}) wurde wiederhergestellt, weil er auf einem anderen Gerät bearbeitet wurde.",
                label(&r.table)
            ));
        }
        lines
    }

    /// The JSON stored in `merge_log.details_json`.
    pub fn to_json(&self) -> Json {
        let mut value = serde_json::to_value(self).unwrap_or(Json::Null);
        if let Json::Object(map) = &mut value {
            map.insert("summary".to_owned(), json!(self.summary()));
        }
        value
    }
}

#[derive(Debug, thiserror::Error)]
pub enum MergeError {
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    #[error(transparent)]
    Db(#[from] db::DbError),
    #[error("Tabellenstruktur von „{0}“ stimmt nicht überein.")]
    Structure(String),
    #[error("Zusammenführung würde Verweise verletzen: {0}")]
    References(String),
}

// ---------------------------------------------------------------- merging

const META_COLUMNS: [&str; 3] = ["created_at", "updated_at", "deleted_at"];
const NUMBERED_TABLES: [&str; 3] = ["service", "pay_request", "checkout"];

/// (table, column) pairs that refer to a row.
type References = &'static [(&'static str, &'static str)];

/// table → (natural key column, references to re-point when duplicates are combined)
const NATURAL_KEYS: [(&str, &str, References); 2] = [
    (
        "payer",
        "short_name",
        &[
            ("payer", "parent_id"),
            ("venue", "default_payer_id"),
            ("service", "payer_id"),
            ("payment", "payer_id"),
            ("pay_request", "payer_id"),
        ],
    ),
    ("venue", "name", &[("service", "venue_id")]),
];

fn key_json(key: &Key) -> Vec<Json> {
    key.iter().map(Cell::to_json).collect()
}

fn updated_at<'a>(layout: &Layout, row: &'a Row) -> &'a str {
    layout.get(row, "updated_at").and_then(Cell::as_text).unwrap_or("")
}

fn newer(layout: &Layout, a: &Row, b: &Row) -> bool {
    updated_at(layout, a) > updated_at(layout, b)
}

fn merge_row(layout: &Layout, key: &Key, rb: Option<&Row>, rm: &Row, rt: &Row, report: &mut MergeReport) -> Row {
    let mut res: Row = Vec::with_capacity(layout.cols.len());
    for (i, col) in layout.cols.iter().enumerate() {
        let bv = rb.map(|r| &r[i]);
        let (mv, tv) = (&rm[i], &rt[i]);
        let value = if mv == tv {
            mv.clone()
        } else if bv == Some(mv) {
            tv.clone()
        } else if bv == Some(tv) {
            mv.clone()
        } else if col == "updated_at" {
            let (a, b) = (mv.as_text().unwrap_or(""), tv.as_text().unwrap_or(""));
            let max = if a >= b { a } else { b };
            if max.is_empty() {
                Cell::Null
            } else {
                Cell::Text(max.to_owned())
            }
        } else if col == "deleted_at" && !mv.is_null() && !tv.is_null() {
            if mv <= tv { mv.clone() } else { tv.clone() } // deleted on both sides
        } else {
            let chosen = if newer(layout, rt, rm) { tv.clone() } else { mv.clone() };
            report.conflicts.push(Conflict {
                table: layout.table.name.to_owned(),
                key: key_json(key),
                column: col.clone(),
                mine: mv.to_json(),
                theirs: tv.to_json(),
                chosen: chosen.to_json(),
            });
            chosen
        };
        res.push(value);
    }
    // Deleted on one side but edited on the other → keep the edit, undo the deletion.
    if let (Some(rb), Some(del)) = (rb, layout.idx("deleted_at"))
        && rb[del].is_null()
        && !res[del].is_null()
    {
        let mine_deleted = !rm[del].is_null() && rt[del].is_null();
        let theirs_deleted = !rt[del].is_null() && rm[del].is_null();
        if mine_deleted || theirs_deleted {
            let other = if mine_deleted { rt } else { rm };
            let edited = layout
                .cols
                .iter()
                .enumerate()
                .any(|(i, c)| !META_COLUMNS.contains(&c.as_str()) && other[i] != rb[i]);
            if edited {
                res[del] = Cell::Null;
                report.restored.push(Restored {
                    table: layout.table.name.to_owned(),
                    key: key_json(key),
                });
            }
        }
    }
    res
}

fn merge_table(
    layout: &Layout,
    b: &TableRows,
    m: &TableRows,
    t: &TableRows,
    report: &mut MergeReport,
    two_way: bool,
) -> TableRows {
    let mut out = BTreeMap::new();
    let keys: BTreeSet<&Key> = b.keys().chain(m.keys()).chain(t.keys()).collect();
    for key in keys {
        let (rb, rm, rt) = (b.get(key), m.get(key), t.get(key));
        if rm == rt {
            if let Some(row) = rm {
                out.insert(key.clone(), row.clone());
            }
            continue;
        }
        if two_way {
            match (rm, rt) {
                (Some(rm), Some(rt)) => {
                    let theirs_win = newer(layout, rt, rm);
                    out.insert(key.clone(), if theirs_win { rt.clone() } else { rm.clone() });
                    report.conflicts.push(Conflict {
                        table: layout.table.name.to_owned(),
                        key: key_json(key),
                        column: "*".to_owned(),
                        mine: Json::Null,
                        theirs: Json::Null,
                        chosen: json!(if theirs_win { "theirs" } else { "mine" }),
                    });
                }
                (Some(row), None) | (None, Some(row)) => {
                    out.insert(key.clone(), row.clone());
                }
                (None, None) => {}
            }
            continue;
        }
        match (rm, rt) {
            (Some(rm), Some(rt)) => {
                out.insert(key.clone(), merge_row(layout, key, rb, rm, rt, report));
            }
            // Hard-deleted on one side (only link tables are ever hard-deleted).
            (Some(present), None) | (None, Some(present)) => match rb {
                None => {
                    out.insert(key.clone(), present.clone()); // new on one side
                }
                Some(rb) if present != rb => {
                    out.insert(key.clone(), present.clone()); // deleted there, edited here → keep
                    report.restored.push(Restored {
                        table: layout.table.name.to_owned(),
                        key: key_json(key),
                    });
                }
                Some(_) => {}
            },
            (None, None) => {}
        }
    }
    out
}

fn set(layout: &Layout, row: &mut Row, column: &str, value: Cell) {
    if let Some(i) = layout.idx(column) {
        row[i] = value;
    }
}

/// Sort key: already published rows first, then the earlier created one, then the key itself.
fn priority(layout: &Layout, base: &TableRows, key: &Key, row: &Row) -> (bool, String, Key) {
    let created = layout
        .get(row, "created_at")
        .and_then(Cell::as_text)
        .unwrap_or("")
        .to_owned();
    (!base.contains_key(key), created, key.clone())
}

fn fix_numbers(
    layouts: &BTreeMap<&str, Layout>,
    finals: &mut BTreeMap<&str, TableRows>,
    bases: &BTreeMap<&str, TableRows>,
    report: &mut MergeReport,
    now: &Timestamp,
) {
    for table in NUMBERED_TABLES {
        let (Some(layout), Some(rows), Some(base)) = (layouts.get(table), finals.get_mut(table), bases.get(table))
        else {
            continue;
        };
        let Some(num) = layout.idx("number") else { continue };
        let mut by_number: BTreeMap<i64, Vec<Key>> = BTreeMap::new();
        for (key, row) in rows.iter() {
            if let Some(n) = row[num].as_int() {
                by_number.entry(n).or_default().push(key.clone());
            }
        }
        let mut highest = by_number.keys().next_back().copied().unwrap_or(0);
        for (number, mut keys) in by_number {
            if keys.len() < 2 {
                continue;
            }
            keys.sort_by_key(|k| rows.get(k).map(|r| priority(layout, base, k, r)));
            for key in keys.into_iter().skip(1) {
                let Some(row) = rows.get_mut(&key) else { continue };
                highest += 1;
                row[num] = Cell::Int(highest);
                set(layout, row, "updated_at", Cell::Text(now.as_str().to_owned()));
                report.renumbered.push(Renumbered {
                    table: table.to_owned(),
                    id: key.first().map(ToString::to_string).unwrap_or_default(),
                    old: number,
                    new: highest,
                    date: (table == "service")
                        .then(|| layout.get(row, "date").map(ToString::to_string))
                        .flatten(),
                });
            }
        }
    }
}

fn dedupe(
    layouts: &BTreeMap<&str, Layout>,
    finals: &mut BTreeMap<&str, TableRows>,
    bases: &BTreeMap<&str, TableRows>,
    report: &mut MergeReport,
    now: &Timestamp,
) {
    let now_cell = Cell::Text(now.as_str().to_owned());
    for (table, column, refs) in NATURAL_KEYS {
        let (Some(layout), Some(base)) = (layouts.get(table), bases.get(table)) else {
            continue;
        };
        let Some(rows) = finals.get(table) else { continue };
        let mut groups: BTreeMap<Cell, Vec<Key>> = BTreeMap::new();
        for (key, row) in rows {
            if layout.get(row, "deleted_at").is_none_or(Cell::is_null)
                && let Some(value) = layout.get(row, column)
            {
                groups.entry(value.clone()).or_default().push(key.clone());
            }
        }
        for (value, mut keys) in groups {
            if keys.len() < 2 {
                continue;
            }
            let Some(rows) = finals.get(table) else { continue };
            keys.sort_by_key(|k| rows.get(k).map(|r| priority(layout, base, k, r)));
            let Some(survivor) = keys[0].first().cloned() else {
                continue;
            };
            for key in keys.into_iter().skip(1) {
                let Some(loser) = key.first().cloned() else { continue };
                for (ref_table, ref_col) in refs {
                    let Some(ref_layout) = layouts.get(ref_table) else {
                        continue;
                    };
                    let Some(ref_idx) = ref_layout.idx(ref_col) else {
                        continue;
                    };
                    if let Some(ref_rows) = finals.get_mut(ref_table) {
                        for row in ref_rows.values_mut().filter(|r| r[ref_idx] == loser) {
                            row[ref_idx] = survivor.clone();
                            set(ref_layout, row, "updated_at", now_cell.clone());
                        }
                    }
                }
                if let Some(row) = finals.get_mut(table).and_then(|rows| rows.get_mut(&key)) {
                    set(layout, row, "deleted_at", now_cell.clone());
                    set(layout, row, "updated_at", now_cell.clone());
                }
                report.deduplicated.push(Deduplicated {
                    table: table.to_owned(),
                    value: value.to_string(),
                    kept: survivor.to_string(),
                    removed: loser.to_string(),
                });
            }
        }
    }
}

/// Merge `theirs` into `mine`. Without `base` (no common ancestor found), every differing row goes to the newer
/// side (row-level last-writer-wins) and is reported.
pub fn merge3(
    base: Option<&Connection>,
    mine: &mut Connection,
    theirs: &Connection,
    device: &str,
    source: &str,
) -> Result<MergeReport, MergeError> {
    let mut report = MergeReport {
        source: source.to_owned(),
        two_way: base.is_none(),
        ..MergeReport::default()
    };
    let now = Timestamp::now();
    let mut layouts: BTreeMap<&str, Layout> = BTreeMap::new();
    let mut bases: BTreeMap<&str, TableRows> = BTreeMap::new();
    let mut mines: BTreeMap<&str, TableRows> = BTreeMap::new();
    let mut finals: BTreeMap<&str, TableRows> = BTreeMap::new();

    for table in TABLES {
        let cols = db::columns(mine, table.name)?;
        if db::columns(theirs, table.name)? != cols
            || base
                .map(|b| db::columns(b, table.name))
                .transpose()?
                .is_some_and(|c| c != cols)
        {
            return Err(MergeError::Structure(table.name.to_owned()));
        }
        let layout = Layout { table: *table, cols };
        let b = match base {
            Some(conn) => load(conn, &layout)?,
            None => BTreeMap::new(),
        };
        let m = load(mine, &layout)?;
        let t = load(theirs, &layout)?;
        finals.insert(
            table.name,
            merge_table(&layout, &b, &m, &t, &mut report, base.is_none()),
        );
        bases.insert(table.name, b);
        mines.insert(table.name, m);
        layouts.insert(table.name, layout);
    }

    fix_numbers(&layouts, &mut finals, &bases, &mut report, &now);
    dedupe(&layouts, &mut finals, &bases, &mut report, &now);

    if report.noteworthy()
        && let (Some(layout), Some(rows)) = (layouts.get("merge_log"), finals.get_mut("merge_log"))
    {
        let id = new_id();
        let details = serde_json::to_string(&report.to_json()).unwrap_or_default();
        let mut row: Row = vec![Cell::Null; layout.cols.len()];
        set(layout, &mut row, "id", Cell::Text(id.clone()));
        set(layout, &mut row, "happened_at", Cell::Text(now.as_str().to_owned()));
        set(layout, &mut row, "device", Cell::Text(device.to_owned()));
        set(layout, &mut row, "details_json", Cell::Text(details));
        set(layout, &mut row, "acknowledged", Cell::Int(0));
        rows.insert(vec![Cell::Text(id)], row);
    }

    report.changed = TABLES.iter().any(|t| finals.get(t.name) != mines.get(t.name));
    if !report.changed {
        return Ok(report);
    }
    write_all(mine, &layouts, &finals)?;
    Ok(report)
}

fn write_all(
    mine: &mut Connection,
    layouts: &BTreeMap<&str, Layout>,
    finals: &BTreeMap<&str, TableRows>,
) -> Result<(), MergeError> {
    let tx = mine.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    tx.pragma_update(None, "defer_foreign_keys", "ON")?;
    for table in TABLES.iter().rev() {
        tx.execute(&format!("DELETE FROM {}", table.name), [])?;
    }
    for table in TABLES {
        let (Some(layout), Some(rows)) = (layouts.get(table.name), finals.get(table.name)) else {
            continue;
        };
        let placeholders = vec!["?"; layout.cols.len()].join(", ");
        let mut stmt = tx.prepare(&format!(
            "INSERT INTO {} ({}) VALUES ({placeholders})",
            table.name,
            layout.cols.join(", ")
        ))?;
        for row in rows.values() {
            stmt.execute(rusqlite::params_from_iter(row.iter()))?;
        }
    }
    let violations: Vec<String> = tx
        .prepare("PRAGMA foreign_key_check")?
        .query_map([], |r| {
            Ok(format!("{}:{}", r.get::<_, String>(0)?, r.get::<_, String>(2)?))
        })?
        .take(5)
        .collect::<rusqlite::Result<_>>()?;
    if !violations.is_empty() {
        return Err(MergeError::References(violations.join(", "))); // dropping `tx` rolls back
    }
    tx.commit()?;
    Ok(())
}
