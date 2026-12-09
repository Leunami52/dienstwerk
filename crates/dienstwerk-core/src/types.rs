//! Value types shared by all modules: money, timestamps, ids and the fixed vocabularies of the schema.
//!
//! Every enum maps to exactly the text the Python version stores; an unknown value read from a database is an
//! error (never a panic and never silently replaced).

use std::fmt;

use rusqlite::types::{FromSql, FromSqlError, FromSqlResult, ToSql, ToSqlOutput, ValueRef};

// ---------------------------------------------------------------- money

/// An amount of money in euro cents. Never a float.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Cents(pub i64);

impl Cents {
    pub const ZERO: Cents = Cents(0);

    pub fn checked_add(self, other: Cents) -> Option<Cents> {
        self.0.checked_add(other.0).map(Cents)
    }

    pub fn checked_sub(self, other: Cents) -> Option<Cents> {
        self.0.checked_sub(other.0).map(Cents)
    }

    /// Sum, or `None` on overflow.
    pub fn sum<I: IntoIterator<Item = Cents>>(items: I) -> Option<Cents> {
        items.into_iter().try_fold(Cents::ZERO, Cents::checked_add)
    }
}

impl fmt::Display for Cents {
    /// German notation as in the Python version: `1.234,50 €`, `-5,00 €`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sign = if self.0 < 0 { "-" } else { "" };
        let abs = self.0.unsigned_abs();
        let euros = (abs / 100).to_string();
        let mut grouped = String::new();
        for (i, ch) in euros.chars().enumerate() {
            if i > 0 && (euros.len() - i).is_multiple_of(3) {
                grouped.push('.');
            }
            grouped.push(ch);
        }
        write!(f, "{sign}{grouped},{:02} €", abs % 100)
    }
}

impl FromSql for Cents {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        i64::column_result(value).map(Cents)
    }
}

impl ToSql for Cents {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        Ok(ToSqlOutput::from(self.0))
    }
}

// ---------------------------------------------------------------- ids and timestamps

/// New row id: time-ordered `UUIDv7`, as the Python version writes (from Python 3.14 on).
pub fn new_id() -> String {
    uuid::Uuid::now_v7().to_string()
}

/// A UTC timestamp exactly as stored by the Python version: `2026-11-26T20:48:03.123Z`.
///
/// Kept as the stored text: timestamps are only compared, ordered and copied, and the text must survive a round
/// trip byte for byte (the merge compares rows).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Timestamp(String);

impl Timestamp {
    pub fn now() -> Timestamp {
        Timestamp(jiff::Timestamp::now().strftime("%Y-%m-%dT%H:%M:%S%.3fZ").to_string())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The day of this moment on this computer's clock (`None` when the stored text is unreadable).
    pub fn local_date(&self) -> Option<Date> {
        let t: jiff::Timestamp = self.0.parse().ok()?;
        Some(Date(t.to_zoned_datetime(jiff::tz::TimeZone::system()).date()))
    }

    /// Wrap a stored value (no validation: older data may use other precisions).
    pub fn from_stored(text: impl Into<String>) -> Timestamp {
        Timestamp(text.into())
    }
}

impl fmt::Display for Timestamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromSql for Timestamp {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        String::column_result(value).map(Timestamp)
    }
}

impl ToSql for Timestamp {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        Ok(ToSqlOutput::from(self.0.as_str()))
    }
}

// ---------------------------------------------------------------- dates and times

/// A calendar date stored as ISO text (`2026-11-26`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Date(pub jiff::civil::Date);

impl Date {
    /// Strictly `YYYY-MM-DD` (as the Python version validates it); anything else is `None`.
    pub fn parse_iso(text: &str) -> Option<Date> {
        let bytes = text.as_bytes();
        let shape_ok = bytes.len() == 10
            && bytes[4] == b'-'
            && bytes[7] == b'-'
            && bytes
                .iter()
                .enumerate()
                .all(|(i, b)| i == 4 || i == 7 || b.is_ascii_digit());
        if !shape_ok {
            return None;
        }
        jiff::civil::Date::strptime("%Y-%m-%d", text).ok().map(Date)
    }

    pub fn iso(&self) -> String {
        self.0.strftime("%Y-%m-%d").to_string()
    }

    /// Today in the computer's local time zone (like Python's `date.today()`).
    pub fn today() -> Date {
        Date(
            jiff::Timestamp::now()
                .to_zoned_datetime(jiff::tz::TimeZone::system())
                .date(),
        )
    }

    /// German display form `26.11.2026`.
    pub fn german(&self) -> String {
        self.0.strftime("%d.%m.%Y").to_string()
    }
}

impl FromSql for Date {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        let text = value.as_str()?;
        Date::parse_iso(text).ok_or_else(|| FromSqlError::Other(format!("ungültiges Datum {text:?}").into()))
    }
}

impl ToSql for Date {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        Ok(ToSqlOutput::from(self.iso()))
    }
}

/// A time of day stored as `HH:MM` (24 h).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TimeOfDay(pub jiff::civil::Time);

impl TimeOfDay {
    /// Strictly `HH:MM`, 24 h.
    pub fn parse(text: &str) -> Option<TimeOfDay> {
        let bytes = text.as_bytes();
        let shape_ok =
            bytes.len() == 5 && bytes[2] == b':' && bytes.iter().enumerate().all(|(i, b)| i == 2 || b.is_ascii_digit());
        if !shape_ok {
            return None;
        }
        jiff::civil::Time::strptime("%H:%M", text).ok().map(TimeOfDay)
    }

    pub fn text(&self) -> String {
        self.0.strftime("%H:%M").to_string()
    }
}

impl FromSql for TimeOfDay {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        let text = value.as_str()?;
        TimeOfDay::parse(text).ok_or_else(|| FromSqlError::Other(format!("ungültige Uhrzeit {text:?}").into()))
    }
}

impl ToSql for TimeOfDay {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        Ok(ToSqlOutput::from(self.text()))
    }
}

// ---------------------------------------------------------------- vocabularies

macro_rules! vocabulary {
    ($(#[$meta:meta])* $name:ident { $($variant:ident = $text:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum $name { $($variant),+ }

        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$variant),+];

            /// The text stored in the database.
            pub fn as_str(self) -> &'static str {
                match self { $($name::$variant => $text),+ }
            }

            pub fn parse(text: &str) -> Option<$name> {
                match text { $($text => Some($name::$variant),)+ _ => None }
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl FromSql for $name {
            fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
                let text = value.as_str()?;
                $name::parse(text).ok_or_else(|| {
                    FromSqlError::Other(format!(concat!("unbekannter Wert {:?} für ", stringify!($name)), text).into())
                })
            }
        }

        impl ToSql for $name {
            fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
                Ok(ToSqlOutput::from(self.as_str()))
            }
        }
    };
}

vocabulary!(
    /// How a service is paid: through the request form (counts towards the limits) or in cash without it.
    Settlement { Form = "form", Cash = "cash" }
);
vocabulary!(
    /// Derived status of a service (view `v_service`).
    ServiceStatus { Settled = "settled", Paid = "paid", Requested = "requested", Draft = "draft", Open = "open" }
);
vocabulary!(PaymentMethod { Transfer = "transfer", Cash = "cash", Unknown = "unknown" });
vocabulary!(PaymentOrigin { Manual = "manual", Imported = "imported" });
vocabulary!(RequestStatus { Draft = "draft", Submitted = "submitted", Void = "void" });
vocabulary!(RequestOrigin { Generated = "generated", Manual = "manual", Imported = "imported" });
vocabulary!(
    /// The official form a request was made with.
    FormType { Month = "month", Quarter = "quarter", TwoDay = "twoday" }
);
vocabulary!(CheckoutKind { Full = "full", Delta = "delta", Combined = "combined" });
vocabulary!(CheckoutChange { New = "new", Changed = "changed", Removed = "removed", Unchanged = "unchanged" });

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn money_in_german_notation() {
        assert_eq!(Cents(2000).to_string(), "20,00 €");
        assert_eq!(Cents(5).to_string(), "0,05 €");
        assert_eq!(Cents(123_450).to_string(), "1.234,50 €");
        assert_eq!(Cents(100_000_000).to_string(), "1.000.000,00 €");
        assert_eq!(Cents(-500).to_string(), "-5,00 €");
        assert_eq!(Cents::sum([Cents(1), Cents(2)]), Some(Cents(3)));
        assert_eq!(Cents::sum([Cents(i64::MAX), Cents(1)]), None);
    }

    #[test]
    fn timestamps_and_ids_look_like_pythons() {
        let ts = Timestamp::now();
        let text = ts.as_str();
        assert_eq!(text.len(), 24, "{text}");
        assert!(text.ends_with('Z') && text.as_bytes()[10] == b'T' && text.as_bytes()[19] == b'.');
        let id = new_id();
        assert_eq!(id.len(), 36);
        assert_eq!(&id[14..15], "7", "UUIDv7: {id}");
        assert!(new_id() > id || new_id() != id);
    }

    #[test]
    fn dates_and_times_are_strict() {
        assert_eq!(
            Date::parse_iso("2026-11-26").map(|d| d.german()),
            Some("26.11.2026".into())
        );
        assert_eq!(Date::parse_iso("2026-2-3"), None);
        assert_eq!(Date::parse_iso("2026-02-30"), None);
        assert_eq!(TimeOfDay::parse("09:30").map(|t| t.text()), Some("09:30".into()));
        assert_eq!(TimeOfDay::parse("9:30"), None);
        assert_eq!(TimeOfDay::parse("24:00"), None);
    }

    #[test]
    fn vocabularies_round_trip() {
        for f in FormType::ALL {
            assert_eq!(FormType::parse(f.as_str()), Some(*f));
        }
        assert_eq!(FormType::TwoDay.as_str(), "twoday");
        assert_eq!(ServiceStatus::parse("requested"), Some(ServiceStatus::Requested));
        assert_eq!(Settlement::parse("bar"), None);
    }

    #[test]
    fn unknown_stored_values_are_errors() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        let bad: rusqlite::Result<FormType> = conn.query_row("SELECT 'weekly'", [], |r| r.get(0));
        assert!(bad.is_err());
        let bad: rusqlite::Result<Date> = conn.query_row("SELECT '26.11.2026'", [], |r| r.get(0));
        assert!(bad.is_err());
        let good: Date = conn.query_row("SELECT '2026-11-26'", [], |r| r.get(0)).unwrap();
        assert_eq!(good.iso(), "2026-11-26");
    }
}

// ---------------------------------------------------------------- conversions into generic SQL values (repo)

impl From<Cents> for rusqlite::types::Value {
    fn from(c: Cents) -> Self {
        rusqlite::types::Value::Integer(c.0)
    }
}

impl From<Date> for rusqlite::types::Value {
    fn from(d: Date) -> Self {
        rusqlite::types::Value::Text(d.iso())
    }
}

impl From<TimeOfDay> for rusqlite::types::Value {
    fn from(t: TimeOfDay) -> Self {
        rusqlite::types::Value::Text(t.text())
    }
}

impl From<Timestamp> for rusqlite::types::Value {
    fn from(t: Timestamp) -> Self {
        rusqlite::types::Value::Text(t.0)
    }
}

macro_rules! vocabulary_into_value {
    ($($name:ident),+) => {$(
        impl From<$name> for rusqlite::types::Value {
            fn from(v: $name) -> Self {
                rusqlite::types::Value::Text(v.as_str().to_owned())
            }
        }
    )+};
}
vocabulary_into_value!(
    Settlement,
    ServiceStatus,
    PaymentMethod,
    PaymentOrigin,
    RequestStatus,
    RequestOrigin,
    FormType,
    CheckoutKind,
    CheckoutChange
);

impl Date {
    /// Today in local civil time is not available without a time-zone database; Dienstwerk uses the date of
    /// the computer's clock in UTC+local offset as reported by the system (see `today`).
    pub fn from_ymd(year: i16, month: i8, day: i8) -> Option<Date> {
        jiff::civil::Date::new(year, month, day).ok().map(Date)
    }

    pub fn year(&self) -> i16 {
        self.0.year()
    }

    pub fn month(&self) -> i8 {
        self.0.month()
    }

    pub fn day(&self) -> i8 {
        self.0.day()
    }

    /// The day before / after.
    pub fn add_days(&self, days: i32) -> Option<Date> {
        self.0.checked_add(jiff::Span::new().days(days)).ok().map(Date)
    }

    /// Monday = 0 … Sunday = 6 (as Python's `weekday()`).
    pub fn weekday_index(&self) -> usize {
        usize::try_from(self.0.weekday().to_monday_zero_offset()).unwrap_or(0)
    }
}
