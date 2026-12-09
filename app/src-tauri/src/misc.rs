//! Overview, settings, sync status and the quarter reminders (port of `web/views_misc.py` and the banners of
//! `base.html`).

// Tauri hands state to commands by value (`State<'_, T>` is a cheap reference wrapper).
#![allow(clippy::needless_pass_by_value)]

use std::collections::BTreeMap;

use dienstwerk_core::db::get_meta;
use dienstwerk_core::domain::{filenames, form_rules, mail, quarters, rules, settings, stats, today};
use dienstwerk_core::input::parse_amount_cents;
use dienstwerk_core::types::{Cents, Date, FormType};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tauri::State;
use ts_rs::TS;

use crate::error::{ApiError, ApiResult, guarded};
use crate::prefs;
use crate::services::{LimitDialog, Note, amount_input, limit_dialog};
use crate::session::AppState;

const MONTHS_SHORT: [&str; 12] = [
    "Jän", "Feb", "Mär", "Apr", "Mai", "Jun", "Jul", "Aug", "Sep", "Okt", "Nov", "Dez",
];

fn percent(part: Cents, whole: Cents) -> u32 {
    if whole.0 <= 0 {
        return 0;
    }
    u32::try_from((part.0 * 100 + whole.0 / 2) / whole.0).unwrap_or(u32::MAX)
}

// ---------------------------------------------------------------- quarter reminders

/// A finished quarter whose services aren't submitted yet.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct QuarterReminder {
    pub key: String,
    pub label: String,
    #[ts(type = "number")]
    pub count: i64,
    pub total: String,
    #[ts(type = "number")]
    pub drafts: i64,
    pub deadline: String,
    pub overdue: bool,
}

/// The running quarter and its reminders (banners, overview countdown).
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct QuarterInfo {
    /// `2026-Q4`.
    pub key: String,
    pub label: String,
    pub days_left: i32,
    pub end: String,
    pub deadline: String,
    #[ts(type = "number")]
    pub current_count: i64,
    pub current_total: String,
    pub reminders: Vec<QuarterReminder>,
}

pub fn quarter_info(conn: &Connection) -> ApiResult<QuarterInfo> {
    let q = quarters::quarter_status(conn, Date::today())?;
    Ok(QuarterInfo {
        key: quarters::quarter_key(q.year, q.quarter),
        label: q.label(),
        days_left: q.days_left,
        end: q.end.german(),
        deadline: q.deadline().map(|d| d.german()).unwrap_or_default(),
        current_count: q.current_count,
        current_total: q.current_total.to_string(),
        reminders: q
            .reminders
            .iter()
            .map(|r| QuarterReminder {
                key: r.key(),
                label: r.label(),
                count: r.count,
                total: r.total.to_string(),
                drafts: r.drafts,
                deadline: r.deadline.german(),
                overdue: r.overdue,
            })
            .collect(),
    })
}

// ---------------------------------------------------------------- overview

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct SumsDto {
    #[ts(type = "number")]
    pub count: i64,
    pub total: String,
    pub open: String,
    pub requested: String,
    pub paid: String,
    #[ts(type = "number")]
    pub unpaid_count: i64,
    pub cash: String,
    /// Not paid yet (open + requested).
    pub outstanding: String,
    /// For charts: the total in cents.
    #[ts(type = "number")]
    pub total_cents: i64,
}

fn sums(s: &stats::Sums) -> SumsDto {
    SumsDto {
        count: s.count,
        total: s.total.to_string(),
        open: s.open.to_string(),
        requested: s.requested.to_string(),
        paid: s.paid.to_string(),
        unpaid_count: s.unpaid_count,
        cash: s.cash.to_string(),
        outstanding: Cents(s.open.0 + s.requested.0).to_string(),
        total_cents: s.total.0,
    }
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct MonthDto {
    pub label: String,
    pub sums: SumsDto,
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct YearDto {
    pub year: String,
    pub sums: SumsDto,
    pub received: String,
    pub limit_percent: u32,
    pub limit_payer: String,
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct NamedSums {
    pub id: String,
    pub name: String,
    pub sums: SumsDto,
    pub extra: String,
    /// Per-payer limit: share of the yearly limit used (selected year).
    pub limit_percent: Option<u32>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct LimitIssue {
    pub text: String,
    pub dialog: LimitDialog,
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct Mismatch {
    pub payment_id: String,
    pub received_on: String,
    pub amount: String,
    pub expected: String,
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct OverlapDto {
    pub text: String,
    pub a_id: String,
    #[ts(type = "number")]
    pub a_number: i64,
    pub b_id: String,
    #[ts(type = "number")]
    pub b_number: i64,
}

/// What of the totals is in advance (amounts empty when there is nothing).
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct AheadDto {
    #[ts(type = "number")]
    pub count: i64,
    pub requested: String,
    pub paid: String,
}

fn ahead(conn: &Connection, year: Option<i16>) -> ApiResult<AheadDto> {
    let a = stats::ahead(conn, year, Date::today())?;
    let amount = |c: Cents| if c.0 > 0 { c.to_string() } else { String::new() };
    Ok(AheadDto {
        count: a.count,
        requested: amount(a.requested),
        paid: amount(a.paid),
    })
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct Overview {
    pub years: Vec<String>,
    /// The year shown (`alle` = all years).
    pub year: String,
    pub quarter: QuarterInfo,
    pub totals: SumsDto,
    pub ahead: AheadDto,
    pub months: Vec<MonthDto>,
    pub per_year: Vec<YearDto>,
    pub per_venue: Vec<NamedSums>,
    pub per_payer: Vec<NamedSums>,
    pub limit_year: String,
    pub limit_per_payer: bool,
    pub limit_issues: Vec<LimitIssue>,
    pub mismatches: Vec<Mismatch>,
    pub overlaps: Vec<OverlapDto>,
    /// Entered in advance, its day has come since the last "Alles geprüft" on this device.
    pub arrived: Vec<ArrivedDto>,
    /// TT.MM.JJJJ: checked until then.
    pub reviewed_until: String,
}

/// Something entered in advance whose day has come.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct ArrivedDto {
    /// `service`, `request`, `payment`.
    pub kind: String,
    pub id: String,
    /// "Do 24.12.2026".
    pub day: String,
    /// ISO (for the running count).
    pub iso: String,
    pub text: String,
}

/// Since when to look for arrived items: the last check on this device – the first time today (nothing older).
fn reviewed_until(key: Option<&str>) -> Date {
    let today = Date::today();
    let Some(key) = key else { return today };
    prefs::reviewed_until(key).unwrap_or_else(|| {
        if let Err(e) = prefs::set_reviewed_until(key, today) {
            log::warn!("Prüfdatum konnte nicht gespeichert werden: {e}");
        }
        today
    })
}

#[tauri::command]
pub fn overview(state: State<'_, AppState>, year: String) -> ApiResult<Overview> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        let since = reviewed_until(state.key().as_deref());
        state.with_store(|store| {
            let conn = store.read()?;
            let mut overview = overview_of(&conn, &year)?;
            overview.reviewed_until = since.german();
            overview.arrived = today::arrived(&conn, since, Date::today())?
                .into_iter()
                .map(|a| ArrivedDto {
                    kind: match a.kind {
                        today::Kind::Service => "service",
                        today::Kind::Request => "request",
                        today::Kind::Payment => "payment",
                    }
                    .to_owned(),
                    day: format!(
                        "{} {}",
                        rules::weekday_name(a.day).chars().take(2).collect::<String>(),
                        a.day.german()
                    ),
                    iso: a.day.iso(),
                    id: a.id,
                    text: a.text,
                })
                .collect();
            Ok(overview)
        })
    }))
}

/// "Alles geprüft": what has arrived until today was looked at on this device.
#[tauri::command]
pub fn acknowledge_arrived(state: State<'_, AppState>) -> ApiResult<()> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        if let Some(key) = state.key() {
            prefs::set_reviewed_until(&key, Date::today())?;
        }
        Ok(())
    }))
}

/// Days over the daily limit (of the selected year), with what can be done about each.
fn limit_issues(conn: &Connection, selected: Option<i16>) -> ApiResult<Vec<LimitIssue>> {
    let mut issues = Vec::new();
    for (date, payer_id, _) in rules::day_totals_over_limit(conn)? {
        if selected.is_some_and(|y| date.year() != y) {
            continue;
        }
        if let Some(advice) = rules::day_limit_advice(conn, date, None, None, payer_id.as_deref())? {
            issues.push(LimitIssue {
                text: advice.text(),
                dialog: limit_dialog(&advice),
            });
        }
    }
    Ok(issues)
}

/// The year shown at first: the current one, else the newest before it – services entered ahead for next year
/// must not hide the running one.
fn default_year(years: &[String], today: Date) -> String {
    let current = format!("{:04}", today.year());
    years
        .iter()
        .find(|y| **y <= current)
        .or(years.first())
        .cloned()
        .unwrap_or_else(|| "alle".to_owned())
}

fn overlaps(conn: &Connection) -> ApiResult<Vec<OverlapDto>> {
    Ok(form_rules::overlaps(conn)?
        .into_iter()
        .map(|o| OverlapDto {
            text: o.text(),
            a_id: o.a.request_id,
            a_number: o.a.number,
            b_id: o.b.request_id,
            b_number: o.b.number,
        })
        .collect())
}

fn overview_of(conn: &Connection, wanted: &str) -> ApiResult<Overview> {
    let years = stats::years(conn)?;
    let year = if wanted == "alle" || years.iter().any(|y| y == wanted) {
        wanted.to_owned()
    } else {
        default_year(&years, Date::today())
    };
    let selected: Option<i16> = year.parse().ok();
    let limit_year = settings::get_cents(conn, "limit_year_cents")?;
    let per_payer_limit = rules::limit_per_payer(conn)?;
    let usage = rules::year_limit_usage(conn)?;
    let mut by_year: BTreeMap<String, (Cents, String)> = BTreeMap::new();
    for u in &usage {
        let entry = by_year.entry(u.year.clone()).or_insert((Cents(-1), String::new()));
        if u.used() > entry.0 {
            *entry = (u.used(), u.payer.clone().unwrap_or_default());
        }
    }
    let by_payer: BTreeMap<String, Cents> = usage
        .iter()
        .filter(|u| per_payer_limit && Some(u.year.as_str()) == selected.map(|y| y.to_string()).as_deref())
        .filter_map(|u| u.payer_id.clone().map(|p| (p, u.used())))
        .collect();
    let limit_issues = limit_issues(conn, selected)?;
    let months = match selected {
        Some(y) => stats::per_month(conn, y)?
            .into_iter()
            .map(|(m, s)| MonthDto {
                label: MONTHS_SHORT
                    .get(usize::from(m.max(1)) - 1)
                    .copied()
                    .unwrap_or("")
                    .to_owned(),
                sums: sums(&s),
            })
            .collect(),
        None => Vec::new(),
    };
    Ok(Overview {
        quarter: quarter_info(conn)?,
        totals: sums(&stats::totals(conn, selected)?),
        ahead: ahead(conn, selected)?,
        per_year: stats::per_year(conn)?
            .into_iter()
            .map(|y| {
                let (used, payer) = by_year.get(&y.year).cloned().unwrap_or((Cents::ZERO, String::new()));
                YearDto {
                    sums: sums(&y.sums),
                    received: y.received.to_string(),
                    limit_percent: percent(used, limit_year),
                    limit_payer: payer,
                    year: y.year,
                }
            })
            .collect(),
        per_venue: stats::per_venue(conn, selected)?
            .into_iter()
            .map(|v| NamedSums {
                extra: v.last_date.map(|d| d.german()).unwrap_or_default(),
                sums: sums(&v.sums),
                id: v.venue_id,
                name: v.venue_name,
                limit_percent: None,
            })
            .collect(),
        per_payer: stats::per_payer(conn, selected)?
            .into_iter()
            .map(|p| NamedSums {
                limit_percent: by_payer.get(&p.payer_id).map(|u| percent(*u, limit_year)),
                extra: p.payer_name,
                sums: sums(&p.sums),
                id: p.payer_id,
                name: p.payer_short,
            })
            .collect(),
        limit_year: limit_year.to_string(),
        limit_per_payer: per_payer_limit,
        limit_issues,
        mismatches: rules::payment_mismatches(conn)?
            .into_iter()
            .map(|m| Mismatch {
                payment_id: m.id,
                received_on: m.received_on.map_or_else(|| "?".to_owned(), |d| d.german()),
                amount: m.amount.to_string(),
                expected: m.expected.to_string(),
            })
            .collect(),
        overlaps: overlaps(conn)?,
        months,
        years,
        year,
        arrived: Vec::new(),
        reviewed_until: String::new(),
    })
}

// ---------------------------------------------------------------- settings

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct FileNameSetting {
    /// `month`, `quarter`, `twoday`.
    pub form_type: String,
    pub label: String,
    pub pattern: String,
    pub default: String,
    pub example: Option<String>,
    pub error: Option<String>,
    /// (placeholder, meaning).
    pub placeholders: Vec<(String, String)>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct SettingsView {
    pub default_fee: String,
    pub limit_day: String,
    pub limit_year: String,
    pub activity: String,
    /// `payer` or `total`.
    pub limit_scope: String,
    pub file_names: Vec<FileNameSetting>,
    pub defaults: BTreeMap<String, String>,
    pub mail: MailSettings,
}

/// A subject preset with an example.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct SubjectPreset {
    pub pattern: String,
    pub example: String,
}

/// E-mail to a payer (D-3): subject presets, the default one, the text.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct MailSettings {
    pub subjects: Vec<SubjectPreset>,
    pub subject: String,
    pub body: String,
    pub body_example: String,
    /// (placeholder, meaning).
    pub placeholders: Vec<(String, String)>,
    /// (placeholder, sample value) – for live examples while typing.
    pub sample: Vec<(String, String)>,
    pub default_subjects: Vec<String>,
    pub default_body: String,
}

/// The settings form.
#[derive(Debug, Clone, Default, Deserialize, TS)]
#[ts(export)]
pub struct SettingsForm {
    pub default_fee: String,
    pub limit_day: String,
    pub limit_year: String,
    pub activity: String,
    pub limit_scope: String,
    pub filename_month: String,
    pub filename_quarter: String,
    pub filename_twoday: String,
    pub mail_subjects: Vec<String>,
    pub mail_subject: String,
    pub mail_body: String,
}

const FILE_FORMS: [(FormType, &str); 3] = [
    (FormType::Month, "Dateiname Monatsformular"),
    (FormType::Quarter, "Dateiname Quartalsformular"),
    (FormType::TwoDay, "Dateiname 2-Tage-Formular"),
];

fn default_text(key: &str) -> String {
    settings::default(key)
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

fn default_cents(key: &str) -> Cents {
    Cents(settings::default(key).and_then(|v| v.as_i64()).unwrap_or_default())
}

fn settings_view(conn: &Connection, patterns: Option<&BTreeMap<FormType, String>>) -> ApiResult<SettingsView> {
    let p = dienstwerk_core::profile::load(&dienstwerk_core::config::profile_path()?)?;
    let payer: Option<String> = conn
        .query_row(
            "SELECT short_name FROM payer WHERE deleted_at IS NULL ORDER BY short_name LIMIT 1",
            [],
            |r| r.get(0),
        )
        .ok();
    let payer = payer.unwrap_or_else(|| "Eidenberg".to_owned());
    let mut file_names = Vec::new();
    for (form_type, label) in FILE_FORMS {
        let key = filenames::setting_key(form_type);
        let pattern = match patterns.and_then(|m| m.get(&form_type)) {
            Some(p) => p.clone(),
            None => settings::get_str(conn, key)?,
        };
        let error = filenames::validate(form_type, &pattern);
        file_names.push(FileNameSetting {
            form_type: form_type.as_str().to_owned(),
            label: label.to_owned(),
            example: error
                .is_none()
                .then(|| filenames::example(form_type, &pattern, &p.surname, &p.given_name, &payer)),
            error,
            default: default_text(key),
            placeholders: filenames::placeholders(form_type)
                .into_iter()
                .map(|(k, v)| (k.to_owned(), v.to_owned()))
                .collect(),
            pattern,
        });
    }
    let defaults = [
        ("default_fee", amount_input(default_cents("default_fee_cents"))),
        ("limit_day", amount_input(default_cents("limit_day_cents"))),
        ("limit_year", amount_input(default_cents("limit_year_cents"))),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect();
    Ok(SettingsView {
        default_fee: amount_input(settings::get_cents(conn, "default_fee_cents")?),
        limit_day: amount_input(settings::get_cents(conn, "limit_day_cents")?),
        limit_year: amount_input(settings::get_cents(conn, "limit_year_cents")?),
        activity: settings::get_str(conn, "form.activity")?,
        limit_scope: settings::get_str(conn, "limit_scope")?,
        file_names,
        defaults,
        mail: mail_settings(conn, &p.surname, &p.given_name)?,
    })
}

fn mail_settings(conn: &Connection, surname: &str, given_name: &str) -> ApiResult<MailSettings> {
    let payer: Option<(String, String)> = conn
        .query_row(
            "SELECT short_name, name FROM payer WHERE deleted_at IS NULL ORDER BY short_name LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .ok();
    let (short, name) = payer.unwrap_or_default();
    let sample = mail::MailContext::sample(surname, given_name, &short, &name);
    let (list, chosen) = mail::subjects(conn)?;
    let body = mail::body(conn)?;
    Ok(MailSettings {
        subjects: list
            .into_iter()
            .map(|pattern| SubjectPreset {
                example: mail::render(&pattern, &sample),
                pattern,
            })
            .collect(),
        subject: chosen,
        body_example: mail::render(&body, &sample),
        body,
        placeholders: mail::PLACEHOLDERS
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
        sample: mail::PLACEHOLDERS
            .iter()
            .map(|(k, _)| ((*k).to_owned(), mail::render(&format!("{{{k}}}"), &sample)))
            .collect(),
        default_subjects: mail::DEFAULT_SUBJECTS.iter().map(|s| (*s).to_owned()).collect(),
        default_body: mail::DEFAULT_BODY.to_owned(),
    })
}

/// The mail settings to store, with errors of the patterns (`mail_subjects.<n>`, `mail_body`).
fn mail_changes(form: &SettingsForm, errors: &mut BTreeMap<String, String>) -> Vec<(&'static str, serde_json::Value)> {
    let subjects: Vec<String> = form
        .mail_subjects
        .iter()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .collect();
    for (i, pattern) in subjects.iter().enumerate() {
        if let Some(error) = mail::check(pattern) {
            errors.insert(format!("mail_subjects.{i}"), error);
        }
    }
    if subjects.is_empty() {
        errors.insert(
            "mail_subjects".to_owned(),
            "Mindestens eine Betreffzeile behalten.".to_owned(),
        );
    }
    let body = form.mail_body.trim_end();
    if let Some(error) = mail::check(body) {
        errors.insert("mail_body".to_owned(), error);
    }
    // the built-in presets are stored as "none" (so later versions can improve them)
    let stored = if subjects == mail::DEFAULT_SUBJECTS {
        Vec::new()
    } else {
        subjects.clone()
    };
    let chosen = if subjects.contains(&form.mail_subject.trim().to_owned()) {
        form.mail_subject.trim().to_owned()
    } else {
        subjects.first().cloned().unwrap_or_default()
    };
    let chosen = if subjects.first() == Some(&chosen) {
        String::new()
    } else {
        chosen
    };
    vec![
        ("mail.subjects", json!(stored)),
        ("mail.subject", json!(chosen)),
        (
            "mail.body",
            json!(if body.is_empty() { mail::DEFAULT_BODY } else { body }),
        ),
    ]
}

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> ApiResult<SettingsView> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        state.with_store(|store| settings_view(&store.read()?, None))
    }))
}

#[tauri::command]
pub fn save_settings(state: State<'_, AppState>, form: SettingsForm) -> ApiResult<Note> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        let mut errors = BTreeMap::new();
        let mut changes: Vec<(&str, serde_json::Value)> = Vec::new();
        for (field, key, text) in [
            ("default_fee", "default_fee_cents", &form.default_fee),
            ("limit_day", "limit_day_cents", &form.limit_day),
            ("limit_year", "limit_year_cents", &form.limit_year),
        ] {
            match parse_amount_cents(text) {
                Ok(c) => changes.push((key, json!(c.0))),
                Err(e) => {
                    errors.insert(field.to_owned(), e.to_string());
                }
            }
        }
        changes.push(("form.activity", json!(form.activity.trim())));
        changes.push((
            "limit_scope",
            json!(if form.limit_scope == "total" { "total" } else { "payer" }),
        ));
        for (form_type, text) in [
            (FormType::Month, &form.filename_month),
            (FormType::Quarter, &form.filename_quarter),
            (FormType::TwoDay, &form.filename_twoday),
        ] {
            let key = filenames::setting_key(form_type);
            let pattern = Some(text.trim().to_owned())
                .filter(|p| !p.is_empty())
                .unwrap_or_else(|| default_text(key));
            if let Some(error) = filenames::validate(form_type, &pattern) {
                errors.insert(format!("filename_{}", form_type.as_str()), error);
            }
            changes.push((key, json!(pattern)));
        }
        changes.extend(mail_changes(&form, &mut errors));
        if !errors.is_empty() {
            return Err(ApiError::fields(errors));
        }
        state.with_store(|store| {
            let to_store: Vec<(&str, serde_json::Value)> = {
                let conn = store.read()?;
                let mut out = Vec::new();
                for (k, v) in changes {
                    if settings::get(&conn, k)? != v {
                        out.push((k, v));
                    }
                }
                out
            };
            if to_store.is_empty() {
                return Ok(Note::new("info", "Keine Änderungen."));
            }
            store.transaction(|tx| -> Result<(), ApiError> {
                for (k, v) in &to_store {
                    settings::set(tx, k, v)?;
                }
                Ok(())
            })?;
            Ok(Note::new("success", "Einstellungen gespeichert."))
        })
    }))
}

// ---------------------------------------------------------------- sync

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct MergeLog {
    pub happened_at: String,
    pub device: String,
    pub acknowledged: bool,
    pub summary: Vec<String>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct SyncInfo {
    pub dataset_id: String,
    pub written_at: String,
    pub written_by: String,
    #[ts(type = "number")]
    pub generations: i64,
    pub devices: Vec<String>,
    pub snapshots: u32,
    pub logs: Vec<MergeLog>,
}

#[tauri::command]
pub fn sync_info(state: State<'_, AppState>) -> ApiResult<SyncInfo> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        state.with_store(|store| {
            let conn = store.read()?;
            let mut stmt = conn.prepare(
                "SELECT happened_at, device, acknowledged, details_json FROM merge_log ORDER BY happened_at DESC LIMIT 30",
            )?;
            let logs = stmt
                .query_map([], |r| {
                    let details: String = r.get(3)?;
                    let details: serde_json::Value = serde_json::from_str(&details).unwrap_or_default();
                    Ok(MergeLog {
                        happened_at: r.get(0)?,
                        device: r.get(1)?,
                        acknowledged: r.get(2)?,
                        summary: details["summary"]
                            .as_array()
                            .map(|a| a.iter().filter_map(|s| s.as_str().map(str::to_owned)).collect())
                            .unwrap_or_default(),
                    })
                })?
                .collect::<rusqlite::Result<_>>()?;
            let mut stmt = conn.prepare("SELECT DISTINCT device FROM generation_log ORDER BY device")?;
            let devices = stmt.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            Ok(SyncInfo {
                dataset_id: get_meta(&conn, "dataset_id")?.unwrap_or_default(),
                written_at: get_meta(&conn, "written_at")?.unwrap_or_default(),
                written_by: get_meta(&conn, "written_by_device")?.unwrap_or_default(),
                generations: conn.query_row("SELECT COUNT(*) FROM generation_log", [], |r| r.get(0))?,
                devices,
                snapshots: if store.data_dir_available() { u32::try_from(store.snapshot_count()).unwrap_or(u32::MAX) } else { 0 },
                logs,
            })
        })
    }))
}

#[tauri::command]
pub fn acknowledge_merges(state: State<'_, AppState>) -> ApiResult<Note> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        state.with_store(|store| {
            let pending: i64 =
                store
                    .read()?
                    .query_row("SELECT COUNT(*) FROM merge_log WHERE acknowledged = 0", [], |r| {
                        r.get(0)
                    })?;
            if pending > 0 {
                store.transaction(|tx| -> Result<(), ApiError> {
                    tx.execute("UPDATE merge_log SET acknowledged = 1 WHERE acknowledged = 0", [])?;
                    Ok(())
                })?;
            }
            Ok(Note::new(
                "success",
                format!("{pending} Hinweis(e) als gelesen markiert."),
            ))
        })
    }))
}

/// Coming back to the window: integrate changes from other devices; `true` if something arrived.
#[tauri::command]
pub fn auto_sync(state: State<'_, AppState>) -> ApiResult<bool> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        state.with_store(|store| {
            let device = store.device().name.clone();
            let count = |store: &dienstwerk_core::sync::store::Store| -> ApiResult<i64> {
                Ok(store.read()?.query_row(
                    "SELECT COUNT(*) FROM generation_log WHERE device <> ?1",
                    [&device],
                    |r| r.get(0),
                )?)
            };
            let before = count(store)?;
            store.sync()?;
            Ok(count(store)? != before)
        })
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_overview_starts_with_the_running_year() {
        let years = |list: &[&str]| list.iter().map(|y| (*y).to_owned()).collect::<Vec<_>>();
        let today = Date::from_ymd(2026, 12, 8).unwrap_or_else(Date::today);
        assert_eq!(default_year(&years(&["2027", "2026", "2025"]), today), "2026");
        assert_eq!(default_year(&years(&["2025", "2024"]), today), "2025");
        assert_eq!(default_year(&years(&["2027"]), today), "2027");
        assert_eq!(default_year(&[], today), "alle");
    }
}
