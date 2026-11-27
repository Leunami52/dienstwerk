//! Personal data for the request form (port of `dienstwerk/profile.py`). Stored per device in `profile.toml`
//! in the configuration folder, never synced; the file is readable by both versions.

use std::fmt::Write as _;
use std::io;
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;

use crate::fsutil::atomic_write;
use crate::types::PaymentMethod;

const HEADER: &str = "Dienstwerk – persönliche Daten (nur auf diesem Gerät, wird nicht synchronisiert)";
const SVNR_WEIGHTS: [u32; 10] = [3, 7, 9, 0, 5, 8, 4, 2, 1, 6];

#[allow(clippy::expect_used)] // literal patterns, exercised by the tests
fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("literal regular expression")
}

static WHITESPACE: LazyLock<Regex> = LazyLock::new(|| re(r"\s+"));
static IBAN_SHAPE: LazyLock<Regex> = LazyLock::new(|| re(r"^[A-Z]{2}[0-9]{2}[A-Z0-9]{10,30}$"));
static GERMAN_DATE: LazyLock<Regex> = LazyLock::new(|| re(r"^([0-9]{1,2})\.([0-9]{1,2})\.([0-9]{4})$"));

/// The personal data of one person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    pub surname: String,
    pub given_name: String,
    pub svnr: String,
    /// As printed on the form: TT.MM.JJJJ.
    pub birth_date: String,
    pub address: String,
    pub iban: String,
    pub bic: String,
    pub payment_method: PaymentMethod,
    /// Empty = "Vorname Familienname".
    pub signature_name: String,
}

impl Default for Profile {
    fn default() -> Self {
        Profile {
            surname: String::new(),
            given_name: String::new(),
            svnr: String::new(),
            birth_date: String::new(),
            address: String::new(),
            iban: String::new(),
            bic: String::new(),
            payment_method: PaymentMethod::Transfer,
            signature_name: String::new(),
        }
    }
}

/// German field labels (for messages about missing data).
pub fn label(field: &str) -> &'static str {
    match field {
        "surname" => "Familienname",
        "given_name" => "Vorname",
        "svnr" => "Sozialversicherungsnummer",
        "birth_date" => "Geburtsdatum",
        "address" => "Wohnanschrift",
        "iban" => "IBAN",
        "bic" => "BIC",
        "payment_method" => "Zahlungsart",
        "signature_name" => "Name für das Unterschriftsfeld",
        _ => "",
    }
}

impl Profile {
    /// "Familien- und Vorname" as on the form.
    pub fn form_name(&self) -> String {
        format!("{} {}", self.surname, self.given_name).trim().to_owned()
    }

    pub fn signature(&self) -> String {
        if self.signature_name.is_empty() {
            format!("{} {}", self.given_name, self.surname).trim().to_owned()
        } else {
            self.signature_name.clone()
        }
    }

    fn fields(&self) -> [(&'static str, &str); 9] {
        [
            ("surname", &self.surname),
            ("given_name", &self.given_name),
            ("svnr", &self.svnr),
            ("birth_date", &self.birth_date),
            ("address", &self.address),
            ("iban", &self.iban),
            ("bic", &self.bic),
            ("payment_method", self.payment_method.as_str()),
            ("signature_name", &self.signature_name),
        ]
    }

    /// Labels of the fields still needed for a form paid by `method` (default: the profile's own).
    pub fn missing_fields(&self, method: Option<PaymentMethod>) -> Vec<&'static str> {
        let mut missing: Vec<&'static str> = self
            .fields()
            .into_iter()
            .take(5)
            .filter(|(_, v)| v.trim().is_empty())
            .map(|(k, _)| label(k))
            .collect();
        if method.unwrap_or(self.payment_method) == PaymentMethod::Transfer && self.iban.trim().is_empty() {
            missing.push(label("iban"));
        }
        missing
    }
}

/// The profile form as typed by the user (all fields text).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProfileInput {
    pub surname: String,
    pub given_name: String,
    pub svnr: String,
    pub birth_date: String,
    pub address: String,
    pub iban: String,
    pub bic: String,
    pub payment_method: String,
    pub signature_name: String,
}

/// Check and normalise typed personal data (port of `save_profile_view` in the 1.x web interface): the birth
/// date as TT.MM.JJJJ, the IBAN checked and grouped, the BIC upper case. Returns the profile, or field → German
/// error message.
pub fn from_input(input: &ProfileInput) -> Result<Profile, std::collections::BTreeMap<&'static str, String>> {
    let mut errors = std::collections::BTreeMap::new();
    let t = |s: &str| s.trim().to_owned();
    let mut birth_date = t(&input.birth_date);
    if !birth_date.is_empty() {
        match crate::input::parse_date(&birth_date) {
            Ok(d) => birth_date = d.german(),
            Err(e) => {
                errors.insert("birth_date", e.to_string());
            }
        }
    }
    let mut iban = t(&input.iban);
    if !iban.is_empty() {
        if iban_valid(&iban) {
            iban = normalize_iban(&iban);
        } else {
            errors.insert(
                "iban",
                "Diese IBAN ist ungültig (Prüfsumme stimmt nicht) – Tippfehler?".to_owned(),
            );
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    Ok(Profile {
        surname: t(&input.surname),
        given_name: t(&input.given_name),
        svnr: t(&input.svnr),
        birth_date,
        address: t(&input.address),
        iban,
        bic: t(&input.bic).replace(' ', "").to_uppercase(),
        payment_method: if input.payment_method.trim() == "cash" {
            PaymentMethod::Cash
        } else {
            PaymentMethod::Transfer
        },
        signature_name: t(&input.signature_name),
    })
}

/// Read a profile file (a missing file is an empty profile; unknown keys are ignored).
pub fn load(path: &Path) -> io::Result<Profile> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Profile::default()),
        Err(e) => return Err(e),
    };
    let table: toml::Table = toml::from_str(&text).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let get = |key: &str| match table.get(key) {
        Some(toml::Value::String(s)) => s.clone(),
        Some(toml::Value::Integer(i)) => i.to_string(),
        Some(toml::Value::Float(f)) => f.to_string(),
        Some(toml::Value::Boolean(b)) => if *b { "True" } else { "False" }.to_owned(), // Python's str(bool)
        Some(_) | None => String::new(),
    };
    Ok(Profile {
        surname: get("surname"),
        given_name: get("given_name"),
        svnr: get("svnr"),
        birth_date: get("birth_date"),
        address: get("address"),
        iban: get("iban"),
        bic: get("bic"),
        payment_method: PaymentMethod::parse(&get("payment_method")).unwrap_or(PaymentMethod::Transfer),
        signature_name: get("signature_name"),
    })
}

/// Write a profile file readable only by the user, in the same layout as the Python version.
pub fn save(path: &Path, profile: &Profile) -> io::Result<()> {
    let mut text = format!("# {HEADER}\n");
    for (key, value) in profile.fields() {
        let quoted = serde_json::to_string(value).map_err(io::Error::other)?; // a valid TOML basic string
        let _ = writeln!(text, "{key} = {quoted}");
    }
    atomic_write(path, text.as_bytes())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

/// `at611904300234573201` → `AT61 1904 3002 3457 3201`.
pub fn normalize_iban(text: &str) -> String {
    let compact: Vec<char> = WHITESPACE.replace_all(text, "").to_uppercase().chars().collect();
    compact
        .chunks(4)
        .map(|c| c.iter().collect::<String>())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Shape and check digits of an IBAN.
pub fn iban_valid(text: &str) -> bool {
    let compact = WHITESPACE.replace_all(text, "").to_uppercase();
    if !IBAN_SHAPE.is_match(&compact) {
        return false;
    }
    let rearranged = format!("{}{}", &compact[4..], &compact[..4]);
    let mut rest: u32 = 0;
    for c in rearranged.chars() {
        let Some(v) = c.to_digit(36) else { return false };
        for d in v.to_string().chars().filter_map(|d| d.to_digit(10)) {
            rest = (rest * 10 + d) % 97;
        }
    }
    rest == 1
}

/// Plausibility of an Austrian social security number (warnings only – foreign numbers exist).
pub fn svnr_warnings(svnr: &str, birth_date: &str) -> Vec<String> {
    let digits = WHITESPACE.replace_all(svnr, "");
    if digits.is_empty() {
        return Vec::new();
    }
    let values: Vec<u32> = digits
        .chars()
        .filter_map(|c| c.is_ascii_digit().then(|| c.to_digit(10)).flatten())
        .collect();
    if values.len() != 10 || digits.len() != 10 {
        return vec!["Die Sozialversicherungsnummer hat nicht 10 Ziffern – bitte prüfen.".to_owned()];
    }
    let mut warnings = Vec::new();
    let check = values.iter().zip(SVNR_WEIGHTS).map(|(d, w)| d * w).sum::<u32>() % 11;
    if check != values[3] {
        warnings.push("Die Prüfziffer der Sozialversicherungsnummer stimmt nicht – Tippfehler?".to_owned());
    }
    if let Some(m) = GERMAN_DATE.captures(birth_date.trim()) {
        let num = |i: usize| m[i].parse::<u32>().unwrap_or(0);
        let expected = format!("{:02}{:02}{}", num(1), num(2), &m[3][2..]);
        if digits[4..] != expected {
            warnings.push("Die Sozialversicherungsnummer passt nicht zum Geburtsdatum – bitte prüfen.".to_owned());
        }
    }
    warnings
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_input_is_checked_and_normalised() {
        let input = ProfileInput {
            surname: " Muster ".into(),
            birth_date: "1.1.1980".into(),
            iban: "at611904300234573201".into(),
            bic: "bkau atww".into(),
            payment_method: "cash".into(),
            ..ProfileInput::default()
        };
        let p = from_input(&input).unwrap();
        assert_eq!(
            (
                p.surname.as_str(),
                p.birth_date.as_str(),
                p.iban.as_str(),
                p.bic.as_str()
            ),
            ("Muster", "01.01.1980", "AT61 1904 3002 3457 3201", "BKAUATWW")
        );
        assert_eq!(p.payment_method, PaymentMethod::Cash);
        let bad = ProfileInput {
            birth_date: "31.2.1980".into(),
            iban: "AT61 1904 3002 3457 3202".into(),
            ..input
        };
        let errors = from_input(&bad).unwrap_err();
        assert!(
            errors["iban"].contains("ungültig") && errors.contains_key("birth_date"),
            "{errors:?}"
        );
    }

    #[test]
    fn iban_checksum() {
        assert!(iban_valid("AT61 1904 3002 3457 3201"));
        assert!(iban_valid("de89370400440532013000"));
        assert!(!iban_valid("AT61 1904 3002 3457 3202"));
        assert!(!iban_valid("hallo"));
        assert_eq!(normalize_iban("at611904300234573201"), "AT61 1904 3002 3457 3201");
    }

    #[test]
    fn svnr_plausibility() {
        assert_eq!(svnr_warnings("1237010180", "01.01.1980"), Vec::<String>::new());
        assert!(
            svnr_warnings("1238010180", "01.01.1980")
                .iter()
                .any(|w| w.contains("Prüfziffer"))
        );
        assert!(
            svnr_warnings("1237010180", "02.01.1980")
                .iter()
                .any(|w| w.contains("Geburtsdatum"))
        );
        assert!(svnr_warnings("12345", "").iter().any(|w| w.contains("10 Ziffern")));
        assert_eq!(svnr_warnings("", ""), Vec::<String>::new());
    }

    #[test]
    fn missing_fields_and_storage() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("profile.toml");
        let p = Profile {
            surname: "Muster".into(),
            given_name: "Maria".into(),
            address: "Weg \"1\"\n4000 Ort".into(),
            ..Profile::default()
        };
        assert!(p.missing_fields(None).contains(&"IBAN"));
        assert!(!p.missing_fields(Some(PaymentMethod::Cash)).contains(&"IBAN"));
        save(&path, &p).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        let loaded = load(&path).unwrap();
        assert_eq!(loaded, p);
        assert_eq!(
            (loaded.form_name(), loaded.signature()),
            ("Muster Maria".into(), "Maria Muster".into())
        );
        assert_eq!(load(&dir.path().join("none.toml")).unwrap(), Profile::default());
    }
}
