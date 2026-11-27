//! Reading check-out data from PDFs, scans and photos (the PDF/image parts of `io/checkout_codec.py`).
//!
//! PDFs: the attached JSON first; PDFs without it (scans, re-printed files) are rendered page by page with
//! hayro – a PDF renderer in pure Rust, so no native `PDFium` library has to be shipped – and searched for QR
//! codes. Images: QR codes, after applying the camera's orientation. QR codes are decoded with rxing (a Rust
//! port of `ZXing` – the library family the Python version uses as zxing-cpp).

use std::path::Path;

use dienstwerk_core::domain::checkouts::validate_payload;
use dienstwerk_core::io::checkout_codec::{FileScanner, is_checkout_text};
use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::object::{Name, Object};
use image::{DynamicImage, GrayImage, ImageDecoder, ImageReader};
use rxing::common::HybridBinarizer;
use rxing::multi::{GenericMultipleBarcodeReader, MultipleBarcodeReader};
use rxing::{BarcodeFormat, BinaryBitmap, DecodeHints, Luma8Source, MultiUseMultiFormatReader};
use serde_json::Value;

/// Scale PDF pages are rendered at for QR detection: 200 dpi, like the Python version (PDF unit = 1/72 inch).
const RENDER_SCALE: f32 = 200.0 / 72.0;

/// Check-out QR texts found in a greyscale image; tries once more enlarged if nothing is found (small or soft
/// photos) – like the Python version with zxing-cpp.
pub fn qr_texts_from_image(gray: &GrayImage) -> Vec<String> {
    let found = decode(gray);
    if !found.is_empty() {
        return found;
    }
    let (w, h) = gray.dimensions();
    if u64::from(w) * u64::from(h) * 4 > MAX_PIXELS {
        return found;
    }
    decode(&image::imageops::resize(
        gray,
        w * 2,
        h * 2,
        image::imageops::FilterType::CatmullRom,
    ))
}

/// Upper limit for an enlarged image (memory and time).
const MAX_PIXELS: u64 = 80_000_000;

fn decode(gray: &GrayImage) -> Vec<String> {
    let Ok(source) = Luma8Source::new(gray.as_raw().clone(), gray.width(), gray.height()) else {
        return Vec::new();
    };
    let mut reader = GenericMultipleBarcodeReader::new(MultiUseMultiFormatReader::default());
    let hints = DecodeHints {
        TryHarder: Some(true),
        PossibleFormats: Some([BarcodeFormat::QR_CODE].into()),
        ..DecodeHints::default()
    };
    reader
        .decode_multiple_with_hints(&mut BinaryBitmap::new(HybridBinarizer::new(source)), &hints)
        .unwrap_or_default()
        .into_iter()
        .map(|r| r.getText().to_owned())
        .filter(|text| is_checkout_text(text))
        .collect()
}

fn load_pdf(path: &Path) -> Result<Pdf, String> {
    let data = std::fs::read(path).map_err(|e| e.to_string())?;
    Pdf::new(data).map_err(|e| format!("keine lesbare PDF-Datei ({e:?})"))
}

fn pdf_pages(pdf: &Pdf) -> Vec<GrayImage> {
    let pixmaps = hayro::render_pdf(pdf, RENDER_SCALE, InterpreterSettings::default(), None).unwrap_or_default();
    pixmaps
        .into_iter()
        .map(|p| {
            let (w, h) = (u32::from(p.width()), u32::from(p.height()));
            // rendered on white, so the colours are not premultiplied by a partial alpha
            let luma: Vec<u8> = p
                .data()
                .iter()
                .map(|px| {
                    let y = (u32::from(px.r) * 299 + u32::from(px.g) * 587 + u32::from(px.b) * 114) / 1000;
                    u8::try_from(y).unwrap_or(u8::MAX)
                })
                .collect();
            GrayImage::from_raw(w, h, luma).unwrap_or_default()
        })
        .collect()
}

fn load_image(path: &Path) -> Result<GrayImage, String> {
    let reader = ImageReader::open(path)
        .and_then(ImageReader::with_guessed_format)
        .map_err(|e| e.to_string())?;
    let mut decoder = reader.into_decoder().map_err(|e| e.to_string())?;
    let orientation = decoder.orientation().ok();
    let mut img = DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
    if let Some(o) = orientation {
        img.apply_orientation(o);
    }
    Ok(img.to_luma8())
}

/// Reads embedded data and QR codes; plugs into `checkout_codec::read_files`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Scanner;

impl FileScanner for Scanner {
    fn embedded(&self, path: &Path) -> Result<Vec<Value>, String> {
        let pdf = load_pdf(path)?;
        let mut found = Vec::new();
        for object in pdf.objects() {
            let Object::Stream(stream) = object else { continue };
            let is_file = stream
                .dict()
                .get::<Name<'_>>(b"Type")
                .is_some_and(|t| t.as_str() == "EmbeddedFile");
            if !is_file {
                continue;
            }
            let Ok(data) = stream.decoded() else { continue };
            if let Ok(payload) = serde_json::from_slice::<Value>(&data)
                && validate_payload(&payload).is_ok()
            {
                found.push(payload);
            }
        }
        Ok(found)
    }

    fn qr_texts(&self, path: &Path) -> Result<Vec<String>, String> {
        let is_pdf = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
        if is_pdf {
            let pdf = load_pdf(path)?;
            Ok(pdf_pages(&pdf).iter().flat_map(qr_texts_from_image).collect())
        } else {
            Ok(qr_texts_from_image(&load_image(path)?))
        }
    }
}
