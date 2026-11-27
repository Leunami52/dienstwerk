//! E-mail to a payer about requests (ROADMAP D-3): subject presets and a text built from placeholders. The
//! mail itself is written by the user's mail program (`mailto:`); attachments are added there by hand
//! (decision D8).

use rusqlite::{Connection, params_from_iter};

use super::{Result, form_rules, quarters, settings};
use crate::types::{Date, FormType};

/// Placeholders of subject and text, with their meaning (for the settings page).
pub const PLACEHOLDERS: [(&str, &str); 7] = [
    ("surname", "Familienname"),
    ("given_name", "Vorname"),
    ("payer_short", "Zahler (Kurzname)"),
    ("payer_name", "Zahler (voller Name)"),
    ("period", "Zeitraum, z. B. Q3/2026, Juli 2026 oder 12.06.2026"),
    ("year", "Jahr"),
    ("form", "Formular, z. B. Quartalsformular"),
];

/// The subject presets offered when nothing is stored (the first is the default).
pub const DEFAULT_SUBJECTS: [&str; 3] = [
    "{surname} - Freiwilligenpauschale - {payer_short} - {period}",
    "Freiwilligenpauschale {period} – {given_name} {surname}",
    "{form} {period} – {payer_name}",
];

pub const DEFAULT_BODY: &str = "Grüß Gott,\n\nanbei das {form} für {period} ({payer_name}).\n\n\
                                Mit freundlichen Grüßen\n{given_name} {surname}";

/// The values the placeholders stand for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MailContext {
    pub surname: String,
    pub given_name: String,
    pub payer_short: String,
    pub payer_name: String,
    pub period: String,
    pub year: String,
    pub form: String,
}

impl MailContext {
    fn value(&self, name: &str) -> Option<&str> {
        Some(match name {
            "surname" => &self.surname,
            "given_name" => &self.given_name,
            "payer_short" => &self.payer_short,
            "payer_name" => &self.payer_name,
            "period" => &self.period,
            "year" => &self.year,
            "form" => &self.form,
            _ => return None,
        })
    }

    /// Sample values for the examples on the settings page.
    pub fn sample(surname: &str, given_name: &str, payer_short: &str, payer_name: &str) -> MailContext {
        let or = |v: &str, d: &str| {
            if v.trim().is_empty() {
                d.to_owned()
            } else {
                v.to_owned()
            }
        };
        MailContext {
            surname: or(surname, "Muster"),
            given_name: or(given_name, "Maria"),
            payer_short: or(payer_short, "Eidenberg"),
            payer_name: or(payer_name, "Pfarrteilgemeinde Eidenberg"),
            period: "Q3/2026".to_owned(),
            year: "2026".to_owned(),
            form: form_rules::form_label(FormType::Quarter).to_owned(),
        }
    }
}

/// The text with every known `{placeholder}` replaced (unknown ones stay as typed).
pub fn render(pattern: &str, ctx: &MailContext) -> String {
    let mut out = String::with_capacity(pattern.len());
    let mut rest = pattern;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        if let Some((close, Some(value))) = after.find('}').map(|close| (close, ctx.value(&after[..close]))) {
            out.push_str(value);
            rest = &after[close + 1..];
        } else {
            out.push('{');
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

/// What is wrong with a pattern (unknown placeholder, unclosed brace), if anything.
pub fn check(pattern: &str) -> Option<String> {
    let mut rest = pattern;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else {
            return Some("Eine geschweifte Klammer „{“ ist nicht geschlossen.".to_owned());
        };
        let name = &after[..close];
        if !PLACEHOLDERS.iter().any(|(p, _)| *p == name) {
            return Some(format!("Unbekannter Platzhalter {{{name}}}."));
        }
        rest = &after[close + 1..];
    }
    None
}

/// The subject presets (stored, or the defaults) and the default one.
pub fn subjects(conn: &Connection) -> Result<(Vec<String>, String)> {
    let mut list = settings::get_list(conn, "mail.subjects")?;
    if list.is_empty() {
        list = DEFAULT_SUBJECTS.iter().map(|s| (*s).to_owned()).collect();
    }
    let chosen = settings::get_str(conn, "mail.subject")?;
    let chosen = if list.contains(&chosen) {
        chosen
    } else {
        list[0].clone()
    };
    Ok((list, chosen))
}

pub fn body(conn: &Connection) -> Result<String> {
    settings::get_str(conn, "mail.body")
}

/// Several values of the same kind: the distinct ones, in order, joined with `sep`.
fn distinct(values: impl IntoIterator<Item = String>, sep: &str) -> String {
    let mut seen: Vec<String> = Vec::new();
    for v in values {
        if !v.is_empty() && !seen.contains(&v) {
            seen.push(v);
        }
    }
    seen.join(sep)
}

/// A request as read for the mail (id, form type, period, file, payer id, short name, name, e-mail).
type RequestRow = (
    String,
    FormType,
    String,
    Option<String>,
    String,
    String,
    String,
    Option<String>,
);

/// Placeholder values for requests of one payer (the first request's payer counts), the payer's e-mail
/// addresses and the request files (relative to the data folder).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recipient {
    pub payer_id: String,
    pub email: Option<String>,
    pub context: MailContext,
    pub files: Vec<String>,
}

pub fn recipient(conn: &Connection, request_ids: &[String], surname: &str, given_name: &str) -> Result<Recipient> {
    let months = settings::get_list(conn, "form.month_names")?;
    let mut stmt = conn.prepare(
        "SELECT r.id, r.form_type, r.period, r.file_name, p.id, p.short_name, p.name, p.email \
         FROM pay_request r JOIN payer p ON p.id = r.payer_id WHERE r.id = ?1",
    )?;
    let mut rows: Vec<RequestRow> = Vec::new();
    for id in request_ids {
        rows.push(stmt.query_row([id], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
                r.get(7)?,
            ))
        })?);
    }
    let Some(first) = rows.first().cloned() else {
        return super::invalid("Keine Anforderung gewählt.".to_owned());
    };
    let mut periods = Vec::new();
    for (id, form_type, period, ..) in &rows {
        let (year, month) = (
            period.get(..4).unwrap_or(""),
            period.get(5..7).and_then(|m| m.parse::<usize>().ok()),
        );
        periods.push(match form_type {
            FormType::Quarter => quarters::quarter_label(
                year.parse().unwrap_or(0),
                u8::try_from((month.unwrap_or(1).max(1) - 1) / 3 + 1).unwrap_or(1),
            ),
            FormType::Month => format!(
                "{} {year}",
                month.and_then(|m| months.get(m - 1)).cloned().unwrap_or_default()
            ),
            FormType::TwoDay => {
                let mut dates = conn.prepare(
                    "SELECT DISTINCT s.date FROM request_item i JOIN service s ON s.id = i.service_id \
                     WHERE i.request_id = ?1 ORDER BY s.date",
                )?;
                let list: Vec<Date> = dates
                    .query_map(params_from_iter([id]), |r| r.get(0))?
                    .collect::<rusqlite::Result<_>>()?;
                distinct(list.iter().map(Date::german), " und ")
            }
        });
    }
    Ok(Recipient {
        payer_id: first.4.clone(),
        email: first.7.clone().filter(|e| !e.is_empty()),
        context: MailContext {
            surname: surname.to_owned(),
            given_name: given_name.to_owned(),
            payer_short: first.5.clone(),
            payer_name: first.6.clone(),
            period: distinct(periods, ", "),
            year: distinct(rows.iter().map(|r| r.2.get(..4).unwrap_or("").to_owned()), ", "),
            form: distinct(rows.iter().map(|r| form_rules::form_label(r.1).to_owned()), " und "),
        },
        files: rows.into_iter().filter_map(|r| r.3).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> MailContext {
        MailContext::sample("Muster", "", "", "")
    }

    #[test]
    fn renders_the_roadmap_example() {
        assert_eq!(
            render(DEFAULT_SUBJECTS[0], &ctx()),
            "Muster - Freiwilligenpauschale - Eidenberg - Q3/2026"
        );
        assert_eq!(render("{form} {year}", &ctx()), "Quartalsformular 2026");
    }

    #[test]
    fn unknown_placeholders_and_braces_stay() {
        assert_eq!(render("{nope} {surname} {", &ctx()), "{nope} Muster {");
        assert_eq!(
            check("{surname} {nope}"),
            Some("Unbekannter Platzhalter {nope}.".to_owned())
        );
        assert!(check("{surname").is_some());
        for p in DEFAULT_SUBJECTS {
            assert_eq!(check(p), None, "{p}");
        }
        assert_eq!(check(DEFAULT_BODY), None);
    }
}
