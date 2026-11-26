//! Parsing and formatting of user input, identical to `dienstwerk/util.py` (same accepted forms, same German
//! messages). Dates are always German or ISO, times 24-hour.

use crate::types::{Cents, Date, TimeOfDay};

/// A rejected input; the message is shown to the user as is.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct InputError(pub String);

fn err(text: impl Into<String>) -> InputError {
    InputError(text.into())
}

fn digits(s: &str, min: usize, max: usize) -> Option<i32> {
    (s.len() >= min && s.len() <= max && s.bytes().all(|b| b.is_ascii_digit()))
        .then(|| s.parse().ok())
        .flatten()
}

fn make_date(text: &str, y: i32, m: i32, d: i32) -> Result<Date, InputError> {
    let (y, m, d) = (i16::try_from(y), i8::try_from(m), i8::try_from(d));
    match (y, m, d) {
        (Ok(y), Ok(m), Ok(d)) => {
            Date::from_ymd(y, m, d).ok_or_else(|| err(format!("„{text}“ ist kein existierendes Datum")))
        }
        _ => Err(err(format!("„{text}“ ist kein existierendes Datum"))),
    }
}

/// `6.1.2025`, `06.01.2025` or `2025-01-06`.
pub fn parse_date(text: &str) -> Result<Date, InputError> {
    let s = text.trim();
    let invalid = || err(format!("„{text}“ ist kein gültiges Datum (erwartet TT.MM.JJJJ)"));
    let parts: Vec<&str> = s.split('.').collect();
    if parts.len() == 3 {
        let (d, m, y) = (digits(parts[0], 1, 2), digits(parts[1], 1, 2), digits(parts[2], 4, 4));
        let (Some(d), Some(m), Some(y)) = (d, m, y) else {
            return Err(invalid());
        };
        return make_date(text, y, m, d);
    }
    let parts: Vec<&str> = s.split('-').collect();
    if parts.len() == 3 {
        let (y, m, d) = (digits(parts[0], 4, 4), digits(parts[1], 1, 2), digits(parts[2], 1, 2));
        let (Some(y), Some(m), Some(d)) = (y, m, d) else {
            return Err(invalid());
        };
        return make_date(text, y, m, d);
    }
    Err(invalid())
}

/// `9:30`, `09:30` or `9.30`.
pub fn parse_time(text: &str) -> Result<TimeOfDay, InputError> {
    let s = text.trim();
    let invalid = || err(format!("„{text}“ ist keine gültige Uhrzeit (erwartet HH:MM)"));
    let (h, m) = s.split_once(':').or_else(|| s.split_once('.')).ok_or_else(invalid)?;
    let (Some(h), Some(m)) = (digits(h, 1, 2), digits(m, 2, 2)) else {
        return Err(invalid());
    };
    if h > 23 || m > 59 {
        return Err(err(format!("„{text}“ ist keine gültige Uhrzeit")));
    }
    TimeOfDay::parse(&format!("{h:02}:{m:02}")).ok_or_else(invalid)
}

/// `20`, `20,00`, `20.00`, `20,-`, `€ 25`, `1.000,50` → cents.
pub fn parse_amount_cents(text: &str) -> Result<Cents, InputError> {
    let invalid = || err(format!("„{text}“ ist kein gültiger Betrag"));
    let lower = text.to_lowercase();
    let mut s: String = lower.replace('€', "").replace("euro", "").replace("eur", "");
    s.retain(|c| c != ' ' && c != '\u{a0}');
    for suffix in [",-", ".-", ",–", ",—"] {
        if let Some(stripped) = s.strip_suffix(suffix) {
            s = stripped.to_owned();
        }
    }
    if s.contains(',') {
        s = s.replace('.', "").replace(',', ".");
    }
    let (whole, frac) = s.split_once('.').unwrap_or((&s, ""));
    if whole.is_empty() && frac.is_empty() {
        return Err(invalid());
    }
    if !whole.bytes().all(|b| b.is_ascii_digit())
        || !frac.bytes().all(|b| b.is_ascii_digit())
        || s.matches('.').count() > 1
    {
        return Err(invalid());
    }
    let frac_trimmed = frac.trim_end_matches('0');
    if frac_trimmed.len() > 2 {
        return Err(err(format!("„{text}“ hat mehr als zwei Nachkommastellen")));
    }
    let euros: i64 = if whole.is_empty() {
        0
    } else {
        whole.parse().map_err(|_| invalid())?
    };
    let cents: i64 = format!("{frac_trimmed:0<2}").parse().map_err(|_| invalid())?;
    euros
        .checked_mul(100)
        .and_then(|e| e.checked_add(cents))
        .map(Cents)
        .ok_or_else(invalid)
}

const YES: [&str; 6] = ["ja", "j", "yes", "y", "x", "1"];
const NO: [&str; 5] = ["", "nein", "n", "no", "0"];

/// Empty/`nein` → (false, None); `ja`/`x` → (true, None); a date → (true, date).
pub fn parse_flag_or_date(text: &str) -> Result<(bool, Option<Date>), InputError> {
    let s = text.trim();
    let lower = s.to_lowercase();
    if NO.contains(&lower.as_str()) {
        return Ok((false, None));
    }
    if YES.contains(&lower.as_str()) {
        return Ok((true, None));
    }
    parse_date(s)
        .map(|d| (true, Some(d)))
        .map_err(|_| err(format!("„{text}“: erwartet leer, „ja“/„x“ oder ein Datum (TT.MM.JJJJ)")))
}

/// Like [`parse_date`], plus shorthand typed into forms: `6.1.` / `6.1` (current year), `6.1.25`.
pub fn parse_date_input(text: &str, today: Date) -> Result<Date, InputError> {
    let s = text.trim();
    let parts: Vec<&str> = s.split('.').collect();
    let short = match parts.as_slice() {
        [d, m] | [d, m, ""] => digits(d, 1, 2)
            .zip(digits(m, 1, 2))
            .map(|(d, m)| (d, m, i32::from(today.year()))),
        [d, m, y] if y.len() == 2 => digits(d, 1, 2)
            .zip(digits(m, 1, 2))
            .zip(digits(y, 2, 2))
            .map(|((d, m), y)| (d, m, 2000 + y)),
        _ => None,
    };
    match short {
        Some((d, m, y)) => parse_date(&format!("{d}.{m}.{y}")),
        None => parse_date(s),
    }
}

/// Like [`parse_time`], plus shorthand: `930` → 09:30, `18` → 18:00, `9h30`, `9 Uhr`.
pub fn parse_time_input(text: &str) -> Result<TimeOfDay, InputError> {
    let mut s = text.trim().to_lowercase().replace("uhr", "").trim().replace('h', ":");
    if s.len() >= 3 && s.len() <= 4 && s.bytes().all(|b| b.is_ascii_digit()) {
        s = format!("{}:{}", &s[..s.len() - 2], &s[s.len() - 2..]);
    } else if let Some(h) =
        digits(s.trim_end_matches(':'), 1, 2).filter(|_| s.trim_end_matches(':').len() + 1 >= s.len())
    {
        s = format!("{h}:00");
    }
    parse_time(&s).map_err(|_| {
        err(format!(
            "„{text}“ ist keine gültige Uhrzeit (erwartet HH:MM, 24-Stunden)"
        ))
    })
}

/// 2000 → `20,00` (no thousands separator, for CSV round trips).
pub fn fmt_amount_csv(cents: Cents) -> String {
    format!("{},{:02}", cents.0 / 100, (cents.0 % 100).abs())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn iso(d: Result<Date, InputError>) -> String {
        d.unwrap().iso()
    }

    #[test]
    fn dates() {
        for (text, expected) in [
            ("06.01.2025", "2025-01-06"),
            ("6.1.2025", "2025-01-06"),
            ("2025-01-06", "2025-01-06"),
            (" 29.02.2024 ", "2024-02-29"),
        ] {
            assert_eq!(iso(parse_date(text)), expected, "{text}");
        }
        for text in ["31.02.2025", "06.01.25", "6/1/2025", "", "gestern"] {
            assert!(parse_date(text).is_err(), "{text}");
        }
        assert_eq!(
            parse_date("31.02.2025").unwrap_err().0,
            "„31.02.2025“ ist kein existierendes Datum"
        );
    }

    #[test]
    fn times() {
        for (text, expected) in [
            ("9:30", "09:30"),
            ("09:30", "09:30"),
            ("9.30", "09:30"),
            ("18:00", "18:00"),
        ] {
            assert_eq!(parse_time(text).unwrap().text(), expected);
        }
        for text in ["24:00", "9:60", "930", "9 Uhr"] {
            assert!(parse_time(text).is_err(), "{text}");
        }
    }

    #[test]
    fn amounts() {
        for (text, cents) in [
            ("20", 2000),
            ("20,00", 2000),
            ("20.00", 2000),
            ("20,-", 2000),
            ("€ 25", 2500),
            ("25 €", 2500),
            ("0", 0),
            ("1.000,50", 100_050),
            ("12,5", 1250),
            ("25 EUR", 2500),
        ] {
            assert_eq!(parse_amount_cents(text), Ok(Cents(cents)), "{text}");
        }
        for text in ["-5", "20,001", "zwanzig", "NaN", "", "1.2.3"] {
            assert!(parse_amount_cents(text).is_err(), "{text}");
        }
        assert_eq!(
            parse_amount_cents("20,001").unwrap_err().0,
            "„20,001“ hat mehr als zwei Nachkommastellen"
        );
    }

    #[test]
    fn flags_or_dates() {
        assert_eq!(parse_flag_or_date(""), Ok((false, None)));
        assert_eq!(parse_flag_or_date("nein"), Ok((false, None)));
        assert_eq!(parse_flag_or_date("0"), Ok((false, None)));
        assert_eq!(parse_flag_or_date("x"), Ok((true, None)));
        assert_eq!(parse_flag_or_date("Ja"), Ok((true, None)));
        assert_eq!(
            parse_flag_or_date("12.02.2025").map(|(f, d)| (f, d.map(|d| d.iso()))),
            Ok((true, Some("2025-02-12".into())))
        );
        assert!(parse_flag_or_date("vielleicht").is_err());
    }

    #[test]
    fn shorthand_input() {
        let today = Date::from_ymd(2026, 11, 26).unwrap();
        assert_eq!(iso(parse_date_input("6.1.", today)), "2026-01-06");
        assert_eq!(iso(parse_date_input("6.1", today)), "2026-01-06");
        assert_eq!(iso(parse_date_input("6.1.25", today)), "2025-01-06");
        assert_eq!(iso(parse_date_input("06.01.2024", today)), "2024-01-06");
        for (text, expected) in [
            ("930", "09:30"),
            ("18", "18:00"),
            ("9h30", "09:30"),
            ("9 Uhr", "09:00"),
            ("1830", "18:30"),
            ("9:", "09:00"),
        ] {
            assert_eq!(parse_time_input(text).unwrap().text(), expected, "{text}");
        }
        assert!(parse_time_input("25").is_err());
    }
}
