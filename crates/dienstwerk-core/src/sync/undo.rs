//! Undo and redo of the changes of this session (DESIGN.md §5.5).
//!
//! Every [`Store::transaction`](super::store::Store::transaction) keeps a copy of the working database from
//! just before and just after it. Undoing it is a three-way merge into the current working copy with the
//! copy from *after* as the common ancestor and the copy from *before* as the other side: exactly that change
//! is reverted, while everything that happened since (later changes, other devices' data) stays. Redo is the
//! same merge the other way round. The copies live in the store's temp folder, so the history ends with the
//! session (closing the window, switching data sets).

use std::collections::BTreeMap;
use std::path::PathBuf;

use rusqlite::Connection;

use super::merge::Cell;

/// A form file moved out of the data folder because its request was undone (put back on redo).
#[derive(Debug)]
pub(crate) struct Parked {
    pub target: PathBuf,
    pub parked: PathBuf,
}

/// One change: the working database before and after it.
#[derive(Debug)]
pub(crate) struct Step {
    pub label: String,
    pub before: PathBuf,
    pub after: PathBuf,
    pub parked: Vec<Parked>,
}

impl Step {
    pub fn discard(self) {
        for path in [self.before, self.after]
            .into_iter()
            .chain(self.parked.into_iter().map(|p| p.parked))
        {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Steps that can be undone (newest last) and redone (next one last).
#[derive(Debug, Default)]
pub(crate) struct History {
    pub undo: Vec<Step>,
    pub redo: Vec<Step>,
}

/// At most this many steps are kept.
pub(crate) const DEPTH: usize = 100;

impl History {
    pub fn push(&mut self, step: Step) {
        for s in self.redo.drain(..) {
            s.discard();
        }
        self.undo.push(step);
        if self.undo.len() > DEPTH {
            self.undo.remove(0).discard();
        }
    }
}

/// Tables a user recognises, with singular and plural.
const NOUNS: &[(&str, &str, &str)] = &[
    ("service", "Dienst", "Dienste"),
    ("payment", "Zahlung", "Zahlungen"),
    ("pay_request", "Anforderung", "Anforderungen"),
    ("checkout", "Check-out", "Check-outs"),
    ("venue", "Ort", "Orte"),
    ("payer", "Zahler", "Zahler"),
    ("setting", "Einstellung", "Einstellungen"),
];

/// Tables whose changes are only side effects (sync bookkeeping) – never a change of their own.
const BOOKKEEPING: &[&str] = &["merge_log", "generation_log"];

struct Rows {
    /// key → (running number, deleted, all values)
    rows: BTreeMap<Vec<Cell>, (Option<i64>, bool, Vec<Cell>)>,
}

fn rows(conn: &Connection, table: &crate::db::Table) -> rusqlite::Result<Rows> {
    let mut stmt = conn.prepare(&format!("SELECT * FROM {}", table.name))?;
    let names: Vec<String> = stmt.column_names().map(str::to_owned).collect();
    let pos = |name: &str| names.iter().position(|n| n == name);
    let keys: Vec<usize> = table.pk.iter().filter_map(|k| pos(k)).collect();
    let (number, deleted) = (pos("number"), pos("deleted_at"));
    let mut found = BTreeMap::new();
    let mut q = stmt.query([])?;
    while let Some(r) = q.next()? {
        let values: Vec<Cell> = (0..names.len())
            .map(|i| r.get_ref(i).map(Cell::from_ref))
            .collect::<rusqlite::Result<_>>()?;
        let key: Vec<Cell> = keys.iter().map(|&i| values[i].clone()).collect();
        let n = number.and_then(|i| values[i].as_int());
        let d = deleted.is_some_and(|i| !values[i].is_null());
        found.insert(key, (n, d, values));
    }
    Ok(Rows { rows: found })
}

/// German description of what changed between two copies, e.g. "Dienst Nr. 12 angelegt" or "2 Dienste
/// gelöscht (Nr. 3, 4)"; `None` when nothing changed.
pub fn describe(before: &Connection, after: &Connection) -> rusqlite::Result<Option<String>> {
    let mut parts: Vec<String> = Vec::new();
    let mut other = false;
    // the tables a user knows first (in the order of NOUNS), then the rest
    let mut tables: Vec<&crate::db::Table> = crate::db::TABLES
        .iter()
        .filter(|t| !BOOKKEEPING.contains(&t.name))
        .collect();
    tables.sort_by_key(|t| NOUNS.iter().position(|(n, _, _)| *n == t.name).unwrap_or(NOUNS.len()));
    for table in tables {
        let (b, a) = (rows(before, table)?, rows(after, table)?);
        // verb → running numbers (None for rows without one)
        let mut changes: BTreeMap<u8, Vec<Option<i64>>> = BTreeMap::new();
        for (key, (number, deleted, values)) in &a.rows {
            let verb = match b.rows.get(key) {
                None => 0,
                Some((_, was_deleted, old)) if old != values => match (was_deleted, deleted) {
                    (false, true) => 2,
                    (true, false) => 3,
                    _ => 1,
                },
                Some(_) => continue,
            };
            changes.entry(verb).or_default().push(*number);
        }
        for (key, (number, _, _)) in &b.rows {
            if !a.rows.contains_key(key) {
                changes.entry(2).or_default().push(*number);
            }
        }
        if changes.is_empty() {
            continue;
        }
        let Some((_, one, many)) = NOUNS.iter().find(|(t, _, _)| *t == table.name) else {
            other = true;
            continue;
        };
        for (verb, numbers) in changes {
            let verb = ["angelegt", "geändert", "gelöscht", "wiederhergestellt"][usize::from(verb)];
            let mut known: Vec<i64> = numbers.iter().flatten().copied().collect();
            known.sort_unstable();
            parts.push(match (numbers.len(), known.as_slice()) {
                (1, [n]) => format!("{one} Nr. {n} {verb}"),
                (1, _) => format!("{one} {verb}"),
                (count, []) => format!("{count} {many} {verb}"),
                (count, known) => {
                    let mut list: Vec<String> = known.iter().take(5).map(i64::to_string).collect();
                    if known.len() > 5 {
                        list.push("…".to_owned());
                    }
                    format!("{count} {many} {verb} (Nr. {})", list.join(", "))
                }
            });
        }
    }
    if parts.is_empty() && other {
        parts.push("Zuordnung geändert".to_owned());
    }
    Ok((!parts.is_empty()).then(|| parts.join(", ")))
}
