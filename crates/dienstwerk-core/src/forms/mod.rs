//! The official request forms (port of `dienstwerk/forms/xlsx_filler.py`, DESIGN.md §8.1).
//!
//! Common XLSX libraries drop the form-control checkboxes when saving, so the template is copied part by part
//! and only the few cells, checkbox states and the calc flag we need are replaced. Every other part is copied
//! raw (byte for byte, still compressed). The templates are embedded from the Python package, so both versions
//! always fill the very same files.

mod xlsx;

use std::collections::BTreeMap;

use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::types::{Cents, FormType, PaymentMethod};

pub use xlsx::fill;

/// Monthly form.
pub const DEFAULT_TEMPLATE: &str = "linz_kfp_v1";
/// Quarterly form (1–8 days).
pub const QUARTER_TEMPLATE: &str = "linz_kfp_q_v1";
/// Two-day form (1–2 services).
pub const TWODAY_TEMPLATE: &str = "linz_kfp_2t_v1";

/// The template of a form type.
pub fn template_for(form_type: FormType) -> &'static str {
    match form_type {
        FormType::Month => DEFAULT_TEMPLATE,
        FormType::Quarter => QUARTER_TEMPLATE,
        FormType::TwoDay => TWODAY_TEMPLATE,
    }
}

macro_rules! embedded {
    ($id:literal) => {
        (
            $id,
            include_str!(concat!(
                "../../../../src/dienstwerk/forms/templates/",
                $id,
                "/spec.toml"
            )),
            include_bytes!(concat!(
                "../../../../src/dienstwerk/forms/templates/",
                $id,
                "/template.xlsx"
            ))
            .as_slice(),
        )
    };
}

/// (id, spec, template) of every official template.
const EMBEDDED: [(&str, &str, &[u8]); 3] = [
    embedded!("linz_kfp_v1"),
    embedded!("linz_kfp_q_v1"),
    embedded!("linz_kfp_2t_v1"),
];

#[derive(Debug, thiserror::Error)]
pub enum FormError {
    /// A German message meant for the user.
    #[error("{0}")]
    Invalid(String),
    #[error("Formularvorlage beschädigt: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("Formularvorlage beschädigt: {0}")]
    Io(#[from] std::io::Error),
}

pub(crate) fn form_error<T>(text: impl Into<String>) -> Result<T, FormError> {
    Err(FormError::Invalid(text.into()))
}

/// How the services are laid out on a form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Layout {
    /// One cell per day of the month: day d → row `first_row + (d-1)/10`, column `columns[(d-1) % 10]`.
    Month { first_row: u32, columns: Vec<String> },
    /// Rows of date and amount (quarterly and two-day form), filled in this order.
    Rows { dates: Vec<String>, amounts: Vec<String> },
}

/// Form-control properties and VML shape of one checkbox.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Checkbox {
    pub ctrl: String,
    pub shape: String,
}

/// A verified official template.
#[derive(Debug, Clone)]
pub struct FormTemplate {
    pub id: String,
    pub name: String,
    pub sheet: String,
    pub vml: String,
    pub max_day: Cents,
    pub cells: BTreeMap<String, String>,
    pub checkboxes: BTreeMap<String, Checkbox>,
    pub layout: Layout,
    pub bytes: &'static [u8],
}

#[derive(Deserialize)]
struct Spec {
    id: String,
    name: String,
    sha256: String,
    #[serde(default)]
    layout: Option<String>,
    sheet: String,
    vml: String,
    max_day_cents: i64,
    cells: BTreeMap<String, String>,
    checkboxes: BTreeMap<String, Checkbox>,
    #[serde(default)]
    rows: Option<SpecRows>,
    #[serde(default)]
    days: Option<SpecDays>,
}

#[derive(Deserialize)]
struct SpecRows {
    dates: Vec<String>,
    amounts: Vec<String>,
}

#[derive(Deserialize)]
struct SpecDays {
    first_row: u32,
    columns: Vec<String>,
}

/// Hex SHA-256 of `data` (also used for the `file_sha256` of generated forms).
pub fn sha256_hex(data: &[u8]) -> String {
    Sha256::digest(data).iter().fold(String::with_capacity(64), |mut s, b| {
        use std::fmt::Write;
        let _ = write!(s, "{b:02x}");
        s
    })
}

impl FormTemplate {
    /// Parse a spec and verify the template against its checksum.
    pub fn from_parts(template_id: &str, spec: &str, bytes: &'static [u8]) -> Result<FormTemplate, FormError> {
        let spec: Spec = toml::from_str(spec)
            .map_err(|e| FormError::Invalid(format!("Formularvorlage {template_id}: ungültige Beschreibung ({e})")))?;
        if sha256_hex(bytes) != spec.sha256 {
            return form_error(format!(
                "Die Formularvorlage {template_id} wurde verändert – sie wird aus Sicherheitsgründen nicht verwendet."
            ));
        }
        let layout = match (spec.layout.as_deref(), spec.rows, spec.days) {
            (Some("quarter" | "twoday"), Some(rows), _) => Layout::Rows {
                dates: rows.dates,
                amounts: rows.amounts,
            },
            (None | Some("month"), _, Some(days)) => Layout::Month {
                first_row: days.first_row,
                columns: days.columns,
            },
            _ => return form_error(format!("Formularvorlage {template_id}: unbekanntes Layout")),
        };
        Ok(FormTemplate {
            id: spec.id,
            name: spec.name,
            sheet: spec.sheet,
            vml: spec.vml,
            max_day: Cents(spec.max_day_cents),
            cells: spec.cells,
            checkboxes: spec.checkboxes,
            layout,
            bytes,
        })
    }

    /// Number of rows of a row form (0 for the monthly form).
    pub fn max_rows(&self) -> usize {
        match &self.layout {
            Layout::Rows { dates, .. } => dates.len(),
            Layout::Month { .. } => 0,
        }
    }

    /// The cell of a day of the month on the monthly form.
    pub fn day_cell(&self, day: u8) -> Result<String, FormError> {
        let Layout::Month { first_row, columns } = &self.layout else {
            return form_error("Dieses Formular hat keine Tagesfelder.");
        };
        if !(1..=31).contains(&day) || columns.len() != 10 {
            return form_error(format!("Ungültiger Tag {day}"));
        }
        let index = usize::from(day - 1);
        Ok(format!(
            "{}{}",
            columns[index % 10],
            first_row + u32::from(day - 1) / 10
        ))
    }

    pub(crate) fn cell(&self, key: &str) -> Result<&str, FormError> {
        self.cells.get(key).map(String::as_str).map_or_else(
            || form_error(format!("Formularvorlage {}: Feld {key} fehlt", self.id)),
            Ok,
        )
    }
}

/// Load and verify an official template.
pub fn load_template(template_id: &str) -> Result<FormTemplate, FormError> {
    let Some((_, spec, bytes)) = EMBEDDED.iter().find(|(id, _, _)| *id == template_id) else {
        return form_error(format!("Unbekannte Formularvorlage {template_id}"));
    };
    FormTemplate::from_parts(template_id, spec, bytes)
}

/// What goes on a form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormData {
    /// "Familienname Vorname".
    pub name: String,
    pub svnr: String,
    /// TT.MM.JJJJ.
    pub birth_date: String,
    pub address: String,
    pub activity: String,
    /// Monthly form: "Juli".
    pub month_name: String,
    /// Monthly form.
    pub year: i16,
    /// Monthly form: day of month → amount.
    pub day_amounts: BTreeMap<u8, Cents>,
    /// Row forms: (TT.MM.JJJJ, amount), chronological.
    pub entries: Vec<(String, Cents)>,
    pub payment_method: PaymentMethod,
    pub iban: String,
    pub bic: String,
    /// TT.MM.JJJJ.
    pub sign_date: String,
    pub signature: String,
}

impl Default for FormData {
    fn default() -> Self {
        FormData {
            name: String::new(),
            svnr: String::new(),
            birth_date: String::new(),
            address: String::new(),
            activity: String::new(),
            month_name: String::new(),
            year: 0,
            day_amounts: BTreeMap::new(),
            entries: Vec::new(),
            payment_method: PaymentMethod::Transfer,
            iban: String::new(),
            bic: String::new(),
            sign_date: String::new(),
            signature: String::new(),
        }
    }
}

impl FormData {
    pub fn total(&self) -> Option<Cents> {
        Cents::sum(
            self.day_amounts
                .values()
                .copied()
                .chain(self.entries.iter().map(|(_, c)| *c)),
        )
    }
}

/// `2000` → `20`, `1050` → `10.5` (XML number literal).
pub fn euro_number(cents: Cents) -> String {
    let sign = if cents.0 < 0 { "-" } else { "" };
    let abs = cents.0.unsigned_abs();
    let text = format!("{}.{:02}", abs / 100, abs % 100);
    format!("{sign}{}", text.trim_end_matches('0').trim_end_matches('.'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn euro_numbers() {
        let got: Vec<String> = [2000, 1050, 1005, 0]
            .into_iter()
            .map(|c| euro_number(Cents(c)))
            .collect();
        assert_eq!(got, ["20", "10.5", "10.05", "0"]);
    }

    #[test]
    fn all_templates_load_and_day_cells_follow_the_layout() {
        for (id, _, _) in EMBEDDED {
            assert_eq!(load_template(id).unwrap().id, id);
        }
        let tpl = load_template(DEFAULT_TEMPLATE).unwrap();
        let cells: Vec<String> = [1, 10, 11, 12, 21, 26, 30, 31]
            .into_iter()
            .map(|d| tpl.day_cell(d).unwrap())
            .collect();
        assert_eq!(cells, ["D11", "AE11", "D12", "G12", "D13", "S13", "AE13", "D14"]);
        assert!(tpl.day_cell(0).is_err() && tpl.day_cell(32).is_err());
        assert_eq!(load_template(QUARTER_TEMPLATE).unwrap().max_rows(), 8);
        assert_eq!(load_template(TWODAY_TEMPLATE).unwrap().max_rows(), 2);
    }

    #[test]
    fn tampered_template_is_refused() {
        let (id, spec, bytes) = EMBEDDED[0];
        let mut changed = bytes.to_vec();
        changed.push(b'x');
        let leaked: &'static [u8] = Box::leak(changed.into_boxed_slice());
        let err = FormTemplate::from_parts(id, spec, leaked).unwrap_err();
        assert!(err.to_string().contains("verändert"), "{err}");
    }
}
