//! File names of generated forms – one pattern per form type (settings `form.filename_month/_quarter/_twoday`).

use std::collections::BTreeMap;

use crate::types::FormType;

pub fn setting_key(form_type: FormType) -> &'static str {
    match form_type {
        FormType::Month => "form.filename_month",
        FormType::Quarter => "form.filename_quarter",
        FormType::TwoDay => "form.filename_twoday",
    }
}

const COMMON: [(&str, &str); 4] = [
    ("surname", "Familienname"),
    ("given_name", "Vorname"),
    ("payer_short", "Zahler (Kurzname)"),
    ("year", "Jahr"),
];

/// Placeholders of a form type with their description (in display order).
pub fn placeholders(form_type: FormType) -> Vec<(&'static str, &'static str)> {
    let extra: &[(&str, &str)] = match form_type {
        FormType::Month => &[("mon", "Monat Jän…Dez"), ("month", "Monat 01…12")],
        FormType::Quarter => &[
            ("quarter", "Q1…Q4"),
            ("part", "„_Teil1“ … (leer, wenn nur ein Formular)"),
        ],
        FormType::TwoDay => &[
            ("dates", "Datum bzw. „Datum+Datum“"),
            ("date1", "erstes Datum"),
            ("date2", "zweites Datum (oder leer)"),
            ("seq", "laufende Nummer 2T01 …"),
            ("mon", "Monat Jän…Dez"),
            ("month", "Monat 01…12"),
        ],
    };
    COMMON.iter().chain(extra).copied().collect()
}

/// Placeholder names used in a pattern (Python `str.format` syntax: `{name}`, `{{`/`}}` escapes).
fn parse(pattern: &str) -> Result<Vec<Segment<'_>>, ()> {
    let mut out = Vec::new();
    let mut rest = pattern;
    let mut literal = String::new();
    while let Some(c) = rest.chars().next() {
        match c {
            '{' if rest.starts_with("{{") => {
                literal.push('{');
                rest = &rest[2..];
            }
            '}' if rest.starts_with("}}") => {
                literal.push('}');
                rest = &rest[2..];
            }
            '{' => {
                let end = rest.find('}').ok_or(())?;
                let name = &rest[1..end];
                if name.contains('{') {
                    return Err(());
                }
                if !literal.is_empty() {
                    out.push(Segment::Text(std::mem::take(&mut literal)));
                }
                out.push(Segment::Field(name));
                rest = &rest[end + 1..];
            }
            '}' => return Err(()),
            _ => {
                literal.push(c);
                rest = &rest[c.len_utf8()..];
            }
        }
    }
    if !literal.is_empty() {
        out.push(Segment::Text(literal));
    }
    Ok(out)
}

enum Segment<'a> {
    Text(String),
    Field(&'a str),
}

fn is_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_alphabetic() || c == '_') && chars.all(|c| c.is_alphanumeric() || c == '_')
}

/// Error message for an unusable pattern, else `None`.
pub fn validate(form_type: FormType, pattern: &str) -> Option<String> {
    if !pattern.to_lowercase().ends_with(".xlsx") {
        return Some("Der Dateiname muss auf .xlsx enden.".into());
    }
    let Ok(segments) = parse(pattern) else {
        return Some("Ungültiges Muster (geschweifte Klammern prüfen).".into());
    };
    let used: Vec<&str> = segments
        .iter()
        .filter_map(|s| if let Segment::Field(n) = s { Some(*n) } else { None })
        .collect();
    if used.iter().any(|n| !is_identifier(n)) {
        return Some("Platzhalter brauchen einen Namen, z. B. {year}.".into());
    }
    let known: Vec<&str> = placeholders(form_type).into_iter().map(|(n, _)| n).collect();
    let mut unknown: Vec<String> = used
        .iter()
        .filter(|n| !known.contains(n))
        .map(|n| format!("{{{n}}}"))
        .collect();
    unknown.sort();
    unknown.dedup();
    (!unknown.is_empty()).then(|| format!("Unbekannte Platzhalter: {}", unknown.join(", ")))
}

const UNSAFE: [char; 9] = ['/', '\\', ':', '*', '?', '"', '<', '>', '|'];

/// The file name (without folder), made safe for every file system. A quarterly form split into parts always
/// gets `_Teil<n>`, even if the pattern lacks `{part}`.
pub fn render(form_type: FormType, pattern: &str, values: &BTreeMap<&str, String>) -> String {
    let known: Vec<&str> = placeholders(form_type).into_iter().map(|(n, _)| n).collect();
    let mut name: String = match parse(pattern) {
        Ok(segments) => segments
            .iter()
            .map(|s| match s {
                Segment::Text(t) => t.clone(),
                Segment::Field(f) if known.contains(f) => values.get(f).cloned().unwrap_or_default(),
                Segment::Field(_) => String::new(),
            })
            .collect(),
        Err(()) => pattern.to_owned(),
    };
    let part = values.get("part").filter(|p| !p.is_empty());
    if form_type == FormType::Quarter
        && let Some(part) = part
        && !pattern.contains("{part}")
    {
        let stem = if name.to_lowercase().ends_with(".xlsx") {
            name[..name.len() - 5].to_owned()
        } else {
            name.clone()
        };
        name = format!("{stem}{part}.xlsx");
    }
    let name: String = name
        .chars()
        .map(|c| if UNSAFE.contains(&c) || c.is_control() { '-' } else { c })
        .collect();
    let name = name.trim().to_owned();
    if name.is_empty() || name.to_lowercase() == ".xlsx" {
        return "Anforderung.xlsx".into();
    }
    if name.to_lowercase().ends_with(".xlsx") {
        name
    } else {
        name + ".xlsx"
    }
}

/// The example shown under each field in the settings.
pub fn example(form_type: FormType, pattern: &str, surname: &str, given_name: &str, payer_short: &str) -> String {
    let mut values: BTreeMap<&str, String> = BTreeMap::new();
    values.insert("surname", if surname.is_empty() { "Muster" } else { surname }.into());
    values.insert(
        "given_name",
        if given_name.is_empty() { "Maria" } else { given_name }.into(),
    );
    values.insert("payer_short", payer_short.into());
    values.insert("year", "2026".into());
    let extra: &[(&str, &str)] = match form_type {
        FormType::Month => &[("mon", "Jul"), ("month", "07")],
        FormType::Quarter => &[("quarter", "Q3"), ("part", "")],
        FormType::TwoDay => &[
            ("dates", "07.06.2026+12.06.2026"),
            ("date1", "07.06.2026"),
            ("date2", "12.06.2026"),
            ("seq", "2T01"),
            ("mon", "Jun"),
            ("month", "06"),
        ],
    };
    for (k, v) in extra {
        values.insert(k, (*v).into());
    }
    render(form_type, pattern, &values)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validation_like_python() {
        for (t, pattern, error) in [
            (FormType::Month, "{surname}.pdf", "auf .xlsx enden"),
            (FormType::Month, "{surname.xlsx", "geschweifte Klammern"),
            (FormType::Month, "{}.xlsx", "brauchen einen Namen"),
            (FormType::Month, "{quarter}.xlsx", "Unbekannte Platzhalter: {quarter}"),
            (FormType::Quarter, "{mon}.xlsx", "Unbekannte Platzhalter: {mon}"),
            (FormType::TwoDay, "{part}.xlsx", "Unbekannte Platzhalter: {part}"),
        ] {
            assert!(validate(t, pattern).unwrap().contains(error), "{pattern}");
        }
        assert_eq!(
            validate(FormType::Month, "{surname}_{payer_short}_{year}_{mon}.xlsx"),
            None
        );
    }

    #[test]
    fn examples_and_safety() {
        assert_eq!(
            example(
                FormType::Month,
                "{surname}_{payer_short}_{year}_{mon}.xlsx",
                "",
                "",
                "Eidenberg"
            ),
            "Muster_Eidenberg_2026_Jul.xlsx"
        );
        assert_eq!(
            example(
                FormType::TwoDay,
                "{surname}_{payer_short}_{dates}_{seq}.xlsx",
                "Muster",
                "",
                "Eidenberg"
            ),
            "Muster_Eidenberg_07.06.2026+12.06.2026_2T01.xlsx"
        );
        let values = BTreeMap::from([("payer_short", "A:B".to_owned()), ("mon", "Jän".to_owned())]);
        assert_eq!(
            render(FormType::Month, "{payer_short}/{mon}.xlsx", &values),
            "A-B-Jän.xlsx"
        );
        let parts = BTreeMap::from([
            ("payer_short", "E".to_owned()),
            ("quarter", "Q2".to_owned()),
            ("part", "_Teil1".to_owned()),
        ]);
        assert_eq!(
            render(FormType::Quarter, "{payer_short} {quarter}.xlsx", &parts),
            "E Q2_Teil1.xlsx"
        );
    }
}
