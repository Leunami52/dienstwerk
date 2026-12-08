//! Which form a service may go on (DESIGN.md §8.5; port of `domain/form_rules.py`).
//!
//! * **Not before the time frame has passed** – monthly form after its month, quarterly form after its quarter,
//!   two-day form once all of its services lie in the past. The option "in advance" lifts this, e.g. when a parish
//!   wants all forms before the year ends; such a request counts as *in advance* until its time frame has passed.
//! * **No overlapping time frames per venue** – every request (not voided) occupies the months it covers for
//!   every venue on it. Two requests of one venue collide when they share a month, except two-day forms among
//!   themselves; parts of one quarterly form belong together. A monthly (or two-day) form keeps the rest of the
//!   quarter on monthly forms; a two-day form keeps the rest of its month on two-day forms. The emergency
//!   option turns a collision into a warning.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::Connection;

use super::Result;
use super::quarters;
use crate::types::{Date, FormType, RequestStatus};

pub fn form_label(form_type: FormType) -> &'static str {
    match form_type {
        FormType::Month => "Monatsformular",
        FormType::Quarter => "Quartalsformular",
        FormType::TwoDay => "2-Tage-Formular",
    }
}

/// `YYYY-MM`.
pub type Month = String;

fn month_of(date: Date) -> Month {
    format!("{:04}-{:02}", date.year(), date.month())
}

fn period_year_quarter(period: &str) -> (i16, u8) {
    let year = period.get(..4).and_then(|y| y.parse().ok()).unwrap_or(0);
    let month: u8 = period.get(5..7).and_then(|m| m.parse().ok()).unwrap_or(1);
    (year, (month.max(1) - 1) / 3 + 1)
}

pub fn months_in_quarter(year: i16, quarter: u8) -> BTreeSet<Month> {
    let first = quarters::first_month(quarter);
    (first..first + 3).map(|m| format!("{year:04}-{m:02}")).collect()
}

/// Months a request occupies.
pub fn frame_months(form_type: FormType, period: &str, dates: &[Date]) -> BTreeSet<Month> {
    match form_type {
        FormType::Quarter => {
            let (y, q) = period_year_quarter(period);
            months_in_quarter(y, q)
        }
        FormType::TwoDay if !dates.is_empty() => dates.iter().map(|d| month_of(*d)).collect(),
        _ => BTreeSet::from([period.to_owned()]),
    }
}

/// Last day of the time frame; the form may be filled out from the day after.
pub fn frame_end(form_type: FormType, period: &str, dates: &[Date]) -> Option<Date> {
    match form_type {
        FormType::TwoDay => dates.iter().max().copied(),
        FormType::Quarter => {
            let (y, q) = period_year_quarter(period);
            quarters::quarter_bounds(y, q).map(|(_, end)| end)
        }
        FormType::Month => {
            let year: i16 = period.get(..4)?.parse().ok()?;
            let month: i8 = period.get(5..7)?.parse().ok()?;
            let next = if month == 12 {
                Date::from_ymd(year + 1, 1, 1)?
            } else {
                Date::from_ymd(year, month + 1, 1)?
            };
            next.add_days(-1)
        }
    }
}

pub fn available_from(form_type: FormType, period: &str, dates: &[Date]) -> Option<Date> {
    frame_end(form_type, period, dates)?.add_days(1)
}

/// The time frame hasn't passed yet: a request for it is (or would be) made in advance.
pub fn in_advance(form_type: FormType, period: &str, dates: &[Date], today: Date) -> bool {
    available_from(form_type, period, dates).is_some_and(|start| start > today)
}

pub fn frame_label(form_type: FormType, period: &str, dates: &[Date]) -> String {
    match form_type {
        FormType::Quarter => {
            let (y, q) = period_year_quarter(period);
            quarters::quarter_label(y, q)
        }
        FormType::TwoDay => {
            let set: BTreeSet<Date> = dates.iter().copied().collect();
            set.iter().map(Date::german).collect::<Vec<_>>().join(" + ")
        }
        FormType::Month => format!("{}/{}", period.get(5..7).unwrap_or(""), period.get(..4).unwrap_or("")),
    }
}

pub fn collide(type_a: FormType, months_a: &BTreeSet<Month>, type_b: FormType, months_b: &BTreeSet<Month>) -> bool {
    !months_a.is_disjoint(months_b) && (type_a != FormType::TwoDay || type_b != FormType::TwoDay)
}

/// One existing request, seen from one of its venues.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Occupied {
    pub request_id: String,
    pub number: i64,
    pub payer_id: String,
    pub form_type: FormType,
    pub period: String,
    pub part: Option<i64>,
    pub parts: Option<i64>,
    pub status: RequestStatus,
    pub venue_id: String,
    pub venue_name: String,
    pub months: BTreeSet<Month>,
    pub dates: Vec<Date>,
}

impl Occupied {
    pub fn label(&self) -> String {
        let mut text = format!(
            "Anforderung Nr. {} ({} {}",
            self.number,
            form_label(self.form_type),
            frame_label(self.form_type, &self.period, &self.dates)
        );
        if let (Some(part), Some(parts)) = (self.part, self.parts)
            && parts > 1
        {
            text = format!("{text}, Teil {part}/{parts}");
        }
        text + ")"
    }

    /// Two parts of one quarterly form.
    pub fn same_form_as(&self, other: &Occupied) -> bool {
        self.form_type == FormType::Quarter
            && other.form_type == FormType::Quarter
            && self.payer_id == other.payer_id
            && self.period == other.period
            && self.parts.is_some_and(|p| p > 0)
            && self.parts == other.parts
            && self.part != other.part
    }
}

/// Existing (not voided) requests per venue id.
pub type Occupancy = BTreeMap<String, Vec<Occupied>>;

pub fn occupancy(conn: &Connection) -> Result<Occupancy> {
    let mut stmt = conn.prepare(
        "SELECT r.id, r.number, r.payer_id, r.form_type, r.period, r.part, r.parts, r.status, s.venue_id, \
                v.name AS venue_name, group_concat(s.date) AS dates \
         FROM pay_request r JOIN request_item i ON i.request_id = r.id JOIN service s ON s.id = i.service_id \
         JOIN venue v ON v.id = s.venue_id \
         WHERE r.deleted_at IS NULL AND r.status != 'void' \
         GROUP BY r.id, s.venue_id ORDER BY r.number",
    )?;
    let mut result: Occupancy = BTreeMap::new();
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, FormType>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, Option<i64>>(5)?,
            r.get::<_, Option<i64>>(6)?,
            r.get::<_, RequestStatus>(7)?,
            r.get::<_, String>(8)?,
            r.get::<_, String>(9)?,
            r.get::<_, String>(10)?,
        ))
    })?;
    for row in rows {
        let (request_id, number, payer_id, form_type, period, part, parts, status, venue_id, venue_name, dates) = row?;
        let dates: Vec<Date> = dates
            .split(',')
            .filter_map(Date::parse_iso)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let months = frame_months(form_type, &period, &dates);
        result.entry(venue_id.clone()).or_default().push(Occupied {
            request_id,
            number,
            payer_id,
            form_type,
            period,
            part,
            parts,
            status,
            venue_id,
            venue_name,
            months,
            dates,
        });
    }
    Ok(result)
}

pub fn colliding<'a>(
    occ: &'a Occupancy,
    venue_id: &str,
    form_type: FormType,
    months: &BTreeSet<Month>,
) -> Vec<&'a Occupied> {
    occ.get(venue_id).map_or_else(Vec::new, |list| {
        list.iter()
            .filter(|o| collide(form_type, months, o.form_type, &o.months))
            .collect()
    })
}

/// How the form type is chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Auto,
    Fixed(FormType),
}

impl Mode {
    pub fn parse(text: &str) -> Option<Mode> {
        match text {
            "auto" => Some(Mode::Auto),
            other => FormType::parse(other).map(Mode::Fixed),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Auto => "auto",
            Mode::Fixed(t) => t.as_str(),
        }
    }
}

/// Rules the user chose to lift.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Exceptions {
    /// "Notfall": services already requested, and overlapping time frames (with a warning).
    pub emergency: bool,
    /// "Im Voraus": time frames that haven't passed yet.
    pub advance: bool,
}

/// The form a service goes on – or why it can't be requested (now).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub form_type: FormType,
    /// `YYYY-MM` (quarter: its first month).
    pub period: String,
    pub blocked: Option<String>,
    /// Collision accepted in emergency mode.
    pub warning: Option<String>,
    /// Set while the time frame hasn't passed yet: blocked because of that, or requested in advance.
    pub available_on: Option<Date>,
}

fn period_for(form_type: FormType, date: Date) -> String {
    if form_type == FormType::Quarter {
        let (y, q) = quarters::quarter_of(date);
        format!("{y:04}-{:02}", quarters::first_month(q))
    } else {
        month_of(date)
    }
}

/// A form type forced by existing requests of the venue: two-day forms in the month, monthly forms in the quarter.
fn locked_type(occ: &Occupancy, venue_id: &str, date: Date) -> Option<FormType> {
    let month = month_of(date);
    let (y, q) = quarters::quarter_of(date);
    let q_months = months_in_quarter(y, q);
    let existing = occ.get(venue_id)?;
    if existing
        .iter()
        .any(|o| o.form_type == FormType::TwoDay && o.months.contains(&month))
    {
        return Some(FormType::TwoDay);
    }
    if existing
        .iter()
        .any(|o| matches!(o.form_type, FormType::Month | FormType::TwoDay) && !o.months.is_disjoint(&q_months))
    {
        return Some(FormType::Month);
    }
    None
}

/// The form a service of this date and venue goes on. In advance, "automatic" prefers the quarterly form for
/// quarters still running, too.
pub fn choose(occ: &Occupancy, date: Date, venue_id: &str, mode: Mode, exceptions: Exceptions, today: Date) -> Choice {
    let form_type = match mode {
        Mode::Fixed(t) => t,
        Mode::Auto => locked_type(occ, venue_id, date).unwrap_or_else(|| {
            let (y, q) = quarters::quarter_of(date);
            if exceptions.advance || quarters::is_finished(y, q, today) {
                FormType::Quarter
            } else {
                FormType::Month
            }
        }),
    };
    let period = period_for(form_type, date);
    let dates: Vec<Date> = if form_type == FormType::TwoDay {
        vec![date]
    } else {
        Vec::new()
    };
    let mut choice = Choice {
        form_type,
        period: period.clone(),
        blocked: None,
        warning: None,
        available_on: None,
    };
    if let Some(start) = available_from(form_type, &period, &dates)
        && start > today
    {
        choice.available_on = Some(start);
        if !exceptions.advance {
            let what = match form_type {
                FormType::Month => "der Monat",
                FormType::Quarter => "das Quartal",
                FormType::TwoDay => "der Diensttag",
            };
            choice.blocked = Some(format!(
                "{} erst ab {} – {what} ist noch nicht vorbei.",
                form_label(form_type),
                start.german()
            ));
            return choice;
        }
    }
    let hits = colliding(occ, venue_id, form_type, &frame_months(form_type, &period, &dates));
    if let Some(first) = hits.first() {
        let text = format!(
            "Überschneidung bei {}: {} {} überschneidet sich mit {}.",
            first.venue_name,
            form_label(form_type),
            frame_label(form_type, &period, &dates),
            hits.iter().map(|h| h.label()).collect::<Vec<_>>().join(", ")
        );
        if exceptions.emergency {
            choice.warning = Some(text);
        } else {
            choice.blocked =
                Some(text + " Für einen Ersatz die Notfall-Option verwenden oder die alte Anforderung verwerfen.");
        }
    }
    choice
}

/// Pairs of existing requests whose time frames collide for a venue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Overlap {
    pub venue_name: String,
    pub a: Occupied,
    pub b: Occupied,
}

impl Overlap {
    pub fn text(&self) -> String {
        format!(
            "{}: {} überschneidet sich mit {}.",
            self.venue_name,
            self.a.label(),
            self.b.label()
        )
    }
}

pub fn overlaps(conn: &Connection) -> Result<Vec<Overlap>> {
    let mut found = Vec::new();
    for entries in occupancy(conn)?.values() {
        for (i, a) in entries.iter().enumerate() {
            for b in &entries[i + 1..] {
                if collide(a.form_type, &a.months, b.form_type, &b.months) && !a.same_form_as(b) {
                    found.push(Overlap {
                        venue_name: a.venue_name.clone(),
                        a: a.clone(),
                        b: b.clone(),
                    });
                }
            }
        }
    }
    Ok(found)
}
