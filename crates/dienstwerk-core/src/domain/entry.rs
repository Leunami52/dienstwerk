//! Entering and editing services (port of the logic in `web/views_services.py` of 1.x, shared by the desktop
//! app): reading the form, warnings while typing, saving with the daily-limit decision, resolving an existing
//! daily-limit overrun, the filtered list and the trash.

use std::collections::BTreeMap;

use rusqlite::{Connection, OptionalExtension};

use super::rules::{self, DayLimitAdvice, DayService, PENDING, day_label};
use super::{Result, invalid, repo, services, settings};
use crate::input::{parse_amount_cents, parse_date_input, parse_time_input};
use crate::model::ServiceView;
use crate::types::{Cents, Date, ServiceStatus, Settlement, TimeOfDay};
use crate::values;

/// The entry form as typed (all text, like the web form of 1.x).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServiceForm {
    pub date: String,
    pub start_time: String,
    pub venue_id: String,
    /// Empty = the venue's default payer.
    pub payer_id: String,
    /// Empty = the default fee.
    pub fee: String,
    pub note: String,
    /// `form` or `cash`; empty = the venue's default.
    pub settlement: String,
    /// Only used with `change_number`.
    pub number: String,
    pub change_number: bool,
}

/// A checked form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parsed {
    pub date: Date,
    pub start_time: Option<TimeOfDay>,
    pub venue_id: String,
    pub venue_name: String,
    pub payer_id: String,
    pub fee: Cents,
    pub note: Option<String>,
    pub settlement: Settlement,
    /// Only when the number is explicitly changed.
    pub number: Option<i64>,
}

/// Field → German message.
pub type FieldErrors = BTreeMap<&'static str, String>;

/// A changed service number: a positive integer not used before (also not by a deleted service).
fn check_number(conn: &Connection, text: &str, service_id: Option<&str>) -> Result<std::result::Result<i64, String>> {
    match text.trim().parse::<i64>() {
        Ok(n) if n > 0 => {
            if services::number_taken(conn, n, service_id)? {
                Ok(Err(format!(
                    "Nr. {n} ist bereits vergeben (auch Nummern gelöschter Dienste werden nicht wiederverwendet)."
                )))
            } else {
                Ok(Ok(n))
            }
        }
        _ => Ok(Err("Bitte eine ganze Zahl größer 0 eingeben.".to_owned())),
    }
}

/// Check the form. `service_id` is the service being edited.
pub fn parse_form(
    conn: &Connection,
    form: &ServiceForm,
    service_id: Option<&str>,
    today: Date,
) -> Result<std::result::Result<Parsed, FieldErrors>> {
    let mut errors = FieldErrors::new();
    let mut date = None;
    let mut start_time = None;
    let mut fee = None;
    let mut number = None;
    if form.date.trim().is_empty() {
        errors.insert("date", "Datum fehlt.".to_owned());
    } else {
        match parse_date_input(&form.date, today) {
            Ok(d) => date = Some(d),
            Err(e) => {
                errors.insert("date", e.to_string());
            }
        }
    }
    if !form.start_time.trim().is_empty() {
        match parse_time_input(&form.start_time) {
            Ok(t) => start_time = Some(t),
            Err(e) => {
                errors.insert("start_time", e.to_string());
            }
        }
    }
    let venue: Option<(String, String, String, Settlement)> = conn
        .query_row(
            "SELECT id, name, default_payer_id, default_settlement FROM venue WHERE id = ?1 AND deleted_at IS NULL",
            [&form.venue_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    if venue.is_none() {
        errors.insert("venue_id", "Bitte einen Ort wählen.".to_owned());
    }
    let payer_id = Some(form.payer_id.trim().to_owned())
        .filter(|p| !p.is_empty())
        .or_else(|| venue.as_ref().map(|v| v.2.clone()));
    if let Some(p) = &payer_id {
        let known: Option<i64> = conn
            .query_row("SELECT 1 FROM payer WHERE id = ?1 AND deleted_at IS NULL", [p], |r| {
                r.get(0)
            })
            .optional()?;
        if known.is_none() {
            errors.insert("payer_id", "Unbekannter Zahler.".to_owned());
        }
    }
    if !form.fee.trim().is_empty() {
        match parse_amount_cents(&form.fee) {
            Ok(c) => fee = Some(c),
            Err(e) => {
                errors.insert("fee", e.to_string());
            }
        }
    }
    if form.change_number {
        match check_number(conn, &form.number, service_id)? {
            Ok(n) => number = Some(n),
            Err(message) => {
                errors.insert("number", message);
            }
        }
    }
    let settlement = match form.settlement.trim() {
        "" => Some(venue.as_ref().map_or(Settlement::Form, |v| v.3)),
        other => Settlement::parse(other),
    };
    if settlement.is_none() {
        errors.insert(
            "settlement",
            "Bitte „über Formular“ oder „bar, ohne Formular“ wählen.".to_owned(),
        );
    }
    let (Some(date), Some((venue_id, venue_name, _, _)), Some(payer_id), Some(settlement), true) =
        (date, venue, payer_id, settlement, errors.is_empty())
    else {
        return Ok(Err(errors));
    };
    let fee = match fee {
        Some(f) => f,
        None => services::default_fee(conn, &venue_id, Some(&payer_id))?,
    };
    let note = Some(form.note.trim().to_owned()).filter(|n| !n.is_empty());
    Ok(Ok(Parsed {
        date,
        start_time,
        venue_id,
        venue_name,
        payer_id,
        fee,
        note,
        settlement,
        number,
    }))
}

/// The service about to be saved, for the daily-limit check.
pub fn pending(p: &Parsed, status: ServiceStatus, number: Option<i64>) -> DayService {
    DayService {
        key: PENDING.to_owned(),
        number,
        start_time: p.start_time,
        venue: p.venue_name.clone(),
        note: p.note.clone(),
        fee: p.fee,
        status,
        settlement: p.settlement,
        payer_id: Some(p.payer_id.clone()),
    }
}

/// Current status of a stored service (`open` for a new one).
pub fn service_status(conn: &Connection, service_id: Option<&str>) -> Result<ServiceStatus> {
    let Some(id) = service_id else {
        return Ok(ServiceStatus::Open);
    };
    Ok(conn
        .query_row("SELECT status FROM v_service WHERE id = ?1", [id], |r| r.get(0))
        .optional()?
        .unwrap_or(ServiceStatus::Open))
}

/// Python's `round` (half to even) of `100 * part / whole`.
fn percent(part: i64, whole: i64) -> i64 {
    if whole == 0 {
        return 0;
    }
    let num = 100 * part;
    let (q, r) = (num / whole, num % whole);
    match (2 * r).cmp(&whole) {
        std::cmp::Ordering::Greater => q + 1,
        std::cmp::Ordering::Equal => q + (q % 2),
        std::cmp::Ordering::Less => q,
    }
}

/// Warnings while typing and after saving: duplicate, future date, daily and yearly limit.
pub fn warnings(conn: &Connection, p: &Parsed, service_id: Option<&str>, today: Date) -> Result<Vec<String>> {
    let mut out = Vec::new();
    let dups = services::find_duplicates(conn, p.date, &p.venue_id, p.start_time, service_id)?;
    if !dups.is_empty() {
        let at = p.start_time.map(|t| format!(" um {}", t.text())).unwrap_or_default();
        let numbers: Vec<String> = dups.iter().map(i64::to_string).collect();
        out.push(format!(
            "Am {}{at} gibt es in {} bereits Nr. {} – doppelt erfasst?",
            p.date.german(),
            p.venue_name,
            numbers.join(", ")
        ));
    }
    if p.date > today {
        out.push("Das Datum liegt in der Zukunft.".to_owned());
    }
    let status = service_status(conn, service_id)?;
    if let Some(advice) = rules::day_limit_advice(conn, p.date, Some(&pending(p, status, None)), service_id, None)? {
        out.push(format!("Tageslimit – {}", advice.text()));
    }
    if p.settlement != Settlement::Form {
        return Ok(out); // cash without the form: no daily or yearly limit
    }
    let year = p.date.year();
    let limit = settings::get_cents(conn, "limit_year_cents")?;
    let total = Cents(rules::year_used_for(conn, year, Some(&p.payer_id), service_id)?.0 + p.fee.0);
    let who = if rules::limit_per_payer(conn)? {
        conn.query_row("SELECT short_name FROM payer WHERE id = ?1", [&p.payer_id], |r| {
            r.get::<_, String>(0)
        })
        .optional()?
        .map(|s| format!(" ({s})"))
        .unwrap_or_default()
    } else {
        String::new()
    };
    if total > limit {
        out.push(format!(
            "{year}{who}: zusammen {total} – über der Jahresgrenze von {limit}."
        ));
    } else if total.0 * 10 >= limit.0 * 9 {
        out.push(format!(
            "{year}{who}: Jahresgrenze zu {} % ausgeschöpft ({total} von {limit}).",
            percent(total.0, limit.0)
        ));
    }
    Ok(out)
}

/// The daily limit would be exceeded by saving: what the user can choose (`None` = no problem).
pub fn limit_check(
    conn: &Connection,
    p: &Parsed,
    service_id: Option<&str>,
    number: Option<i64>,
) -> Result<Option<DayLimitAdvice>> {
    let status = service_status(conn, service_id)?;
    rules::day_limit_advice(conn, p.date, Some(&pending(p, status, number)), service_id, None)
}

/// What to do about a daily-limit overrun when saving.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LimitAction {
    /// Cap this service's fee so the day stays at the limit.
    Reduce,
    /// Settle this service in cash without the form (no limit).
    Cash,
    /// Move a service (`pending` = this one) to the previous day.
    Shift(String),
}

impl LimitAction {
    pub fn parse(text: &str) -> Option<LimitAction> {
        match text {
            "reduce" => Some(LimitAction::Reduce),
            "cash" => Some(LimitAction::Cash),
            other => other.strip_prefix("shift:").map(|k| LimitAction::Shift(k.to_owned())),
        }
    }
}

/// A note after saving.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteKind {
    Info,
    Warning,
}

/// A saved service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saved {
    pub id: String,
    pub number: i64,
    pub date: Date,
    pub notes: Vec<(NoteKind, String)>,
}

/// Save a new (`service_id` = `None`) or edited service, applying the chosen daily-limit action. Runs in the
/// caller's transaction.
pub fn save(conn: &Connection, mut p: Parsed, service_id: Option<&str>, action: Option<&LimitAction>) -> Result<Saved> {
    let mut notes = Vec::new();
    let status = service_status(conn, service_id)?;
    let advice = rules::day_limit_advice(conn, p.date, Some(&pending(&p, status, None)), service_id, None)?;
    if let (Some(advice), Some(action)) = (&advice, action) {
        match action {
            LimitAction::Reduce => {
                let new_fee = advice.reduced_fee(PENDING);
                notes.push((
                    NoteKind::Warning,
                    format!(
                        "Tageslimit: Für {} gibt es insgesamt nur {} – {} weniger. Der Betrag dieses Dienstes wurde auf {new_fee} gesetzt.",
                        day_label(p.date),
                        advice.limit,
                        advice.shortfall()
                    ),
                ));
                p.fee = new_fee;
            }
            LimitAction::Cash => {
                p.settlement = Settlement::Cash;
                notes.push((
                    NoteKind::Info,
                    "Dieser Dienst wird bar ohne Formular abgerechnet – er zählt nicht zum Tages- und Jahreslimit."
                        .to_owned(),
                ));
            }
            LimitAction::Shift(key) => {
                let option = advice.options.iter().find(|o| o.key == *key);
                if let (Some(option), Some(previous)) = (option, advice.previous_date()) {
                    if key == PENDING {
                        p.date = previous;
                        notes.push((
                            NoteKind::Info,
                            format!("Dienst auf {} verschoben.", day_label(previous)),
                        ));
                    } else {
                        repo::update(conn, "service", key, values![("date", previous)])?;
                        let number = option.number.map(|n| n.to_string()).unwrap_or_default();
                        notes.push((
                            NoteKind::Info,
                            format!(
                                "„{}“ (Nr. {number}) auf {} verschoben.",
                                option.label(),
                                day_label(previous)
                            ),
                        ));
                    }
                }
            }
        }
    }
    let id = match service_id {
        None => services::create_service(
            conn,
            &services::NewService {
                start_time: p.start_time,
                fee: Some(p.fee),
                payer_id: Some(&p.payer_id),
                note: p.note.as_deref(),
                settlement: Some(p.settlement),
                ..services::NewService::new(p.date, &p.venue_id)
            },
        )?,
        Some(id) => {
            let mut changes = values![
                ("date", p.date),
                ("start_time", p.start_time),
                ("venue_id", p.venue_id.clone()),
                ("payer_id", p.payer_id.clone()),
                ("fee_cents", p.fee),
                ("note", p.note.clone()),
                ("settlement", p.settlement),
            ];
            if let Some(n) = p.number {
                changes.extend(values![("number", n)]);
            }
            repo::update(conn, "service", id, changes)?;
            id.to_owned()
        }
    };
    let number: i64 = conn.query_row("SELECT number FROM service WHERE id = ?1", [&id], |r| r.get(0))?;
    Ok(Saved {
        id,
        number,
        date: p.date,
        notes,
    })
}

/// Resolve an existing daily-limit overrun (from the overview): `shift:<id>`, `cash:<id>` or `reduce:<id>`.
/// Returns the note for the user; runs in the caller's transaction.
pub fn resolve_day_limit(
    conn: &Connection,
    date: Date,
    payer_id: Option<&str>,
    action: &str,
) -> Result<(NoteKind, String)> {
    let Some(advice) = rules::day_limit_advice(conn, date, None, None, payer_id)? else {
        return Ok((NoteKind::Info, "Für diesen Tag ist nichts mehr zu tun.".to_owned()));
    };
    let (kind, key) = action.split_once(':').unwrap_or((action, ""));
    let Some(service) = advice.services.iter().find(|s| s.key == key) else {
        return invalid("Diese Aktion ist nicht (mehr) möglich.");
    };
    let number = service.number.map(|n| n.to_string()).unwrap_or_default();
    match kind {
        "shift" if advice.options.iter().any(|o| o.key == key) => {
            let Some(previous) = advice.previous_date() else {
                return invalid("Diese Aktion ist nicht (mehr) möglich.");
            };
            repo::update(conn, "service", key, values![("date", previous)])?;
            Ok((
                NoteKind::Info,
                format!(
                    "„{}“ (Nr. {number}) auf {} verschoben.",
                    service.label(),
                    day_label(previous)
                ),
            ))
        }
        "cash" if service.status == ServiceStatus::Open => {
            repo::update(conn, "service", key, values![("settlement", Settlement::Cash)])?;
            Ok((
                NoteKind::Info,
                format!("Nr. {number} wird bar ohne Formular abgerechnet – zählt nicht mehr zum Limit."),
            ))
        }
        "reduce" => {
            let new_fee = advice.reduced_fee(key);
            repo::update(conn, "service", key, values![("fee_cents", new_fee)])?;
            Ok((
                NoteKind::Warning,
                format!(
                    "Betrag von Nr. {number} auf {new_fee} gesetzt – für {} gibt es insgesamt nur {} ({} weniger).",
                    day_label(date),
                    advice.limit,
                    advice.shortfall()
                ),
            ))
        }
        _ => invalid("Diese Aktion ist nicht (mehr) möglich."),
    }
}

// ---------------------------------------------------------------- list and trash

/// Status filter of the list (as in 1.x: `unbezahlt` = open, draft or requested).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusFilter {
    Unpaid,
    Only(ServiceStatus),
}

/// When a service is, compared with a day (usually today; DESIGN.md §8.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum When {
    /// Not held yet.
    Ahead(Date),
    /// Held that day.
    Today(Date),
    /// Entered in advance, and its day has come by then.
    Arrived(Date),
}

impl When {
    pub fn matches(self, r: &ServiceView) -> bool {
        match self {
            When::Ahead(today) => r.date > today,
            When::Today(today) => r.date == today,
            When::Arrived(today) => r.date <= today && super::today::entered_ahead(&r.created_at, r.date),
        }
    }
}

/// Sort order of the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Sort {
    /// Highest number first (default).
    #[default]
    Newest,
    Oldest,
    /// Latest date first.
    DateDesc,
    DateAsc,
}

/// Filters of the service list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Filter {
    pub year: Option<i16>,
    pub month: Option<i8>,
    pub venue_id: Option<String>,
    pub payer_id: Option<String>,
    pub status: Option<StatusFilter>,
    pub when: Option<When>,
    pub settlement: Option<Settlement>,
    pub date: Option<Date>,
    /// Text in the note or the venue name (case-insensitive).
    pub search: Option<String>,
    pub sort: Sort,
}

/// Sums of a list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Totals {
    pub count: usize,
    pub sum: Cents,
    pub open: Cents,
    pub requested: Cents,
    pub paid: Cents,
}

/// The filtered list and its sums.
pub fn list(conn: &Connection, f: &Filter) -> Result<(Vec<ServiceView>, Totals)> {
    let mut rows: Vec<ServiceView> = ServiceView::all(conn)?
        .into_iter()
        .filter(|r| f.year.is_none_or(|y| r.date.year() == y))
        .filter(|r| f.month.is_none_or(|m| r.date.month() == m))
        .filter(|r| f.venue_id.as_ref().is_none_or(|v| r.venue_id == *v))
        .filter(|r| f.payer_id.as_ref().is_none_or(|p| r.payer_id == *p))
        .filter(|r| match f.status {
            None => true,
            Some(StatusFilter::Unpaid) => {
                matches!(
                    r.status,
                    ServiceStatus::Open | ServiceStatus::Draft | ServiceStatus::Requested
                )
            }
            Some(StatusFilter::Only(s)) => r.status == s,
        })
        .filter(|r| f.when.is_none_or(|w| w.matches(r)))
        .filter(|r| f.settlement.is_none_or(|s| r.settlement == s))
        .filter(|r| f.date.is_none_or(|d| r.date == d))
        .collect();
    if let Some(needle) = f
        .search
        .as_ref()
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
    {
        rows.retain(|r| {
            format!("{} {}", r.note.as_deref().unwrap_or(""), r.venue_name)
                .to_lowercase()
                .contains(&needle)
        });
    }
    match f.sort {
        Sort::Newest => rows.sort_by_key(|r| std::cmp::Reverse(r.number)),
        Sort::Oldest => rows.sort_by_key(|r| r.number),
        Sort::DateDesc => rows.sort_by_key(|r| std::cmp::Reverse((r.date, r.start_time, r.number))),
        Sort::DateAsc => rows.sort_by_key(|r| (r.date, r.start_time, r.number)),
    }
    let sum = |statuses: &[ServiceStatus]| {
        Cents(
            rows.iter()
                .filter(|r| statuses.contains(&r.status))
                .map(|r| r.fee.0)
                .sum(),
        )
    };
    let totals = Totals {
        count: rows.len(),
        sum: Cents(rows.iter().map(|r| r.fee.0).sum()),
        open: sum(&[ServiceStatus::Open, ServiceStatus::Draft]),
        requested: sum(&[ServiceStatus::Requested]),
        paid: sum(&[ServiceStatus::Paid]),
    };
    Ok((rows, totals))
}

/// A deleted service in the trash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trashed {
    pub id: String,
    pub number: i64,
    pub date: Date,
    pub start_time: Option<TimeOfDay>,
    pub venue_name: String,
    pub fee: Cents,
    pub note: Option<String>,
    pub deleted_at: String,
}

pub fn trash(conn: &Connection) -> Result<Vec<Trashed>> {
    let mut stmt = conn.prepare(
        "SELECT s.id, s.number, s.date, s.start_time, v.name, s.fee_cents, s.note, s.deleted_at FROM service s \
         JOIN venue v ON v.id = s.venue_id WHERE s.deleted_at IS NOT NULL ORDER BY s.deleted_at DESC",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok(Trashed {
                id: r.get(0)?,
                number: r.get(1)?,
                date: r.get(2)?,
                start_time: r.get(3)?,
                venue_name: r.get(4)?,
                fee: r.get(5)?,
                note: r.get(6)?,
                deleted_at: r.get(7)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// Move a service to the trash; returns its number.
pub fn delete(conn: &Connection, service_id: &str) -> Result<i64> {
    let (number, deleted): (i64, Option<String>) = conn
        .query_row(
            "SELECT number, deleted_at FROM service WHERE id = ?1",
            [service_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?
        .map_or_else(|| invalid("Diesen Dienst gibt es nicht."), Ok)?;
    if deleted.is_none() {
        repo::soft_delete(conn, "service", service_id)?;
    }
    Ok(number)
}

/// Take a service out of the trash; returns its number. Refused while its venue is deleted.
pub fn restore(conn: &Connection, service_id: &str) -> Result<i64> {
    let (number, venue, venue_deleted): (i64, String, Option<String>) = conn
        .query_row(
            "SELECT s.number, v.name, v.deleted_at FROM service s JOIN venue v ON v.id = s.venue_id WHERE s.id = ?1",
            [service_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?
        .map_or_else(|| invalid("Diesen Dienst gibt es nicht."), Ok)?;
    if venue_deleted.is_some() {
        return invalid(format!(
            "Der Ort „{venue}“ wurde gelöscht – bitte zuerst einen Ort mit diesem Namen wieder anlegen."
        ));
    }
    repo::update(conn, "service", service_id, values![("deleted_at", None::<String>)])?;
    Ok(number)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_rounds_like_python() {
        assert_eq!(percent(90_000, 100_000), 90);
        assert_eq!(percent(1, 8), 12); // 12.5 → 12 (half to even)
        assert_eq!(percent(3, 8), 38); // 37.5 → 38
        assert_eq!(percent(2, 3), 67);
        assert_eq!(LimitAction::parse("shift:abc"), Some(LimitAction::Shift("abc".into())));
        assert_eq!(LimitAction::parse("nix"), None);
    }
}
