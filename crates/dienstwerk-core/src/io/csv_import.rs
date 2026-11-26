//! CSV import of paper records (file format: `CSV_IMPORT_GUIDE.md`); port of `io/csv_import.py` with the same
//! rules and German messages. Validation happens completely before anything is written; the import is all or
//! nothing.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::Path;

use indexmap::IndexMap;
use rusqlite::Connection;

use crate::domain::{repo, rules, settings};
use crate::input::{InputError, parse_amount_cents, parse_date, parse_flag_or_date, parse_time};
use crate::types::{Cents, Date, PaymentMethod, PaymentOrigin, RequestOrigin, RequestStatus, Settlement, TimeOfDay};
use crate::values;

type Spec = &'static [(&'static str, &'static [&'static str])];

pub const SERVICE_SPEC: Spec = &[
    ("nr", &["nr", "nummer", "number"]),
    ("date", &["date", "datum"]),
    ("time", &["time", "beginn", "uhrzeit", "zeit"]),
    ("venue", &["venue", "ort"]),
    ("fee", &["fee", "betrag"]),
    ("payer", &["payer", "zahler"]),
    ("settlement", &["settlement", "abrechnung"]),
    ("requested", &["requested", "angefordert"]),
    ("request_group", &["request_group", "anforderung"]),
    ("paid_on", &["paid_on", "bezahlt_am", "bezahlt"]),
    ("payment_method", &["payment_method", "zahlungsart"]),
    ("payment_ref", &["payment_ref", "zahlungsreferenz", "referenz"]),
    ("payment_group", &["payment_group", "zahlung"]),
    ("note", &["note", "notiz", "anmerkung", "kommentar"]),
];
pub const VENUE_SPEC: Spec = &[
    ("venue", &["venue", "ort"]),
    ("full_name", &["full_name", "bezeichnung"]),
    ("municipality", &["municipality", "gemeinde"]),
    ("payer", &["payer", "zahler"]),
    ("payer_name", &["payer_name", "zahler_name"]),
    ("parent_payer", &["parent_payer", "pfarre"]),
    ("fee", &["fee", "betrag"]),
    ("time", &["time", "beginn", "uhrzeit"]),
    ("settlement", &["settlement", "abrechnung"]),
    ("note", &["note", "notiz"]),
];

pub fn parse_settlement(text: &str) -> Result<Settlement, InputError> {
    match text.trim().to_lowercase().as_str() {
        "formular" | "form" | "f" | "freiwilligenpauschale" => Ok(Settlement::Form),
        "bar" | "cash" | "b" | "bar ohne formular" | "bar, ohne formular" => Ok(Settlement::Cash),
        _ => Err(InputError(format!(
            "„{text}“: erwartet „formular“ oder „bar“ (bar = ohne Formular, kein Limit)"
        ))),
    }
}

fn parse_method(text: &str) -> Option<PaymentMethod> {
    match text.to_lowercase().as_str() {
        "bank" | "überweisung" | "ueberweisung" | "transfer" => Some(PaymentMethod::Transfer),
        "bar" | "cash" => Some(PaymentMethod::Cash),
        _ => None,
    }
}

/// An error or warning with its place in a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    pub file: String,
    pub line: Option<u64>,
    pub column: Option<String>,
    pub message: String,
}

impl fmt::Display for Issue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.file)?;
        if let Some(line) = self.line {
            write!(f, ", Zeile {line}")?;
        }
        if let Some(col) = self.column.as_ref().filter(|c| !c.is_empty()) {
            write!(f, ", Spalte „{col}“")?;
        }
        write!(f, ": {}", self.message)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportReport {
    pub dry_run: bool,
    pub errors: Vec<Issue>,
    pub warnings: Vec<Issue>,
    pub infos: Vec<String>,
    pub services: usize,
    pub venues_created: usize,
    pub payers_created: usize,
    pub requests: usize,
    pub payments: usize,
}

impl ImportReport {
    pub fn ok(&self) -> bool {
        self.errors.is_empty()
    }

    pub fn summary(&self) -> String {
        format!(
            "{} Dienste, {} neue Orte, {} neue Zahler, {} Anforderungen, {} Zahlungen",
            self.services, self.venues_created, self.payers_created, self.requests, self.payments
        )
    }

    fn error(&mut self, file: &str, line: Option<u64>, column: Option<&str>, message: impl Into<String>) {
        self.errors.push(Issue {
            file: file.into(),
            line,
            column: column.map(str::to_owned),
            message: message.into(),
        });
    }

    fn warn(&mut self, file: &str, line: Option<u64>, column: Option<&str>, message: impl Into<String>) {
        self.warnings.push(Issue {
            file: file.into(),
            line,
            column: column.map(str::to_owned),
            message: message.into(),
        });
    }
}

#[derive(Debug, Clone)]
struct PlanPayer {
    short: String,
    name: Option<String>,
    parent: Option<String>,
}

#[derive(Debug, Clone)]
struct PlanVenue {
    name: String,
    payer: String,
    full_name: Option<String>,
    municipality: Option<String>,
    fee: Option<Cents>,
    time: Option<TimeOfDay>,
    note: Option<String>,
    line: u64,
    settlement: Settlement,
}

#[derive(Debug, Clone)]
struct PlanService {
    line: u64,
    number: i64,
    date: Date,
    time: Option<TimeOfDay>,
    venue: String,
    payer: String,
    fee: Cents,
    requested: bool,
    requested_on: Option<Date>,
    request_group: Option<String>,
    paid: bool,
    paid_on: Option<Date>,
    method: PaymentMethod,
    reference: Option<String>,
    payment_group: Option<String>,
    note: Option<String>,
    settlement: Settlement,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum PaymentKey {
    Group(String),
    Auto(String, Option<Date>, PaymentMethod, String, Settlement),
}

/// (payer, month `YYYY-MM`, requested on, request group) – one imported request each.
type RequestKey = (String, String, Option<Date>, String);

#[derive(Debug, Default)]
struct Plan {
    payers: IndexMap<String, PlanPayer>,
    venues: IndexMap<String, PlanVenue>,
    services: Vec<PlanService>,
    requests: IndexMap<RequestKey, Vec<usize>>,
    payments: IndexMap<PaymentKey, Vec<usize>>,
}

type Row = BTreeMap<&'static str, String>;

// ---------------------------------------------------------------- reading

fn norm_header(text: &str) -> String {
    text.trim().to_lowercase().replace([' ', '-'], "_")
}

#[allow(clippy::too_many_lines)] // linear port of `_read_table` (header, then rows), kept in the Python order
fn read_table(path: &Path, spec: Spec, required: &[&str], report: &mut ImportReport) -> Vec<(u64, Row)> {
    let label = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => {
            report.error(&label, None, None, format!("Datei kann nicht gelesen werden: {e}"));
            return Vec::new();
        }
    };
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
    let Ok(text) = std::str::from_utf8(bytes) else {
        report.error(
            &label,
            None,
            None,
            "Datei ist nicht UTF-8-kodiert. Bitte als „Unicode (UTF-8)“ speichern.",
        );
        return Vec::new();
    };
    let Some(first) = text.lines().find(|l| !l.trim().is_empty()) else {
        report.error(&label, None, None, "Datei ist leer.");
        return Vec::new();
    };
    let delimiter = if first.contains(';') {
        b';'
    } else if first.contains(',') {
        b','
    } else if first.contains('\t') {
        b'\t'
    } else {
        b';'
    };
    let alias = |key: &str| {
        spec.iter()
            .find(|(_, names)| names.contains(&key))
            .map(|(canon, _)| *canon)
    };
    let mut reader = csv::ReaderBuilder::new()
        .delimiter(delimiter)
        .has_headers(false)
        .flexible(true)
        .from_reader(text.as_bytes());
    let mut header: Option<Vec<Option<&'static str>>> = None;
    let mut rows = Vec::new();
    for record in reader.records() {
        let record = match record {
            Ok(r) => r,
            Err(e) => {
                let line = e.position().map(csv::Position::line);
                report.error(&label, line, None, format!("Zeile kann nicht gelesen werden: {e}"));
                continue;
            }
        };
        let line = record.position().map_or(0, csv::Position::line);
        if !record.iter().any(|c| !c.trim().is_empty()) {
            continue;
        }
        let Some(head) = &header else {
            let mut cols = Vec::new();
            let mut seen: BTreeSet<&str> = BTreeSet::new();
            for cell in &record {
                let key = norm_header(cell);
                match alias(&key) {
                    _ if key.is_empty() => cols.push(None),
                    None => {
                        let allowed: Vec<&str> = spec.iter().map(|(c, _)| *c).collect();
                        report.error(
                            &label,
                            Some(line),
                            Some(cell.trim()),
                            format!(
                                "Unbekannte Spalte. Erlaubt sind: {} (oder die deutschen Namen laut Anleitung).",
                                allowed.join(", ")
                            ),
                        );
                        cols.push(None);
                    }
                    Some(canon) if seen.contains(canon) => {
                        report.error(&label, Some(line), Some(cell.trim()), "Spalte ist doppelt vorhanden.");
                        cols.push(None);
                    }
                    Some(canon) => {
                        seen.insert(canon);
                        cols.push(Some(canon));
                    }
                }
            }
            let mut missing: Vec<&&str> = required.iter().filter(|r| !seen.contains(**r)).collect();
            missing.sort();
            for m in missing {
                report.error(&label, Some(line), Some(m), "Pflichtspalte fehlt.");
            }
            header = Some(cols);
            continue;
        };
        if record.len() > head.len() && record.iter().skip(head.len()).any(|c| !c.trim().is_empty()) {
            report.error(
                &label,
                Some(line),
                None,
                "Mehr Werte als Spalten – fehlen Anführungszeichen um eine Notiz?",
            );
            continue;
        }
        let row: Row = head
            .iter()
            .enumerate()
            .filter_map(|(i, canon)| canon.map(|c| (c, record.get(i).map_or("", str::trim).to_owned())))
            .collect();
        rows.push((line, row));
    }
    if header.is_none() {
        report.error(&label, None, None, "Datei enthält keine Kopfzeile.");
    }
    rows
}

fn get<'a>(row: &'a Row, col: &str) -> &'a str {
    row.get(col).map_or("", String::as_str)
}

fn opt(row: &Row, col: &str) -> Option<String> {
    Some(get(row, col).to_owned()).filter(|s| !s.is_empty())
}

fn parse<T>(
    row: &Row,
    col: &'static str,
    f: impl Fn(&str) -> Result<T, InputError>,
    file: &str,
    line: u64,
    report: &mut ImportReport,
) -> Option<T> {
    let value = get(row, col);
    if value.is_empty() {
        return None;
    }
    match f(value) {
        Ok(v) => Some(v),
        Err(e) => {
            report.error(file, Some(line), Some(col), e.0);
            None
        }
    }
}

fn ranges(numbers: &[(i64, i64)]) -> String {
    numbers
        .iter()
        .map(|(a, b)| if a == b { a.to_string() } else { format!("{a}–{b}") })
        .collect::<Vec<_>>()
        .join(", ")
}

// ---------------------------------------------------------------- planning

struct ExistingVenue {
    payer_short: String,
    fee: Option<Cents>,
    settlement: Settlement,
}

struct Planner<'a> {
    plan: Plan,
    report: &'a mut ImportReport,
    existing_payers: BTreeMap<String, (String, Option<Cents>)>,
    existing_venues: BTreeMap<String, ExistingVenue>,
}

impl Planner<'_> {
    fn plan_payer(&mut self, short: &str, file: &str, line: u64, name: Option<&str>, parent: Option<&str>) {
        if let Some((existing_name, _)) = self.existing_payers.get(short) {
            if let Some(name) = name
                && name != existing_name
            {
                self.report.warn(
                    file,
                    Some(line),
                    Some("payer_name"),
                    format!("Zahler „{short}“ existiert bereits als „{existing_name}“ – Name bleibt unverändert."),
                );
            }
            return;
        }
        let p = self.plan.payers.entry(short.to_owned()).or_insert_with(|| PlanPayer {
            short: short.to_owned(),
            name: None,
            parent: None,
        });
        let mut problems = Vec::new();
        if let Some(name) = name {
            if let Some(old) = p.name.as_ref().filter(|old| *old != name) {
                problems.push((
                    "payer_name",
                    format!("Widersprüchliche Namen für Zahler „{short}“: „{old}“ / „{name}“."),
                ));
            }
            p.name = Some(name.to_owned());
        }
        if let Some(parent) = parent {
            if let Some(old) = p.parent.as_ref().filter(|old| *old != parent) {
                problems.push((
                    "parent_payer",
                    format!("Widersprüchliche Pfarre für Zahler „{short}“: „{old}“ / „{parent}“."),
                ));
            }
            p.parent = Some(parent.to_owned());
        }
        for (col, msg) in problems {
            self.report.error(file, Some(line), Some(col), msg);
        }
    }

    fn venues(&mut self, rows: &[(u64, Row)], vfile: &str) {
        for (line, row) in rows {
            let line = *line;
            let name = get(row, "venue");
            if name.is_empty() {
                self.report
                    .error(vfile, Some(line), Some("venue"), "Name des Orts fehlt.");
                continue;
            }
            if let Some(first) = self.plan.venues.get(name) {
                let msg = format!("Ort „{name}“ ist doppelt angegeben (zuerst in Zeile {}).", first.line);
                self.report.error(vfile, Some(line), Some("venue"), msg);
                continue;
            }
            if self.existing_venues.contains_key(name) {
                self.report.infos.push(format!(
                    "Ort „{name}“ ist bereits vorhanden – Angaben aus {vfile} werden für ihn nicht übernommen."
                ));
                continue;
            }
            let fee = parse(row, "fee", parse_amount_cents, vfile, line, self.report);
            let time = parse(row, "time", parse_time, vfile, line, self.report);
            let payer = opt(row, "payer").unwrap_or_else(|| name.to_owned());
            let mut parent = opt(row, "parent_payer");
            if parent.as_deref() == Some(payer.as_str()) {
                self.report.error(
                    vfile,
                    Some(line),
                    Some("parent_payer"),
                    "Ein Zahler kann nicht seine eigene Pfarre sein.",
                );
                parent = None;
            }
            self.plan_payer(
                &payer,
                vfile,
                line,
                opt(row, "payer_name").as_deref(),
                parent.as_deref(),
            );
            if let Some(parent) = &parent {
                self.plan_payer(parent, vfile, line, None, None);
            }
            let settlement =
                parse(row, "settlement", parse_settlement, vfile, line, self.report).unwrap_or(Settlement::Form);
            self.plan.venues.insert(
                name.to_owned(),
                PlanVenue {
                    name: name.to_owned(),
                    payer,
                    full_name: opt(row, "full_name"),
                    municipality: opt(row, "municipality"),
                    fee,
                    time,
                    note: opt(row, "note"),
                    line,
                    settlement,
                },
            );
        }
    }
}

struct ServiceContext {
    existing_numbers: BTreeSet<i64>,
    existing_keys: BTreeSet<(Date, String, Option<TimeOfDay>)>,
    global_fee: Cents,
    today: Date,
    auto_venues: bool,
}

#[allow(clippy::too_many_lines)] // one pass over the rows, kept in the order of the Python version
fn plan_services(p: &mut Planner<'_>, rows: &[(u64, Row)], sfile: &str, ctx: &ServiceContext) {
    let mut seen_numbers: IndexMap<i64, u64> = IndexMap::new();
    let mut seen_keys: BTreeMap<(Date, String, Option<TimeOfDay>), u64> = BTreeMap::new();
    let mut unknown_venues: IndexMap<String, Vec<u64>> = IndexMap::new();
    let mut unknown_payers: IndexMap<String, Vec<u64>> = IndexMap::new();
    for (line, row) in rows {
        let line = *line;
        let errors_before = p.report.errors.len();

        let mut number = None;
        let nr_text = get(row, "nr");
        if nr_text.is_empty() {
            p.report.error(sfile, Some(line), Some("nr"), "Nummer fehlt.");
        } else {
            match nr_text.parse::<i64>() {
                Ok(n) if n > 0 => number = Some(n),
                _ => p.report.error(
                    sfile,
                    Some(line),
                    Some("nr"),
                    format!("„{nr_text}“ ist keine gültige Nummer (ganze Zahl größer 0)."),
                ),
            }
        }
        if let Some(n) = number {
            if let Some(first) = seen_numbers.get(&n) {
                p.report.error(
                    sfile,
                    Some(line),
                    Some("nr"),
                    format!("Nr. {n} kommt doppelt vor (auch in Zeile {first})."),
                );
            } else if ctx.existing_numbers.contains(&n) {
                p.report.error(
                    sfile,
                    Some(line),
                    Some("nr"),
                    format!("Nr. {n} existiert bereits im Datenbestand."),
                );
            } else {
                seen_numbers.insert(n, line);
            }
        }
        if get(row, "date").is_empty() {
            p.report.error(sfile, Some(line), Some("date"), "Datum fehlt.");
        }
        let date = parse(row, "date", parse_date, sfile, line, p.report);
        let time = parse(row, "time", parse_time, sfile, line, p.report);

        let venue = get(row, "venue").to_owned();
        if venue.is_empty() {
            p.report.error(sfile, Some(line), Some("venue"), "Ort fehlt.");
        } else if !p.existing_venues.contains_key(&venue) && !p.plan.venues.contains_key(&venue) {
            if ctx.auto_venues {
                p.plan.venues.insert(
                    venue.clone(),
                    PlanVenue {
                        name: venue.clone(),
                        payer: venue.clone(),
                        full_name: None,
                        municipality: None,
                        fee: None,
                        time: None,
                        note: None,
                        line,
                        settlement: Settlement::Form,
                    },
                );
                p.plan_payer(&venue, sfile, line, None, None);
                p.report
                    .infos
                    .push(format!("Ort „{venue}“ wird neu angelegt (Zahler „{venue}“)."));
            } else {
                unknown_venues.entry(venue.clone()).or_default().push(line);
            }
        }
        let payer_override = opt(row, "payer");
        if let Some(po) = &payer_override
            && !p.existing_payers.contains_key(po)
            && !p.plan.payers.contains_key(po)
        {
            if ctx.auto_venues {
                p.plan_payer(po, sfile, line, None, None);
                p.report.warn(
                    sfile,
                    Some(line),
                    Some("payer"),
                    format!("Zahler „{po}“ wird neu angelegt."),
                );
            } else {
                unknown_payers.entry(po.clone()).or_default().push(line);
            }
        }
        let fee = parse(row, "fee", parse_amount_cents, sfile, line, p.report);
        let settlement = parse(row, "settlement", parse_settlement, sfile, line, p.report);
        let (mut requested, mut requested_on) =
            parse(row, "requested", parse_flag_or_date, sfile, line, p.report).unwrap_or((false, None));
        let (mut paid, mut paid_on) =
            parse(row, "paid_on", parse_flag_or_date, sfile, line, p.report).unwrap_or((false, None));
        let method_text = get(row, "payment_method");
        let mut method = PaymentMethod::Unknown;
        if !method_text.is_empty() {
            match parse_method(method_text) {
                Some(m) => method = m,
                None => p.report.error(
                    sfile,
                    Some(line),
                    Some("payment_method"),
                    format!("Unbekannte Zahlungsart „{method_text}“ (erlaubt: bank, überweisung, bar)."),
                ),
            }
        }
        let unresolved = unknown_venues.contains_key(&venue)
            || payer_override
                .as_ref()
                .is_some_and(|po| unknown_payers.contains_key(po));
        let (Some(number), Some(date)) = (number, date) else {
            continue;
        };
        if p.report.errors.len() > errors_before || unresolved {
            continue;
        }

        let (venue_payer, venue_fee, venue_settlement) = match p.existing_venues.get(&venue) {
            Some(v) => (v.payer_short.clone(), v.fee, v.settlement),
            None => match p.plan.venues.get(&venue) {
                Some(v) => (v.payer.clone(), v.fee, v.settlement),
                None => continue,
            },
        };
        let payer = payer_override.clone().unwrap_or(venue_payer);
        let fee = fee.unwrap_or_else(|| {
            let payer_fee = p.existing_payers.get(&payer).and_then(|(_, f)| *f);
            venue_fee.or(payer_fee).unwrap_or(ctx.global_fee)
        });
        let mut reference = opt(row, "payment_ref");
        let mut payment_group = opt(row, "payment_group");
        let mut request_group = opt(row, "request_group");
        let settlement = settlement.unwrap_or(venue_settlement);
        if settlement == Settlement::Cash && (requested || request_group.is_some()) {
            p.report.warn(
                sfile,
                Some(line),
                Some("requested"),
                "Bar ohne Formular – Angabe „angefordert“ wird ignoriert.",
            );
            (requested, requested_on, request_group) = (false, None, None);
        }
        if fee == Cents::ZERO {
            if requested
                || paid
                || !method_text.is_empty()
                || reference.is_some()
                || payment_group.is_some()
                || request_group.is_some()
            {
                p.report.warn(
                    sfile,
                    Some(line),
                    Some("fee"),
                    "Betrag 0 € – Angaben zu Anforderung/Zahlung werden ignoriert (gilt als erledigt).",
                );
            }
            (requested, requested_on, paid, paid_on) = (false, None, false, None);
            (method, reference, payment_group, request_group) = (PaymentMethod::Unknown, None, None, None);
        }
        if !paid && (!method_text.is_empty() || reference.is_some() || payment_group.is_some()) {
            p.report.warn(
                sfile,
                Some(line),
                Some("paid_on"),
                "Nicht als bezahlt markiert – Zahlungsangaben werden ignoriert.",
            );
            (method, reference, payment_group) = (PaymentMethod::Unknown, None, None);
        }
        if !requested && request_group.is_some() {
            p.report.warn(
                sfile,
                Some(line),
                Some("request_group"),
                "Nicht als angefordert markiert – Anforderungsgruppe wird ignoriert.",
            );
            request_group = None;
        }
        if requested_on.is_some_and(|r| r < date) {
            p.report.warn(
                sfile,
                Some(line),
                Some("requested"),
                "Anforderungsdatum liegt vor dem Dienstdatum.",
            );
        }
        if paid_on.is_some_and(|d| d < date) {
            p.report.warn(
                sfile,
                Some(line),
                Some("paid_on"),
                "Zahlungsdatum liegt vor dem Dienstdatum.",
            );
        }
        if let (Some(pd), Some(rd)) = (paid_on, requested_on)
            && pd < rd
        {
            p.report.warn(
                sfile,
                Some(line),
                Some("paid_on"),
                "Zahlungsdatum liegt vor dem Anforderungsdatum.",
            );
        }
        if date > ctx.today {
            p.report
                .warn(sfile, Some(line), Some("date"), "Datum liegt in der Zukunft.");
        }
        let key = (date, venue.clone(), time);
        if let Some(first) = seen_keys.get(&key) {
            p.report.warn(
                sfile,
                Some(line),
                None,
                format!("Möglicherweise doppelt: gleicher Tag, Ort und Beginn wie Zeile {first}."),
            );
        } else if ctx.existing_keys.contains(&key) {
            p.report.warn(
                sfile,
                Some(line),
                None,
                "Möglicherweise doppelt: gleicher Tag, Ort und Beginn existiert bereits im Datenbestand.",
            );
        }
        seen_keys.entry(key).or_insert(line);
        p.plan.services.push(PlanService {
            line,
            number,
            date,
            time,
            venue,
            payer,
            fee,
            requested,
            requested_on,
            request_group,
            paid,
            paid_on,
            method,
            reference,
            payment_group,
            note: opt(row, "note"),
            settlement,
        });
    }
    for (name, lines) in &unknown_venues {
        let lines: Vec<String> = lines.iter().map(ToString::to_string).collect();
        p.report.error(sfile, None, Some("venue"), format!(
            "Unbekannter Ort „{name}“ (Zeilen {}). Bitte in venues.csv ergänzen oder mit --auto-venues automatisch anlegen.",
            lines.join(", ")
        ));
    }
    for (name, lines) in &unknown_payers {
        let lines: Vec<String> = lines.iter().map(ToString::to_string).collect();
        p.report.error(sfile, None, Some("payer"), format!(
            "Unbekannter Zahler „{name}“ (Zeilen {}). Bitte in venues.csv ergänzen oder mit --auto-venues automatisch anlegen.",
            lines.join(", ")
        ));
    }
    if !p.plan.services.is_empty() {
        let numbers: BTreeSet<i64> = ctx
            .existing_numbers
            .iter()
            .copied()
            .chain(seen_numbers.keys().copied())
            .collect();
        let (mut gaps, mut expected) = (Vec::new(), 1);
        for n in numbers {
            if n > expected {
                gaps.push((expected, n - 1));
            }
            expected = n + 1;
        }
        if !gaps.is_empty() {
            p.report
                .infos
                .push(format!("Lücken in der Nummerierung (nur zur Info): {}", ranges(&gaps)));
        }
    }
}

fn plan_requests_and_payments(p: &mut Planner<'_>, sfile: &str) {
    for (i, s) in p.plan.services.iter().enumerate() {
        if s.requested {
            let period = format!("{:04}-{:02}", s.date.year(), s.date.month());
            p.plan
                .requests
                .entry((
                    s.payer.clone(),
                    period,
                    s.requested_on,
                    s.request_group.clone().unwrap_or_default(),
                ))
                .or_default()
                .push(i);
        }
    }
    for (i, s) in p.plan.services.iter().enumerate() {
        if s.paid {
            // Cash without the form is never merged with form services – otherwise it would count towards the limit.
            let key = match &s.payment_group {
                Some(g) => PaymentKey::Group(g.clone()),
                None => PaymentKey::Auto(
                    s.payer.clone(),
                    s.paid_on,
                    s.method,
                    s.reference.clone().unwrap_or_default(),
                    s.settlement,
                ),
            };
            p.plan.payments.entry(key).or_default().push(i);
        }
    }
    let mut problems = Vec::new();
    for (key, group) in &p.plan.payments {
        let PaymentKey::Group(name) = key else { continue };
        let services: Vec<&PlanService> = group.iter().map(|i| &p.plan.services[*i]).collect();
        let lines: Vec<String> = services.iter().map(|s| s.line.to_string()).collect();
        let lines = lines.join(", ");
        if services.iter().map(|s| s.paid_on).collect::<BTreeSet<_>>().len() > 1 {
            problems.push((
                "paid_on",
                format!("Zahlung „{name}“: unterschiedliche Zahlungsdaten (Zeilen {lines})."),
            ));
        }
        if services
            .iter()
            .filter(|s| s.method != PaymentMethod::Unknown)
            .map(|s| s.method)
            .collect::<BTreeSet<_>>()
            .len()
            > 1
        {
            problems.push((
                "payment_method",
                format!("Zahlung „{name}“: unterschiedliche Zahlungsarten (Zeilen {lines})."),
            ));
        }
        if services
            .iter()
            .filter_map(|s| s.reference.as_ref())
            .collect::<BTreeSet<_>>()
            .len()
            > 1
        {
            problems.push((
                "payment_ref",
                format!("Zahlung „{name}“: unterschiedliche Referenzen (Zeilen {lines})."),
            ));
        }
    }
    for (col, msg) in problems {
        p.report.error(sfile, None, Some(col), msg);
    }
}

// ---------------------------------------------------------------- applying

#[allow(clippy::too_many_lines)] // linear port of `_apply`: payers, venues, services, requests, payments
fn apply(conn: &Connection, plan: &Plan, report: &mut ImportReport) -> crate::domain::Result<()> {
    let mut payer_ids: BTreeMap<String, String> = BTreeMap::new();
    for row in conn
        .prepare("SELECT id, short_name FROM payer WHERE deleted_at IS NULL")?
        .query_map([], |r| Ok((r.get(1)?, r.get(0)?)))?
    {
        let (short, id) = row?;
        payer_ids.insert(short, id);
    }
    for p in plan.payers.values() {
        let id = repo::insert(
            conn,
            "payer",
            values![
                ("short_name", p.short.clone()),
                ("name", p.name.clone().unwrap_or_else(|| p.short.clone()))
            ],
        )?;
        payer_ids.insert(p.short.clone(), id.unwrap_or_default());
    }
    for p in plan.payers.values() {
        if let Some(parent) = &p.parent {
            let id = payer_ids.get(&p.short).cloned().unwrap_or_default();
            repo::update(
                conn,
                "payer",
                &id,
                values![("parent_id", payer_ids.get(parent).cloned())],
            )?;
        }
    }
    let mut venue_ids: BTreeMap<String, String> = BTreeMap::new();
    for row in conn
        .prepare("SELECT id, name FROM venue WHERE deleted_at IS NULL")?
        .query_map([], |r| Ok((r.get(1)?, r.get(0)?)))?
    {
        let (name, id) = row?;
        venue_ids.insert(name, id);
    }
    for v in plan.venues.values() {
        let id = repo::insert(
            conn,
            "venue",
            values![
                ("name", v.name.clone()),
                ("full_name", v.full_name.clone()),
                ("municipality", v.municipality.clone()),
                ("default_payer_id", payer_ids.get(&v.payer).cloned()),
                ("default_fee_cents", v.fee),
                ("default_time", v.time),
                ("note", v.note.clone()),
                ("default_settlement", v.settlement),
            ],
        )?;
        venue_ids.insert(v.name.clone(), id.unwrap_or_default());
    }
    let mut service_ids: BTreeMap<i64, String> = BTreeMap::new();
    let mut ordered: Vec<&PlanService> = plan.services.iter().collect();
    ordered.sort_by_key(|s| s.number);
    for s in ordered {
        let id = repo::insert(
            conn,
            "service",
            values![
                ("number", s.number),
                ("date", s.date),
                ("start_time", s.time),
                ("venue_id", venue_ids.get(&s.venue).cloned()),
                ("payer_id", payer_ids.get(&s.payer).cloned()),
                ("fee_cents", s.fee),
                ("note", s.note.clone()),
                ("settlement", s.settlement),
            ],
        )?;
        service_ids.insert(s.number, id.unwrap_or_default());
    }
    let min_number = |group: &Vec<usize>| group.iter().map(|i| plan.services[*i].number).min().unwrap_or(0);
    let mut requests: Vec<(&RequestKey, &Vec<usize>)> = plan.requests.iter().collect();
    requests.sort_by_key(|(_, g)| min_number(g));
    for ((payer, period, submitted_on, _), group) in requests {
        let id = repo::insert(
            conn,
            "pay_request",
            values![
                ("number", repo::next_number(conn, "pay_request")?),
                ("payer_id", payer_ids.get(payer).cloned()),
                ("period", period.clone()),
                ("status", RequestStatus::Submitted),
                ("submitted_on", *submitted_on),
                ("origin", RequestOrigin::Imported),
            ],
        )?
        .unwrap_or_default();
        for i in group {
            let s = &plan.services[*i];
            repo::insert(
                conn,
                "request_item",
                values![
                    ("request_id", id.clone()),
                    ("service_id", service_ids.get(&s.number).cloned()),
                    ("amount_cents", s.fee)
                ],
            )?;
        }
    }
    let mut payments: Vec<&Vec<usize>> = plan.payments.values().collect();
    payments.sort_by_key(|g| min_number(g));
    for group in payments {
        let services: Vec<&PlanService> = group.iter().map(|i| &plan.services[*i]).collect();
        let payers: BTreeSet<&String> = services.iter().map(|s| &s.payer).collect();
        let id = repo::insert(
            conn,
            "payment",
            values![
                ("received_on", services[0].paid_on),
                ("amount_cents", Cents(services.iter().map(|s| s.fee.0).sum())),
                (
                    "method",
                    services
                        .iter()
                        .map(|s| s.method)
                        .find(|m| *m != PaymentMethod::Unknown)
                        .unwrap_or(PaymentMethod::Unknown)
                ),
                (
                    "payer_id",
                    if payers.len() == 1 {
                        payers.first().and_then(|p| payer_ids.get(*p).cloned())
                    } else {
                        None
                    }
                ),
                ("reference", services.iter().find_map(|s| s.reference.clone())),
                ("origin", PaymentOrigin::Imported),
            ],
        )?
        .unwrap_or_default();
        for s in &services {
            let sid = service_ids.get(&s.number).cloned().unwrap_or_default();
            repo::update(conn, "service", &sid, values![("payment_id", id.clone())])?;
        }
    }
    report.payers_created = plan.payers.len();
    report.venues_created = plan.venues.len();
    report.services = plan.services.len();
    report.requests = plan.requests.len();
    report.payments = plan.payments.len();
    Ok(())
}

fn post_checks(conn: &Connection, plan: &Plan, sfile: &str, report: &mut ImportReport) -> crate::domain::Result<()> {
    let dates: BTreeSet<Date> = plan.services.iter().map(|s| s.date).collect();
    for (date, payer_id, _) in rules::day_totals_over_limit(conn)? {
        if dates.contains(&date)
            && let Some(advice) = rules::day_limit_advice(conn, date, None, None, payer_id.as_deref())?
        {
            report.warn(sfile, None, None, format!("Tageslimit – {}", advice.text()));
        }
    }
    let year_limit = settings::get_cents(conn, "limit_year_cents")?;
    let years: BTreeSet<String> = dates.iter().map(|d| format!("{:04}", d.year())).collect();
    for u in rules::year_limit_usage(conn)? {
        if years.contains(&u.year) && u.by_service_date > year_limit {
            let who = u.payer.as_ref().map(|p| format!(" ({p})")).unwrap_or_default();
            report.warn(
                sfile,
                None,
                None,
                format!(
                    "{}{who}: Summe {} überschreitet die Jahresgrenze von {year_limit}.",
                    u.year, u.by_service_date
                ),
            );
        }
    }
    Ok(())
}

/// Validate and import. With `dry_run` (or on any error) the database is left unchanged. Runs inside the
/// caller's transaction (as a savepoint).
pub fn import_csv(
    conn: &Connection,
    services_path: &Path,
    venues_path: Option<&Path>,
    auto_venues: bool,
    dry_run: bool,
    today: Date,
) -> crate::domain::Result<ImportReport> {
    let mut report = ImportReport {
        dry_run,
        ..ImportReport::default()
    };
    let venue_rows = venues_path
        .map(|p| read_table(p, VENUE_SPEC, &["venue"], &mut report))
        .unwrap_or_default();
    let service_rows = read_table(services_path, SERVICE_SPEC, &["nr", "date", "venue"], &mut report);
    if !report.ok() {
        return Ok(report);
    }
    let name = |p: &Path| {
        p.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    let sfile = name(services_path);
    let vfile = venues_path.map_or_else(|| "venues.csv".to_owned(), name);

    let mut existing_payers = BTreeMap::new();
    for row in conn
        .prepare("SELECT short_name, name, default_fee_cents FROM payer WHERE deleted_at IS NULL")?
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                (r.get::<_, String>(1)?, r.get::<_, Option<Cents>>(2)?),
            ))
        })?
    {
        let (short, data) = row?;
        existing_payers.insert(short, data);
    }
    let mut existing_venues = BTreeMap::new();
    for row in conn
        .prepare(
            "SELECT v.name, p.short_name, v.default_fee_cents, v.default_settlement FROM venue v \
             JOIN payer p ON p.id = v.default_payer_id WHERE v.deleted_at IS NULL",
        )?
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                ExistingVenue {
                    payer_short: r.get(1)?,
                    fee: r.get(2)?,
                    settlement: r.get(3)?,
                },
            ))
        })?
    {
        let (name, v) = row?;
        existing_venues.insert(name, v);
    }
    let existing_numbers: BTreeSet<i64> = conn
        .prepare("SELECT number FROM service")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let existing_keys: BTreeSet<(Date, String, Option<TimeOfDay>)> = conn
        .prepare("SELECT s.date, v.name, s.start_time FROM service s JOIN venue v ON v.id = s.venue_id WHERE s.deleted_at IS NULL")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let ctx = ServiceContext {
        existing_numbers,
        existing_keys,
        global_fee: settings::get_cents(conn, "default_fee_cents")?,
        today,
        auto_venues,
    };
    let mut planner = Planner {
        plan: Plan::default(),
        report: &mut report,
        existing_payers,
        existing_venues,
    };
    planner.venues(&venue_rows, &vfile);
    plan_services(&mut planner, &service_rows, &sfile, &ctx);
    plan_requests_and_payments(&mut planner, &sfile);
    let plan = planner.plan;
    if !report.ok() {
        return Ok(report);
    }

    conn.execute_batch("SAVEPOINT csv_import")?;
    let applied = apply(conn, &plan, &mut report).and_then(|()| post_checks(conn, &plan, &sfile, &mut report));
    if let Err(e) = applied {
        conn.execute_batch("ROLLBACK TO csv_import; RELEASE csv_import")?;
        report.error(&sfile, None, None, format!("Datenbankfehler: {e}"));
        return Ok(report);
    }
    if dry_run {
        conn.execute_batch("ROLLBACK TO csv_import")?;
    }
    conn.execute_batch("RELEASE csv_import")?;
    Ok(report)
}
