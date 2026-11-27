//! Patching the template's XML parts – the same regular expressions as the Python version, so both produce
//! identical sheet, VML, control and workbook parts.

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};
use std::sync::LazyLock;

use regex::{Captures, Regex};
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

use super::{FormData, FormError, FormTemplate, Layout, euro_number, form_error};
use crate::types::PaymentMethod;

static CONTROL_CHARS: LazyLock<Regex> = LazyLock::new(|| re(r"[\x00-\x08\x0b\x0c\x0e-\x1f]"));
static TYPE_ATTR: LazyLock<Regex> = LazyLock::new(|| re(r#"\s+t="[^"]*""#));
static CHECKED_ATTR: LazyLock<Regex> = LazyLock::new(|| re(r#"\s+checked="[^"]*""#));
static VML_CHECKED: LazyLock<Regex> = LazyLock::new(|| re(r"\s*<x:Checked>[^<]*</x:Checked>"));
static CALC_PR: LazyLock<Regex> = LazyLock::new(|| re(r"<calcPr\b"));
static SVNR_NUMBER: LazyLock<Regex> = LazyLock::new(|| re(r"^[1-9]\d{9}$"));
static WHITESPACE: LazyLock<Regex> = LazyLock::new(|| re(r"\s+"));

/// A literal pattern of this file (all of them are exercised by the tests).
#[allow(clippy::expect_used)]
fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("literal regular expression")
}

/// A pattern built at run time around an escaped cell reference or shape name.
fn dynamic(pattern: &str) -> Result<Regex, FormError> {
    Regex::new(pattern).map_err(|e| FormError::Invalid(format!("Interner Fehler im Formular: {e}")))
}

/// `xml.sax.saxutils.escape`: only `&`, `<` and `>`.
fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

enum CellValue<'a> {
    Empty,
    Text(&'a str),
    Number(String),
}

fn set_cell(xml: &str, cell_ref: &str, value: &CellValue<'_>) -> Result<String, FormError> {
    let pattern = dynamic(&format!(
        r#"(?s)<c r="{}"(?P<attrs>[^>]*?)(?:/>|>(?P<body>.*?)</c>)"#,
        regex::escape(cell_ref)
    ))?;
    let Some(m) = pattern.captures(xml) else {
        return form_error(format!("Zelle {cell_ref} fehlt in der Vorlage."));
    };
    let (Some(whole), Some(attrs)) = (m.get(0), m.name("attrs")) else {
        return form_error(format!("Zelle {cell_ref} fehlt in der Vorlage."));
    };
    let attrs = TYPE_ATTR.replace_all(attrs.as_str(), "");
    let new = match value {
        CellValue::Text(t) if !t.is_empty() => {
            let text = escape(&CONTROL_CHARS.replace_all(t, ""));
            format!(r#"<c r="{cell_ref}"{attrs} t="inlineStr"><is><t xml:space="preserve">{text}</t></is></c>"#)
        }
        CellValue::Number(n) if !n.is_empty() => format!(r#"<c r="{cell_ref}"{attrs}><v>{n}</v></c>"#),
        _ => format!(r#"<c r="{cell_ref}"{attrs}/>"#),
    };
    Ok(format!("{}{new}{}", &xml[..whole.start()], &xml[whole.end()..]))
}

fn set_cached_value(xml: &str, cell_ref: &str, value: &str) -> Result<String, FormError> {
    let pattern = dynamic(&format!(
        r#"(?s)(<c r="{}"[^>]*>\s*<f>.*?</f>)\s*(?:<v>.*?</v>)?(\s*</c>)"#,
        regex::escape(cell_ref)
    ))?;
    if !pattern.is_match(xml) {
        return form_error(format!("Formelzelle {cell_ref} fehlt in der Vorlage."));
    }
    Ok(pattern
        .replacen(xml, 1, |c: &Captures<'_>| format!("{}<v>{value}</v>{}", &c[1], &c[2]))
        .into_owned())
}

fn set_ctrl_checked(xml: &str, checked: bool) -> Result<String, FormError> {
    let xml = CHECKED_ATTR.replace_all(xml, "").into_owned();
    if !checked {
        return Ok(xml);
    }
    let marker = r#"objectType="CheckBox""#;
    if !xml.contains(marker) {
        return form_error("Kontrollkästchen in der Vorlage nicht gefunden.");
    }
    Ok(xml.replacen(marker, &format!(r#"{marker} checked="Checked""#), 1))
}

fn set_vml_checked(vml: &str, shape: &str, checked: bool) -> Result<String, FormError> {
    let pattern = dynamic(&format!(r#"(?s)<v:shape id="{}".*?</v:shape>"#, regex::escape(shape)))?;
    let Some(m) = pattern.find(vml) else {
        return form_error(format!("Kontrollkästchen {shape} fehlt in der Vorlage."));
    };
    let mut block = VML_CHECKED.replace_all(m.as_str(), "").into_owned();
    if checked {
        block = if block.contains("<x:NoThreeD/>") {
            block.replacen("<x:NoThreeD/>", "<x:Checked>1</x:Checked>\n   <x:NoThreeD/>", 1)
        } else {
            block.replacen("</x:ClientData>", "<x:Checked>1</x:Checked></x:ClientData>", 1)
        };
    }
    Ok(format!("{}{block}{}", &vml[..m.start()], &vml[m.end()..]))
}

fn check_amounts(template: &FormTemplate, data: &FormData) -> Result<(), FormError> {
    let limit = euro_number(template.max_day);
    let over = |where_: String, cents| {
        form_error(format!(
            "{where_} ergäben sich {} € – das Formular erlaubt höchstens {limit} € pro Tag.",
            euro_number(cents)
        ))
    };
    for (day, cents) in &data.day_amounts {
        if *cents > template.max_day {
            return over(format!("Am {day}."), *cents);
        }
    }
    for (date, cents) in &data.entries {
        if *cents > template.max_day {
            return over(format!("Am {date}"), *cents);
        }
    }
    if matches!(template.layout, Layout::Rows { .. }) && data.entries.len() > template.max_rows() {
        return form_error(format!(
            "Das Formular hat nur {} Zeilen – {} Einträge passen nicht.",
            template.max_rows(),
            data.entries.len()
        ));
    }
    if data.payment_method == PaymentMethod::Unknown {
        return form_error(format!("Unbekannte Zahlungsart {}", data.payment_method.as_str()));
    }
    Ok(())
}

fn fill_sheet(template: &FormTemplate, data: &FormData, mut sheet: String) -> Result<String, FormError> {
    let c = |key| template.cell(key);
    let svnr = WHITESPACE.replace_all(&data.svnr, "");
    sheet = set_cell(&sheet, c("name")?, &CellValue::Text(&data.name))?;
    sheet = if SVNR_NUMBER.is_match(&svnr) {
        set_cell(&sheet, c("svnr")?, &CellValue::Number(svnr.into_owned()))? // like the filled example
    } else {
        set_cell(&sheet, c("svnr")?, &CellValue::Text(&data.svnr))?
    };
    sheet = set_cell(&sheet, c("birth_date")?, &CellValue::Text(&data.birth_date))?;
    sheet = set_cell(&sheet, c("address")?, &CellValue::Text(&data.address))?;
    sheet = set_cell(&sheet, c("activity")?, &CellValue::Text(&data.activity))?;
    let amount = |cents: Option<crate::types::Cents>| match cents {
        Some(c) if c.0 != 0 => CellValue::Number(euro_number(c)),
        _ => CellValue::Empty,
    };
    match &template.layout {
        Layout::Rows { dates, amounts } => {
            // Dates as text: the template's date cells are formatted mm-dd-yy, a real date would show US-style.
            for (i, (date_cell, amount_cell)) in dates.iter().zip(amounts).enumerate() {
                let entry = data.entries.get(i);
                let date_text = entry.map_or(CellValue::Empty, |(d, _)| CellValue::Text(d));
                sheet = set_cell(&sheet, date_cell, &date_text)?;
                sheet = set_cell(&sheet, amount_cell, &amount(entry.map(|(_, c)| *c)))?;
            }
        }
        Layout::Month { .. } => {
            sheet = set_cell(&sheet, c("month")?, &CellValue::Text(&data.month_name))?;
            sheet = set_cell(&sheet, c("year")?, &CellValue::Number(data.year.to_string()))?;
            for day in 1..=31 {
                sheet = set_cell(
                    &sheet,
                    &template.day_cell(day)?,
                    &amount(data.day_amounts.get(&day).copied()),
                )?;
            }
        }
    }
    let Some(total) = data.total() else {
        return form_error("Die Summe ist zu groß.");
    };
    sheet = set_cached_value(&sheet, c("total")?, &euro_number(total))?;
    let transfer = data.payment_method == PaymentMethod::Transfer;
    let if_transfer = |text: &str| if transfer { text.to_owned() } else { String::new() };
    sheet = set_cell(&sheet, c("iban")?, &CellValue::Text(&if_transfer(&data.iban)))?;
    sheet = set_cell(&sheet, c("bic")?, &CellValue::Text(&if_transfer(&data.bic)))?;
    sheet = set_cell(&sheet, c("sign_date")?, &CellValue::Text(&data.sign_date))?;
    sheet = set_cell(&sheet, c("signature")?, &CellValue::Text(&data.signature))?;
    Ok(sheet)
}

fn read_part(zip: &mut ZipArchive<Cursor<&[u8]>>, name: &str) -> Result<String, FormError> {
    let mut text = String::new();
    zip.by_name(name)?.read_to_string(&mut text)?;
    Ok(text)
}

/// Fill a template; returns the XLSX file.
pub fn fill(template: &FormTemplate, data: &FormData) -> Result<Vec<u8>, FormError> {
    check_amounts(template, data)?;
    let mut src = ZipArchive::new(Cursor::new(template.bytes.as_slice()))?;
    let mut replaced: BTreeMap<String, String> = BTreeMap::new();

    let sheet = read_part(&mut src, &template.sheet)?;
    replaced.insert(template.sheet.clone(), fill_sheet(template, data, sheet)?);

    let transfer = data.payment_method == PaymentMethod::Transfer;
    let mut vml = read_part(&mut src, &template.vml)?;
    for (name, checked) in [("confirmation", true), ("transfer", transfer), ("cash", !transfer)] {
        let Some(box_) = template.checkboxes.get(name) else {
            return form_error(format!(
                "Formularvorlage {}: Kontrollkästchen {name} fehlt",
                template.id
            ));
        };
        let ctrl = read_part(&mut src, &box_.ctrl)?;
        replaced.insert(box_.ctrl.clone(), set_ctrl_checked(&ctrl, checked)?);
        vml = set_vml_checked(&vml, &box_.shape, checked)?;
    }
    replaced.insert(template.vml.clone(), vml);

    let mut workbook = read_part(&mut src, "xl/workbook.xml")?;
    if !workbook.contains("fullCalcOnLoad") {
        if !CALC_PR.is_match(&workbook) {
            return form_error("Berechnungseinstellungen fehlen in der Vorlage.");
        }
        workbook = CALC_PR
            .replacen(&workbook, 1, r#"<calcPr fullCalcOnLoad="1""#)
            .into_owned();
    }
    replaced.insert("xl/workbook.xml".to_owned(), workbook);

    let mut out = ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..src.len() {
        let entry = src.by_index_raw(i)?;
        let name = entry.name()?.into_owned();
        if let Some(text) = replaced.get(&name) {
            let mut options = SimpleFileOptions::default().compression_method(entry.compression());
            if let Some(time) = entry.last_modified() {
                options = options.last_modified_time(time);
            }
            drop(entry);
            out.start_file(name, options)?;
            out.write_all(text.as_bytes())?;
        } else {
            out.raw_copy_file(entry)?;
        }
    }
    Ok(out.finish()?.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_cell_replaces_self_closing_and_full_cells() {
        let xml = r#"<row><c r="A1" s="3"/><c r="A10" s="4" t="s"><v>7</v></c></row>"#;
        let out = set_cell(xml, "A1", &CellValue::Text("x & <y>")).unwrap();
        assert_eq!(
            out,
            r#"<row><c r="A1" s="3" t="inlineStr"><is><t xml:space="preserve">x &amp; &lt;y&gt;</t></is></c><c r="A10" s="4" t="s"><v>7</v></c></row>"#
        );
        let out = set_cell(&out, "A10", &CellValue::Number("10.5".into())).unwrap();
        assert!(out.ends_with(r#"<c r="A10" s="4"><v>10.5</v></c></row>"#), "{out}");
        let out = set_cell(&out, "A1", &CellValue::Empty).unwrap();
        assert!(out.starts_with(r#"<row><c r="A1" s="3"/>"#), "{out}");
        assert!(set_cell(xml, "B2", &CellValue::Empty).is_err());
    }

    #[test]
    fn control_characters_are_dropped() {
        let out = set_cell(r#"<c r="A1"/>"#, "A1", &CellValue::Text("a\u{1}b\tc")).unwrap();
        assert!(out.contains(">ab\tc<"), "{out}");
    }
}
