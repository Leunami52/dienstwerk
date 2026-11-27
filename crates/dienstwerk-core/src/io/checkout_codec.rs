//! Check-out data ↔ QR texts, and reading check-out data from files (port of `io/checkout_codec.py`).
//!
//! QR text format (QR alphanumeric mode only): `DW1:<check-out no>:<part>/<parts>:<CRC32 hex>:<base45 data>`.
//! The data of all parts joined is base45(zlib(compact JSON payload)). The compressed bytes may differ from
//! the Python version's (another deflate implementation), but both read each other's codes: the checksum is
//! over the uncompressed JSON.

use std::io::{Read, Write};
use std::path::Path;
use std::sync::LazyLock;

use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use regex::Regex;
use serde_json::Value;

use crate::domain::checkouts::{canonical, validate_payload};

pub const PREFIX: &str = "DW1";
/// QR codes printed until 1.1 ("Dienstbuch") – still readable.
pub const LEGACY_PREFIXES: &[&str] = &["DB1"];
/// ≈ QR version 23, error correction M – reads reliably from a 7 cm print.
pub const CHUNK_CHARS: usize = 1150;
pub const IMAGE_SUFFIXES: &[&str] = &["png", "jpg", "jpeg", "webp", "tif", "tiff", "bmp", "gif"];

#[allow(clippy::expect_used)] // a literal pattern, exercised by the tests
static LINE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:DW1|DB1):([0-9]+):([0-9]+)/([0-9]+):([0-9A-F]{8}):(.*)$").expect("literal regular expression")
});

/// True if a decoded QR text belongs to a check-out.
pub fn is_checkout_text(text: &str) -> bool {
    std::iter::once(PREFIX)
        .chain(LEGACY_PREFIXES.iter().copied())
        .any(|p| text.strip_prefix(p).is_some_and(|rest| rest.starts_with(':')))
}

// ---------------------------------------------------------------- base45 (RFC 9285)

const B45: &[u8; 45] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ $%*+-./:";

pub fn base45_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len() / 2 * 3 + 2);
    let digit = |n: u32| char::from(B45[usize::try_from(n % 45).unwrap_or(0)]);
    let (pairs, rest) = data.as_chunks::<2>();
    for [a, b] in pairs {
        let n = u32::from(*a) * 256 + u32::from(*b);
        out.extend([digit(n), digit(n / 45), digit(n / 45 / 45)]);
    }
    if let [last] = rest {
        let n = u32::from(*last);
        out.extend([digit(n), digit(n / 45)]);
    }
    out
}

pub fn base45_decode(text: &str) -> Result<Vec<u8>, String> {
    let values = text
        .chars()
        .map(|c| {
            B45.iter()
                .position(|b| char::from(*b) == c)
                .and_then(|p| u32::try_from(p).ok())
                .ok_or_else(|| format!("Ungültiges Zeichen '{c}'"))
        })
        .collect::<Result<Vec<u32>, String>>()?;
    let mut out = Vec::with_capacity(values.len() / 3 * 2 + 1);
    for chunk in values.chunks(3) {
        match *chunk {
            [a, b, c] => {
                let n = a + b * 45 + c * 45 * 45;
                let pair = u16::try_from(n).map_err(|_| "Ungültige base45-Daten".to_owned())?;
                out.extend(pair.to_be_bytes());
            }
            [a, b] => out.push(u8::try_from(a + b * 45).map_err(|_| "Ungültige base45-Daten".to_owned())?),
            _ => return Err("Ungültige Länge der base45-Daten".to_owned()),
        }
    }
    Ok(out)
}

fn crc_hex(data: &[u8]) -> String {
    let mut crc = flate2::Crc::new();
    crc.update(data);
    format!("{:08X}", crc.sum())
}

// ---------------------------------------------------------------- QR texts

/// The QR texts of a payload (one per code).
pub fn encode_qr_texts(payload: &Value) -> Vec<String> {
    let raw = canonical(payload);
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::best());
    // Writing into memory cannot fail.
    let _ = encoder.write_all(raw.as_bytes());
    let compressed = encoder.finish().unwrap_or_default();
    let data = base45_encode(&compressed);
    let crc = crc_hex(raw.as_bytes());
    let parts: Vec<&str> = if data.is_empty() {
        vec![""]
    } else {
        data.as_bytes()
            .chunks(CHUNK_CHARS)
            .map(|c| std::str::from_utf8(c).unwrap_or_default()) // base45 is ASCII
            .collect()
    };
    let number = payload["co"][0].as_i64().unwrap_or_default();
    parts
        .iter()
        .enumerate()
        .map(|(i, p)| format!("{PREFIX}:{number}:{}/{}:{crc}:{p}", i + 1, parts.len()))
        .collect()
}

/// Payloads read from files and QR codes, problems found on the way, and where each payload came from.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Decoded {
    pub payloads: Vec<Value>,
    pub problems: Vec<String>,
    pub sources: Vec<String>,
}

impl Decoded {
    fn extend(&mut self, other: Decoded) {
        self.payloads.extend(other.payloads);
        self.problems.extend(other.problems);
        self.sources.extend(other.sources);
    }
}

struct Group {
    number: String,
    crc: String,
    total: usize,
    parts: std::collections::BTreeMap<usize, String>,
}

fn assemble(group: &Group) -> Result<Value, String> {
    let data: String = (1..=group.total)
        .filter_map(|i| group.parts.get(&i).map(String::as_str))
        .collect();
    let compressed = base45_decode(&data)?;
    let mut raw = Vec::new();
    ZlibDecoder::new(compressed.as_slice())
        .read_to_end(&mut raw)
        .map_err(|e| e.to_string())?;
    if crc_hex(&raw) != group.crc {
        return Err("Prüfsumme stimmt nicht".to_owned());
    }
    let payload: Value = serde_json::from_slice(&raw).map_err(|e| e.to_string())?;
    validate_payload(&payload).map_err(|e| e.to_string())?;
    Ok(payload)
}

/// Assemble payloads from QR texts (any order, duplicates allowed).
pub fn decode_qr_texts<S: AsRef<str>>(texts: &[S]) -> Decoded {
    let mut result = Decoded::default();
    let mut groups: Vec<Group> = Vec::new();
    for text in texts {
        let Some(m) = LINE.captures(text.as_ref().trim_matches(['\r', '\n', '\t'])) else {
            continue;
        };
        let (Ok(part), Ok(total)) = (m[2].parse::<usize>(), m[3].parse::<usize>()) else {
            continue;
        };
        let (number, crc) = (m[1].to_owned(), m[4].to_owned());
        let index = groups
            .iter()
            .position(|g| g.number == number && g.crc == crc)
            .unwrap_or_else(|| {
                groups.push(Group {
                    number,
                    crc,
                    total,
                    parts: std::collections::BTreeMap::new(),
                });
                groups.len() - 1
            });
        groups[index].parts.insert(part, m[5].to_owned());
    }
    groups.sort_by_key(|g| g.number.parse::<u64>().unwrap_or(u64::MAX));
    for g in &groups {
        let missing: Vec<String> = (1..=g.total)
            .filter(|i| !g.parts.contains_key(i))
            .map(|i| i.to_string())
            .collect();
        if !missing.is_empty() {
            result.problems.push(format!(
                "Check-out Nr. {}: Teil {} von {} fehlt – bitte auch diese QR-Codes einlesen.",
                g.number,
                missing.join(", "),
                g.total
            ));
            continue;
        }
        match assemble(g) {
            Ok(payload) => {
                result.payloads.push(payload);
                let plural = if g.total == 1 { "" } else { "s" };
                result
                    .sources
                    .push(format!("Check-out Nr. {} (aus {} QR-Code{plural})", g.number, g.total));
            }
            Err(e) => result
                .problems
                .push(format!("Check-out Nr. {}: QR-Daten beschädigt ({e}).", g.number)),
        }
    }
    result
}

// ---------------------------------------------------------------- files

/// What can be read from a file besides JSON: check-out payloads embedded in a PDF, and QR texts found on
/// PDF pages or in images. Implemented by the PDF/image layer (B5c); `None` = not supported here.
pub trait FileScanner {
    /// Payloads embedded in a PDF (attachments).
    fn embedded(&self, path: &Path) -> Result<Vec<Value>, String>;
    /// Check-out QR texts found in a PDF's pages or an image.
    fn qr_texts(&self, path: &Path) -> Result<Vec<String>, String>;
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn read_json(path: &Path) -> Result<Value, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let payload: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    validate_payload(&payload).map_err(|e| e.to_string())?;
    Ok(payload)
}

/// Collect check-out payloads from files and pasted QR texts.
///
/// PDFs: the embedded data first; scanned PDFs (no embedded data) are searched for QR codes. Images (scans,
/// photos): QR codes. QR parts may be spread over several files.
pub fn read_files(paths: &[&Path], pasted_text: &str, scanner: Option<&dyn FileScanner>) -> Decoded {
    let mut result = Decoded::default();
    let mut qr_texts: Vec<String> = pasted_text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(str::to_owned)
        .collect();
    // pages without QR codes (e.g. the tables) are normal – reported only if nothing is found
    let mut without_codes: Vec<String> = Vec::new();
    for path in paths {
        let name = file_name(path);
        let suffix = path
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let outcome: Result<(), String> = (|| {
            if suffix == "json" {
                result.payloads.push(read_json(path)?);
                result.sources.push(format!("{name} (JSON)"));
                return Ok(());
            }
            let is_pdf = suffix == "pdf";
            let Some(scanner) = scanner.filter(|_| is_pdf || IMAGE_SUFFIXES.contains(&suffix.as_str())) else {
                result
                    .problems
                    .push(format!("{name}: unbekannter Dateityp (erlaubt: PDF, JSON, Bilder)."));
                return Ok(());
            };
            if is_pdf {
                let embedded = scanner.embedded(path)?;
                if !embedded.is_empty() {
                    result.sources.extend(std::iter::repeat_n(
                        format!("{name} (eingebettete Daten)"),
                        embedded.len(),
                    ));
                    result.payloads.extend(embedded);
                    return Ok(());
                }
            }
            let texts = scanner.qr_texts(path)?;
            if texts.is_empty() {
                without_codes.push(name.clone());
            }
            qr_texts.extend(texts);
            Ok(())
        })();
        if let Err(e) = outcome {
            result
                .problems
                .push(format!("{name}: konnte nicht gelesen werden ({e})."));
        }
    }
    if !without_codes.is_empty() && qr_texts.is_empty() && result.payloads.is_empty() {
        result.problems.push(format!(
            "In {} wurden weder eingebettete Daten noch QR-Codes erkannt – die Seiten mit den QR-Codes schärfer oder \
             heller scannen bzw. fotografieren.",
            without_codes.join(", ")
        ));
    }
    if !qr_texts.is_empty() {
        result.extend(decode_qr_texts(&qr_texts));
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base45_matches_rfc_9285() {
        assert_eq!(base45_encode(b"AB"), "BB8");
        assert_eq!(base45_encode(b"Hello!!"), "%69 VD92EX0");
        assert_eq!(base45_encode(b"ietf!"), "QED8WEX0");
        assert_eq!(base45_decode("QED8WEX0").unwrap(), b"ietf!");
        assert_eq!(base45_decode("").unwrap(), b"");
        assert!(base45_decode("GGW").is_err()); // 65535 + 1
        assert!(base45_decode("A").is_err());
        assert!(base45_decode("a").unwrap_err().contains("Ungültiges Zeichen"));
        assert!(is_checkout_text("DW1:3:1/1:00000000:") && is_checkout_text("DB1:3:1/1:00000000:"));
        assert!(!is_checkout_text("DW12:3") && !is_checkout_text("https://example.org"));
    }
}
