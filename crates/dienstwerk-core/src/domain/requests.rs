//! Payment requests: grouping services into forms, numbering, file names, generating the files, lifecycle
//! (port of `domain/requests.py`).
//!
//! Three official forms: monthly (one per payer × month), quarterly (one per payer × quarter, up to 8 days,
//! more → "Teil 1", "Teil 2" …) and two-day (1–2 services, paired chronologically per payer and month, with a
//! running number per payer and year). Which form is allowed at all is decided in [`form_rules`].

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, params};

use super::form_rules::{self, Choice, Exceptions, Mode};
use super::rules::{self, DayLimitAdvice};
use super::{Result, filenames, invalid, quarters, repo, settings};
use crate::forms::{self, FormData, FormTemplate};
use crate::fsutil::atomic_write;
use crate::model::ServiceView;
use crate::profile::Profile;
use crate::types::{Cents, Date, FormType, PaymentMethod, RequestOrigin, RequestStatus, ServiceStatus, Settlement};
use crate::values;

pub const QUARTER_ROWS: usize = 8;
pub const TWODAY_ROWS: usize = 2;

pub fn mode_label(mode: Mode) -> &'static str {
    match mode {
        Mode::Auto => "automatisch",
        Mode::Fixed(t) => form_rules::form_label(t),
    }
}

/// `2T07` (`2T` while the number isn't known yet).
pub fn seq_label(seq: Option<i64>) -> String {
    seq.map_or_else(|| "2T".to_owned(), |s| format!("2T{s:02}"))
}

/// `07/2026`, `Q1/2026` (+ ` – Teil 1/2`), `06/2026 – 2T07`.
pub fn period_label(
    form_type: FormType,
    period: &str,
    part: Option<i64>,
    parts: Option<i64>,
    seq: Option<i64>,
) -> String {
    let (year, month) = (period.get(..4).unwrap_or(""), period.get(5..7).unwrap_or(""));
    match form_type {
        FormType::TwoDay => match seq {
            Some(_) => format!("{month}/{year} – {}", seq_label(seq)),
            None => format!("{month}/{year}"),
        },
        FormType::Quarter => {
            let q = (month.parse::<u8>().unwrap_or(1).max(1) - 1) / 3 + 1;
            let mut text = quarters::quarter_label(year.parse().unwrap_or(0), q);
            if let (Some(part), Some(parts)) = (part, parts)
                && parts > 1
            {
                text = format!("{text} – Teil {part}/{parts}");
            }
            text
        }
        FormType::Month => format!("{month}/{year}"),
    }
}

/// One form to be filled: a payer, a time frame and its services.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormGroup {
    pub payer_id: String,
    pub payer_short: String,
    pub payer_name: String,
    /// `YYYY-MM` (quarter: its first month).
    pub period: String,
    pub form_type: FormType,
    pub part: Option<i64>,
    pub parts: Option<i64>,
    pub seq: Option<i64>,
    pub services: Vec<ServiceView>,
    /// Day-limit problems (generation is refused while there are any).
    pub problems: Vec<DayLimitAdvice>,
    /// Overlaps accepted in emergency mode.
    pub warnings: Vec<String>,
}

impl FormGroup {
    pub fn year(&self) -> i16 {
        self.period.get(..4).and_then(|y| y.parse().ok()).unwrap_or(0)
    }

    pub fn month(&self) -> u8 {
        self.period.get(5..7).and_then(|m| m.parse().ok()).unwrap_or(1)
    }

    pub fn quarter(&self) -> u8 {
        (self.month().max(1) - 1) / 3 + 1
    }

    pub fn label(&self) -> String {
        if self.form_type == FormType::TwoDay {
            let dates: Vec<String> = self.dates().iter().map(Date::german).collect();
            return format!("{} ({})", dates.join(" + "), seq_label(self.seq));
        }
        period_label(self.form_type, &self.period, self.part, self.parts, self.seq)
    }

    pub fn form_label(&self) -> &'static str {
        form_rules::form_label(self.form_type)
    }

    /// Monthly form: day of month → cents.
    pub fn day_amounts(&self) -> BTreeMap<u8, Cents> {
        let mut days: BTreeMap<u8, Cents> = BTreeMap::new();
        for s in &self.services {
            let day = u8::try_from(s.date.day()).unwrap_or(0);
            let entry = days.entry(day).or_default();
            *entry = Cents(entry.0 + s.fee.0);
        }
        days
    }

    pub fn dates(&self) -> Vec<Date> {
        self.services
            .iter()
            .map(|s| s.date)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    /// Rows, chronological: quarterly form (date, cents per day); two-day form one row per service.
    pub fn entries(&self) -> Vec<(Date, Cents)> {
        if self.form_type == FormType::TwoDay {
            let mut ordered: Vec<&ServiceView> = self.services.iter().collect();
            ordered.sort_by_key(|s| (s.date, s.start_time));
            return ordered.iter().map(|s| (s.date, s.fee)).collect();
        }
        self.dates()
            .into_iter()
            .map(|d| {
                (
                    d,
                    Cents(self.services.iter().filter(|s| s.date == d).map(|s| s.fee.0).sum()),
                )
            })
            .collect()
    }

    pub fn total(&self) -> Cents {
        Cents(self.services.iter().map(|s| s.fee.0).sum())
    }
}

/// Next running number of a payer's two-day forms in a year (voided and deleted ones keep their number).
pub fn next_seq(conn: &Connection, payer_id: &str, year: i16) -> Result<i64> {
    let max: Option<i64> = conn.query_row(
        "SELECT MAX(seq) FROM pay_request WHERE form_type = 'twoday' AND payer_id = ?1 AND substr(period, 1, 4) = ?2",
        params![payer_id, format!("{year:04}")],
        |r| r.get(0),
    )?;
    Ok(max.unwrap_or(0) + 1)
}

/// Services that can be selected for a request.
pub fn selectable(
    conn: &Connection,
    include_requested: bool,
    payer_id: Option<&str>,
    year: Option<i16>,
    quarter: Option<(i16, u8)>,
) -> Result<Vec<ServiceView>> {
    let statuses = if include_requested {
        "'open', 'draft', 'requested'"
    } else {
        "'open'"
    };
    let (start, end) = quarter.and_then(|(y, q)| quarters::quarter_bounds(y, q)).unzip();
    let mut stmt = conn.prepare(&format!(
        "SELECT * FROM v_service WHERE fee_cents > 0 AND settlement = 'form' AND status IN ({statuses}) \
         AND (?1 IS NULL OR payer_id = ?1) AND (?2 IS NULL OR substr(date, 1, 4) = ?2) \
         AND (?3 IS NULL OR date BETWEEN ?3 AND ?4) ORDER BY payer_short, date, start_time, number"
    ))?;
    let rows = stmt
        .query_map(
            params![payer_id, year.map(|y| format!("{y:04}")), start, end],
            ServiceView::from_row,
        )?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// Ids of the requests made in advance: not voided, and their time frame hasn't passed yet.
pub fn ahead(conn: &Connection, today: Date) -> Result<BTreeSet<String>> {
    let mut stmt = conn.prepare(
        "SELECT r.id, r.form_type, r.period, MAX(s.date) FROM pay_request r \
         LEFT JOIN request_item i ON i.request_id = r.id \
         LEFT JOIN service s ON s.id = i.service_id AND s.deleted_at IS NULL \
         WHERE r.deleted_at IS NULL AND r.status != 'void' GROUP BY r.id",
    )?;
    let mut ids = BTreeSet::new();
    for row in stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, FormType>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, Option<Date>>(3)?,
        ))
    })? {
        let (id, form_type, period, last) = row?;
        if form_rules::in_advance(form_type, &period, last.as_slice(), today) {
            ids.insert(id);
        }
    }
    Ok(ids)
}

/// The form each service (by id) goes on – or why it can't be requested (yet).
pub fn plan(
    conn: &Connection,
    rows: &[ServiceView],
    mode: Mode,
    exceptions: Exceptions,
    today: Date,
) -> Result<BTreeMap<String, Choice>> {
    let occ = form_rules::occupancy(conn)?;
    Ok(rows
        .iter()
        .map(|r| {
            (
                r.id.clone(),
                form_rules::choose(&occ, r.date, &r.venue_id, mode, exceptions, today),
            )
        })
        .collect())
}

fn status_text(status: ServiceStatus) -> &'static str {
    match status {
        ServiceStatus::Paid => "bereits bezahlt",
        ServiceStatus::Requested => "bereits angefordert",
        ServiceStatus::Draft => "bereits in einem Formularentwurf",
        ServiceStatus::Open => "offen",
        ServiceStatus::Settled => "erledigt (0 €)",
    }
}

type GroupKey = (String, FormType, String);
type Collected = BTreeMap<GroupKey, (Vec<ServiceView>, Vec<String>)>;

fn chronological(a: &ServiceView, b: &ServiceView) -> std::cmp::Ordering {
    (a.date, a.start_time, a.number).cmp(&(b.date, b.start_time, b.number))
}

/// Load the selected services and check that each may be requested at all.
fn selected_services(conn: &Connection, service_ids: &[String], include_requested: bool) -> Result<Vec<ServiceView>> {
    if service_ids.is_empty() {
        return invalid("Bitte mindestens einen Dienst auswählen.");
    }
    let unique: BTreeSet<&String> = service_ids.iter().collect();
    let mut rows: Vec<ServiceView> = Vec::new();
    for id in &unique {
        let row = conn
            .query_row("SELECT * FROM v_service WHERE id = ?1", [id], ServiceView::from_row)
            .optional()?;
        match row {
            Some(r) => rows.push(r),
            None => return invalid("Mindestens ein ausgewählter Dienst existiert nicht mehr (gelöscht?)."),
        }
    }
    rows.sort_by(chronological);
    for r in &rows {
        if r.fee == Cents::ZERO {
            return invalid(format!(
                "Nr. {} hat den Betrag 0 € und wird nicht angefordert.",
                r.number
            ));
        }
        if r.settlement != Settlement::Form {
            return invalid(format!(
                "Nr. {} wird bar ohne Formular bezahlt und kommt nicht aufs Formular.",
                r.number
            ));
        }
        let allowed = r.status == ServiceStatus::Open
            || (include_requested && matches!(r.status, ServiceStatus::Draft | ServiceStatus::Requested));
        if !allowed {
            let hint = if r.status == ServiceStatus::Paid {
                ""
            } else {
                " (Notfall-Option „auch bereits angeforderte“ verwenden.)"
            };
            return invalid(format!("Nr. {} ist {}.{hint}", r.number, status_text(r.status)));
        }
    }
    Ok(rows)
}

/// One form per payer and time frame; quarterly forms split into parts of 8 days, two-day forms in pairs.
fn split_into_groups(collected: Collected) -> Vec<FormGroup> {
    let mut groups = Vec::new();
    for ((payer_id, form_type, period), (services, warnings)) in collected {
        let Some(first) = services.first() else { continue };
        let group = |services: Vec<ServiceView>, part: Option<i64>, parts: Option<i64>| FormGroup {
            payer_id: payer_id.clone(),
            payer_short: first.payer_short.clone(),
            payer_name: first.payer_name.clone(),
            period: period.clone(),
            form_type,
            part,
            parts,
            seq: None,
            services,
            problems: Vec::new(),
            warnings: warnings.clone(),
        };
        match form_type {
            FormType::Month => groups.push(group(services.clone(), None, None)),
            FormType::TwoDay => {
                let mut ordered = services.clone();
                ordered.sort_by(chronological);
                for chunk in ordered.chunks(TWODAY_ROWS) {
                    groups.push(group(chunk.to_vec(), None, None));
                }
            }
            FormType::Quarter => {
                let dates: Vec<Date> = services
                    .iter()
                    .map(|s| s.date)
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .collect();
                let chunks: Vec<&[Date]> = dates.chunks(QUARTER_ROWS).collect();
                let parts = i64::try_from(chunks.len()).unwrap_or(1);
                for (i, chunk) in chunks.iter().enumerate() {
                    let part_services: Vec<ServiceView> =
                        services.iter().filter(|s| chunk.contains(&s.date)).cloned().collect();
                    let (part, parts) = if parts > 1 {
                        (i64::try_from(i + 1).ok(), Some(parts))
                    } else {
                        (None, None)
                    };
                    groups.push(group(part_services, part, parts));
                }
            }
        }
    }
    groups
}

/// Running numbers for two-day forms, per payer and year, continuing the stored ones.
fn assign_seqs(conn: &Connection, groups: &mut [FormGroup]) -> Result<()> {
    let mut seqs: BTreeMap<(String, i16), i64> = BTreeMap::new();
    for g in groups.iter_mut().filter(|g| g.form_type == FormType::TwoDay) {
        let key = (g.payer_id.clone(), g.year());
        let next = match seqs.get(&key) {
            Some(n) => n + 1,
            None => next_seq(conn, &g.payer_id, g.year())?,
        };
        seqs.insert(key, next);
        g.seq = Some(next);
    }
    Ok(())
}

/// Group the selected services into forms (one per payer and time frame; quarterly forms split into parts,
/// two-day forms in pairs), check the form rules and the daily limit.
pub fn build_groups(
    conn: &Connection,
    service_ids: &[String],
    exceptions: Exceptions,
    mode: Mode,
    today: Date,
) -> Result<Vec<FormGroup>> {
    let rows = selected_services(conn, service_ids, exceptions.emergency)?;
    let choices = plan(conn, &rows, mode, exceptions, today)?;
    let blocked: Vec<String> = rows
        .iter()
        .filter_map(|r| {
            let c = choices.get(&r.id)?;
            c.blocked
                .as_ref()
                .map(|b| format!("Nr. {} ({}): {b}", r.number, r.date.german()))
        })
        .collect();
    if !blocked.is_empty() {
        return invalid(blocked.join(" "));
    }
    let mut collected: Collected = BTreeMap::new();
    for r in &rows {
        let Some(choice) = choices.get(&r.id) else { continue };
        let entry = collected
            .entry((r.payer_id.clone(), choice.form_type, choice.period.clone()))
            .or_default();
        entry.0.push(r.clone());
        if let Some(w) = &choice.warning
            && !entry.1.contains(w)
        {
            entry.1.push(w.clone());
        }
    }
    let mut groups = split_into_groups(collected);
    for g in &mut groups {
        for date in g.dates() {
            if let Some(advice) = rules::day_limit_advice(conn, date, None, None, Some(&g.payer_id))? {
                g.problems.push(advice);
            }
        }
    }
    groups.sort_by_cached_key(|g| {
        (
            g.period.clone(),
            g.form_type,
            g.payer_short.clone(),
            g.part.unwrap_or(0),
            g.dates(),
        )
    });
    assign_seqs(conn, &mut groups)?;
    Ok(groups)
}

/// Personal data that goes into file names.
#[derive(Debug, Clone, Default)]
pub struct NameParts<'a> {
    pub surname: &'a str,
    pub given_name: &'a str,
}

/// Relative path like `requests/2026/Muster_Eidenberg_2026_Jul.xlsx`, unique among existing requests,
/// `reserved` names and files in `data_dir`.
pub fn file_name(
    conn: &Connection,
    person: &NameParts<'_>,
    group: &FormGroup,
    data_dir: &Path,
    reserved: &BTreeSet<String>,
) -> Result<String> {
    let abbr = settings::get_list(conn, "form.month_abbr")?;
    let dates: Vec<String> = group.dates().iter().map(Date::german).collect();
    let month = usize::from(group.month());
    let mut values: BTreeMap<&str, String> = BTreeMap::new();
    values.insert("surname", person.surname.to_owned());
    values.insert("given_name", person.given_name.to_owned());
    values.insert("payer_short", group.payer_short.clone());
    values.insert("year", group.year().to_string());
    values.insert("mon", abbr.get(month.saturating_sub(1)).cloned().unwrap_or_default());
    values.insert("month", format!("{month:02}"));
    values.insert("quarter", format!("Q{}", group.quarter()));
    values.insert(
        "part",
        match (group.part, group.parts) {
            (Some(p), Some(n)) if n > 1 => format!("_Teil{p}"),
            _ => String::new(),
        },
    );
    values.insert("dates", dates.join("+"));
    values.insert("date1", dates.first().cloned().unwrap_or_default());
    values.insert("date2", dates.get(1).cloned().unwrap_or_default());
    values.insert("seq", seq_label(group.seq));
    let pattern = settings::get_str(conn, filenames::setting_key(group.form_type))?;
    let name = filenames::render(group.form_type, &pattern, &values);
    let stem = &name[..name.len() - 5];
    let mut stmt = conn.prepare("SELECT file_name FROM pay_request WHERE file_name IS NOT NULL")?;
    let taken: BTreeSet<String> = stmt.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    let mut candidate = format!("requests/{}/{stem}.xlsx", group.year());
    let mut n = 1;
    while taken.contains(&candidate) || reserved.contains(&candidate) || data_dir.join(&candidate).exists() {
        n += 1;
        candidate = format!("requests/{}/{stem}_{n}.xlsx", group.year());
    }
    Ok(candidate)
}

/// What a request record is created with (besides the group).
#[derive(Debug, Clone)]
pub struct RecordOptions {
    pub status: RequestStatus,
    pub submitted_on: Option<Date>,
    pub origin: RequestOrigin,
    pub file_name: Option<String>,
    pub file_sha256: Option<String>,
    pub template_id: Option<String>,
    pub form_json: Option<String>,
}

/// Store a request and its items; returns (id, number).
pub fn record(conn: &Connection, group: &FormGroup, opts: &RecordOptions) -> Result<(String, i64)> {
    let number = repo::next_number(conn, "pay_request")?;
    let id = repo::insert(
        conn,
        "pay_request",
        values![
            ("number", number),
            ("payer_id", group.payer_id.clone()),
            ("period", group.period.clone()),
            ("status", opts.status),
            ("submitted_on", opts.submitted_on),
            ("origin", opts.origin),
            ("file_name", opts.file_name.clone()),
            ("file_sha256", opts.file_sha256.clone()),
            ("template_id", opts.template_id.clone()),
            ("form_json", opts.form_json.clone()),
            ("form_type", group.form_type),
            ("part", group.part),
            ("parts", group.parts),
            ("seq", group.seq),
        ],
    )?
    .unwrap_or_default();
    for s in &group.services {
        repo::insert(
            conn,
            "request_item",
            values![
                ("request_id", id.clone()),
                ("service_id", s.id.clone()),
                ("amount_cents", s.fee)
            ],
        )?;
    }
    Ok((id, number))
}

/// Record services as requested on paper filled out by hand (no file). Returns the number of requests.
pub fn mark_manual(
    conn: &Connection,
    service_ids: &[String],
    date: Date,
    exceptions: Exceptions,
    mode: Mode,
    today: Date,
) -> Result<usize> {
    let groups = build_groups(conn, service_ids, exceptions, mode, today)?;
    let opts = RecordOptions {
        status: RequestStatus::Submitted,
        submitted_on: Some(date),
        origin: RequestOrigin::Manual,
        file_name: None,
        file_sha256: None,
        template_id: None,
        form_json: None,
    };
    for g in &groups {
        record(conn, g, &opts)?;
    }
    Ok(groups.len())
}

fn load_status(conn: &Connection, request_id: &str) -> Result<RequestStatus> {
    let status: Option<RequestStatus> = conn
        .query_row(
            "SELECT status FROM pay_request WHERE id = ?1 AND deleted_at IS NULL",
            [request_id],
            |r| r.get(0),
        )
        .optional()?;
    status.map_or_else(|| invalid("Diese Anforderung gibt es nicht."), Ok)
}

pub fn submit(conn: &Connection, request_id: &str, date: Date) -> Result<()> {
    if load_status(conn, request_id)? == RequestStatus::Void {
        return invalid("Eine verworfene Anforderung kann nicht eingereicht werden.");
    }
    repo::update(
        conn,
        "pay_request",
        request_id,
        values![("status", RequestStatus::Submitted), ("submitted_on", date)],
    )
}

pub fn unsubmit(conn: &Connection, request_id: &str) -> Result<()> {
    load_status(conn, request_id)?;
    repo::update(
        conn,
        "pay_request",
        request_id,
        values![("status", RequestStatus::Draft), ("submitted_on", None::<String>)],
    )
}

pub fn void(conn: &Connection, request_id: &str) -> Result<()> {
    load_status(conn, request_id)?;
    repo::update(
        conn,
        "pay_request",
        request_id,
        values![("status", RequestStatus::Void)],
    )
}

// ---------------------------------------------------------------- generating the files

/// What the user chooses when generating forms (stored per request as `form_json`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormOptions {
    pub activity: String,
    pub sign_date: Date,
    pub payment_method: PaymentMethod,
}

impl FormOptions {
    /// The JSON stored with a request, exactly as the Python version writes it.
    pub fn to_json(&self) -> String {
        let quoted = |s: &str| serde_json::Value::from(s).to_string();
        format!(
            r#"{{"activity": {}, "sign_date": {}, "payment_method": {}}}"#,
            quoted(&self.activity),
            quoted(&self.sign_date.iso()),
            quoted(self.payment_method.as_str())
        )
    }

    /// The options a request was generated with (missing values: no activity, signed `today`, transfer).
    pub fn from_json(text: Option<&str>, today: Date) -> FormOptions {
        let data: serde_json::Value = text.and_then(|t| serde_json::from_str(t).ok()).unwrap_or_default();
        let text_of = |key: &str| data.get(key).and_then(serde_json::Value::as_str).unwrap_or_default();
        FormOptions {
            activity: text_of("activity").to_owned(),
            sign_date: Date::parse_iso(text_of("sign_date")).unwrap_or(today),
            payment_method: PaymentMethod::parse(text_of("payment_method")).unwrap_or(PaymentMethod::Transfer),
        }
    }
}

/// What goes on the form of a group.
pub fn form_data(conn: &Connection, profile: &Profile, group: &FormGroup, options: &FormOptions) -> Result<FormData> {
    let mut data = FormData {
        name: profile.form_name(),
        svnr: profile.svnr.clone(),
        birth_date: profile.birth_date.clone(),
        address: profile.address.clone(),
        activity: options.activity.clone(),
        payment_method: options.payment_method,
        iban: profile.iban.clone(),
        bic: profile.bic.clone(),
        sign_date: options.sign_date.german(),
        signature: profile.signature(),
        ..FormData::default()
    };
    if group.form_type == FormType::Month {
        let names = settings::get_list(conn, "form.month_names")?;
        data.month_name = names.get(usize::from(group.month()) - 1).cloned().unwrap_or_default();
        data.year = group.year();
        data.day_amounts = group.day_amounts();
    } else {
        data.entries = group.entries().into_iter().map(|(d, c)| (d.german(), c)).collect();
    }
    Ok(data)
}

/// A request just generated.
#[derive(Debug, Clone)]
pub struct Created {
    pub request_id: String,
    pub number: i64,
    pub file_name: String,
    pub group: FormGroup,
}

/// Official templates, each loaded (and verified) once, on demand.
#[derive(Debug)]
struct Templates(BTreeMap<String, FormTemplate>, Vec<PathBuf>);

impl Templates {
    fn new(data_dir: &Path) -> Templates {
        Templates(BTreeMap::new(), forms::template_dirs(data_dir))
    }

    fn get(&mut self, id: &str) -> Result<&FormTemplate> {
        if !self.0.contains_key(id) {
            let template = forms::load_template(id, &self.1)?;
            self.0.insert(id.to_owned(), template);
        }
        self.0
            .get(id)
            .map_or_else(|| invalid(format!("Unbekannte Formularvorlage {id}")), Ok)
    }
}

/// Generate one form per group, write the files and record the requests as drafts. Runs inside the caller's
/// transaction; on any error the files written so far are removed again.
pub fn create_requests(
    conn: &Connection,
    groups: &[FormGroup],
    profile: &Profile,
    options: &FormOptions,
    data_dir: &Path,
) -> Result<Vec<Created>> {
    if groups.iter().any(|g| !g.problems.is_empty()) {
        return invalid("Zuerst das Tageslimit klären (siehe Hinweise).");
    }
    let mut written: Vec<PathBuf> = Vec::new();
    let result = generate_all(conn, groups, profile, options, data_dir, &mut written);
    if result.is_err() {
        for path in &written {
            let _ = std::fs::remove_file(path);
        }
    }
    result
}

fn generate_all(
    conn: &Connection,
    groups: &[FormGroup],
    profile: &Profile,
    options: &FormOptions,
    data_dir: &Path,
    written: &mut Vec<PathBuf>,
) -> Result<Vec<Created>> {
    let person = NameParts {
        surname: &profile.surname,
        given_name: &profile.given_name,
    };
    let mut templates = Templates::new(data_dir);
    let mut reserved: BTreeSet<String> = BTreeSet::new();
    let mut created = Vec::new();
    for g in groups {
        let template = templates.get(forms::template_for(g.form_type))?;
        let rel = file_name(conn, &person, g, data_dir, &reserved)?;
        reserved.insert(rel.clone());
        let content = forms::fill(template, &form_data(conn, profile, g, options)?)?;
        let path = data_dir.join(&rel);
        atomic_write(&path, &content)?;
        written.push(path);
        let (request_id, number) = record(
            conn,
            g,
            &RecordOptions {
                status: RequestStatus::Draft,
                submitted_on: None,
                origin: RequestOrigin::Generated,
                file_name: Some(rel.clone()),
                file_sha256: Some(forms::sha256_hex(&content)),
                template_id: Some(template.id.clone()),
                form_json: Some(options.to_json()),
            },
        )?;
        created.push(Created {
            request_id,
            number,
            file_name: rel,
            group: g.clone(),
        });
    }
    Ok(created)
}

/// The services of a request with their requested amounts – from the `service` table, so a service deleted
/// after it was requested still appears on a regenerated form (as in the Python version). Only the columns
/// the form needs are meaningful; payment and status are placeholders.
fn request_lines(conn: &Connection, request_id: &str) -> Result<Vec<ServiceView>> {
    let mut stmt = conn.prepare(
        "SELECT s.id, s.number, s.date, s.start_time, i.amount_cents AS fee_cents, s.note, s.settlement,
                s.venue_id, v.name AS venue_name, s.payer_id, p.short_name AS payer_short, p.name AS payer_name,
                NULL AS payment_id, NULL AS paid_on, NULL AS payment_method, NULL AS payment_reference,
                r.id AS request_id, r.number AS request_number, r.status AS request_status,
                r.submitted_on AS requested_on, 'requested' AS status, s.created_at, s.updated_at
         FROM request_item i
         JOIN service s ON s.id = i.service_id
         JOIN venue v ON v.id = s.venue_id
         JOIN payer p ON p.id = s.payer_id
         JOIN pay_request r ON r.id = i.request_id
         WHERE i.request_id = ?1
         ORDER BY s.date, s.start_time",
    )?;
    let rows = stmt
        .query_map([request_id], ServiceView::from_row)?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// (Re)create the file of an existing request from its stored amounts, e.g. when a copy got lost. Uses the
/// stored options unless `options` is given; returns the file name.
pub fn regenerate(
    conn: &Connection,
    request_id: &str,
    profile: &Profile,
    data_dir: &Path,
    options: Option<FormOptions>,
    today: Date,
) -> Result<String> {
    let req = conn
        .query_row(
            "SELECT r.payer_id, p.short_name, p.name, r.period, r.form_type, r.part, r.parts, r.seq,
                    r.template_id, r.file_name, r.form_json
             FROM pay_request r JOIN payer p ON p.id = r.payer_id
             WHERE r.id = ?1 AND r.deleted_at IS NULL",
            [request_id],
            |r| {
                let group = FormGroup {
                    payer_id: r.get(0)?,
                    payer_short: r.get(1)?,
                    payer_name: r.get(2)?,
                    period: r.get(3)?,
                    form_type: r.get(4)?,
                    part: r.get(5)?,
                    parts: r.get(6)?,
                    seq: r.get(7)?,
                    services: Vec::new(),
                    problems: Vec::new(),
                    warnings: Vec::new(),
                };
                let stored: (Option<String>, Option<String>, Option<String>) = (r.get(8)?, r.get(9)?, r.get(10)?);
                Ok((group, stored))
            },
        )
        .optional()?;
    let Some((mut group, (template_id, stored_name, form_json))) = req else {
        return invalid("Diese Anforderung gibt es nicht.");
    };
    group.services = request_lines(conn, request_id)?;
    let options = options.unwrap_or_else(|| FormOptions::from_json(form_json.as_deref(), today));
    let template_id = template_id.unwrap_or_else(|| forms::template_for(group.form_type).to_owned());
    let template = forms::load_template(&template_id, &forms::template_dirs(data_dir))?;
    let rel = if let Some(name) = stored_name {
        name
    } else {
        let person = NameParts {
            surname: &profile.surname,
            given_name: &profile.given_name,
        };
        file_name(conn, &person, &group, data_dir, &BTreeSet::new())?
    };
    let content = forms::fill(&template, &form_data(conn, profile, &group, &options)?)?;
    atomic_write(&data_dir.join(&rel), &content)?;
    repo::update(
        conn,
        "pay_request",
        request_id,
        values![
            ("file_name", rel.clone()),
            ("file_sha256", forms::sha256_hex(&content)),
            ("template_id", template.id.clone()),
            ("form_json", options.to_json()),
        ],
    )?;
    Ok(rel)
}
