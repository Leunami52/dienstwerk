//! The official request forms (port of `dienstwerk/forms/xlsx_filler.py`, DESIGN.md §8.1).
//!
//! Common XLSX libraries drop the form-control checkboxes when saving, so the template is copied part by part
//! and only the few cells, checkbox states and the calc flag we need are replaced. Every other part is copied
//! raw (byte for byte, still compressed).
//!
//! The forms themselves belong to the diocese and are not distributed with Dienstwerk: each user adds them once
//! (they land in `vorlagen/` of the data folder, so every device has them). Only their descriptions (`spec.toml`:
//! which cell holds what, and the SHA-256 of the exact file) are part of the program – a file is recognised by
//! that checksum, whatever its name.

mod xlsx;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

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

macro_rules! spec {
    ($id:literal) => {
        (
            $id,
            include_str!(concat!(
                "../../../../src/dienstwerk/forms/templates/",
                $id,
                "/spec.toml"
            )),
        )
    };
}

/// (id, description) of every supported template.
const SPECS: [(&str, &str); 3] = [spec!("linz_kfp_v1"), spec!("linz_kfp_q_v1"), spec!("linz_kfp_2t_v1")];

/// Folder of the form files inside the data folder (synced, so one import serves every device).
pub const TEMPLATE_FOLDER: &str = "vorlagen";

/// Where form files are looked for: `vorlagen/` in the data folder, then in this device's configuration folder.
pub fn template_dirs(data_dir: &Path) -> Vec<PathBuf> {
    let mut dirs = vec![data_dir.join(TEMPLATE_FOLDER)];
    if let Ok(config) = crate::config::config_dir() {
        dirs.push(config.join(TEMPLATE_FOLDER));
    }
    dirs
}

#[derive(Debug, thiserror::Error)]
pub enum FormError {
    /// A German message meant for the user.
    #[error("{0}")]
    Invalid(String),
    #[error("Formularvorlage beschädigt: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("Formularvorlage beschädigt: {0}")]
    Io(#[from] std::io::Error),
    /// The file of a supported form was not found (code `templates_missing` in the app).
    #[error(
        "Die Formularvorlage „{0}“ fehlt. Die Formulare der Diözese werden nicht mitgeliefert – bitte einmal unter \
         Einstellungen → Formularvorlagen hinzufügen."
    )]
    Missing(String),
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
    pub bytes: Vec<u8>,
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
    pub fn from_parts(template_id: &str, spec: &str, bytes: Vec<u8>) -> Result<FormTemplate, FormError> {
        let spec = parse_spec(template_id, spec)?;
        if sha256_hex(&bytes) != spec.sha256 {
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

fn parse_spec(template_id: &str, spec: &str) -> Result<Spec, FormError> {
    toml::from_str(spec)
        .map_err(|e| FormError::Invalid(format!("Formularvorlage {template_id}: ungültige Beschreibung ({e})")))
}

/// A supported form and where its file was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateStatus {
    pub id: String,
    pub name: String,
    pub sha256: String,
    pub found: Option<PathBuf>,
}

/// `.xlsx` files in `dir` and its subfolders (one level), sorted.
fn xlsx_files(dir: &Path) -> Vec<PathBuf> {
    let entries = |d: &Path| -> Vec<PathBuf> {
        std::fs::read_dir(d)
            .map(|rd| rd.filter_map(Result::ok).map(|e| e.path()).collect())
            .unwrap_or_default()
    };
    let mut files = Vec::new();
    for path in entries(dir) {
        if path.is_dir() {
            files.extend(entries(&path).into_iter().filter(|p| p.is_file()));
        } else {
            files.push(path);
        }
    }
    files.retain(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("xlsx")));
    files.sort();
    files
}

/// The first file in `dirs` with this checksum.
fn find_by_checksum(sha256: &str, dirs: &[PathBuf]) -> Option<(PathBuf, Vec<u8>)> {
    dirs.iter().flat_map(|d| xlsx_files(d)).find_map(|path| {
        let bytes = std::fs::read(&path).ok()?;
        (sha256_hex(&bytes) == sha256).then_some((path, bytes))
    })
}

/// Every supported form and whether its file is in one of `dirs`.
pub fn template_status(dirs: &[PathBuf]) -> Result<Vec<TemplateStatus>, FormError> {
    SPECS
        .iter()
        .map(|(id, text)| {
            let spec = parse_spec(id, text)?;
            Ok(TemplateStatus {
                found: find_by_checksum(&spec.sha256, dirs).map(|(p, _)| p),
                id: spec.id,
                name: spec.name,
                sha256: spec.sha256,
            })
        })
        .collect()
}

/// Load and verify an official template from the first of `dirs` that has its file.
pub fn load_template(template_id: &str, dirs: &[PathBuf]) -> Result<FormTemplate, FormError> {
    let Some((_, text)) = SPECS.iter().find(|(id, _)| *id == template_id) else {
        return form_error(format!("Unbekannte Formularvorlage {template_id}"));
    };
    let spec = parse_spec(template_id, text)?;
    let Some((_, bytes)) = find_by_checksum(&spec.sha256, dirs) else {
        return Err(FormError::Missing(spec.name));
    };
    FormTemplate::from_parts(template_id, text, bytes)
}

/// Add a form file: if it is one of the supported forms (by checksum), it is copied to `vorlagen/` of the data
/// folder as `<id>.xlsx`; returns the form's name.
pub fn import_template(file: &Path, data_dir: &Path) -> Result<String, FormError> {
    let bytes = std::fs::read(file)?;
    let sha = sha256_hex(&bytes);
    for (id, text) in SPECS {
        let spec = parse_spec(id, text)?;
        if spec.sha256 == sha {
            let dir = data_dir.join(TEMPLATE_FOLDER);
            std::fs::create_dir_all(&dir)?;
            crate::fsutil::atomic_write(&dir.join(format!("{id}.xlsx")), &bytes)?;
            return Ok(spec.name);
        }
    }
    let known: Vec<String> = SPECS
        .iter()
        .filter_map(|(id, t)| parse_spec(id, t).ok().map(|s| s.name))
        .collect();
    form_error(format!(
        "„{}“ ist keine unterstützte Fassung eines Formulars. Unterstützt werden: {}. (Hat die Diözese ein Formular \
         geändert, braucht es dafür eine neue Dienstwerk-Version.)",
        file.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        known.join("; ")
    ))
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

    /// The forms of the developer's working copy (not in git); `None` (test skipped) where they are missing.
    fn local_forms() -> Option<Vec<PathBuf>> {
        let dirs = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("../../src/dienstwerk/forms/templates")];
        let complete = template_status(&dirs).unwrap().iter().all(|t| t.found.is_some());
        if !complete {
            eprintln!("skipped: the diocese's form templates are not here (they are not distributed)");
        }
        complete.then_some(dirs)
    }

    #[test]
    fn all_templates_load_and_day_cells_follow_the_layout() {
        let Some(dirs) = local_forms() else { return };
        for (id, _) in SPECS {
            assert_eq!(load_template(id, &dirs).unwrap().id, id);
        }
        let tpl = load_template(DEFAULT_TEMPLATE, &dirs).unwrap();
        let cells: Vec<String> = [1, 10, 11, 12, 21, 26, 30, 31]
            .into_iter()
            .map(|d| tpl.day_cell(d).unwrap())
            .collect();
        assert_eq!(cells, ["D11", "AE11", "D12", "G12", "D13", "S13", "AE13", "D14"]);
        assert!(tpl.day_cell(0).is_err() && tpl.day_cell(32).is_err());
        assert_eq!(load_template(QUARTER_TEMPLATE, &dirs).unwrap().max_rows(), 8);
        assert_eq!(load_template(TWODAY_TEMPLATE, &dirs).unwrap().max_rows(), 2);
    }

    #[test]
    fn tampered_template_is_refused() {
        let Some(dirs) = local_forms() else { return };
        let (id, spec) = SPECS[0];
        let mut changed = load_template(id, &dirs).unwrap().bytes;
        changed.push(b'x');
        let err = FormTemplate::from_parts(id, spec, changed).unwrap_err();
        assert!(err.to_string().contains("verändert"), "{err}");
    }

    #[test]
    fn forms_are_found_by_checksum_and_imported_under_their_id() {
        let tmp = tempfile::tempdir().unwrap();
        let (data, other) = (tmp.path().join("Daten"), tmp.path().join("Downloads"));
        std::fs::create_dir_all(&other).unwrap();
        // nothing there: every form is missing, with a message saying what to do
        let dirs = template_dirs(&data);
        assert!(template_status(&dirs[..1]).unwrap().iter().all(|t| t.found.is_none()));
        let err = load_template(DEFAULT_TEMPLATE, &dirs[..1]).unwrap_err();
        assert!(
            matches!(err, FormError::Missing(_)) && err.to_string().contains("Formularvorlagen"),
            "{err}"
        );
        // an unknown file is refused
        std::fs::write(other.join("irgendwas.xlsx"), b"no form").unwrap();
        let err = import_template(&other.join("irgendwas.xlsx"), &data).unwrap_err();
        assert!(err.to_string().contains("keine unterstützte Fassung"), "{err}");
        // a real form under any name is recognised and copied into vorlagen/
        let Some(local) = local_forms() else { return };
        let monthly = load_template(DEFAULT_TEMPLATE, &local).unwrap().bytes;
        std::fs::write(other.join("Monatsformular Download (1).xlsx"), &monthly).unwrap();
        let name = import_template(&other.join("Monatsformular Download (1).xlsx"), &data).unwrap();
        assert!(name.starts_with("Monats-Aufzeichnung"), "{name}");
        assert_eq!(std::fs::read(data.join("vorlagen/linz_kfp_v1.xlsx")).unwrap(), monthly);
        let status = template_status(&dirs[..1]).unwrap();
        assert_eq!(status.iter().filter(|t| t.found.is_some()).count(), 1);
        assert_eq!(load_template(DEFAULT_TEMPLATE, &dirs[..1]).unwrap().bytes, monthly);
    }
}
