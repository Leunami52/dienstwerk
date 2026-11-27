//! Rendering a check-out with Typst: a minimal in-memory world (template, view model, payload and QR codes as
//! virtual files; fonts embedded in the program, so the PDF looks the same on every computer).

use std::collections::HashMap;
use std::sync::LazyLock;

use dienstwerk_core::domain::checkouts::payload_json;
use dienstwerk_core::io::checkout_codec::encode_qr_texts;
use qrcode::render::svg;
use qrcode::{EcLevel, QrCode};
use serde_json::Value;
use typst::diag::{FileError, FileResult, SourceDiagnostic};
use typst::foundations::{Bytes, Datetime, Duration};
use typst::syntax::{FileId, RootedPath, Source, VirtualPath, VirtualRoot};
use typst::text::{Font, FontBook};
use typst::utils::LazyHash;
use typst::{Library, LibraryExt, World, WorldExt};
use typst_layout::PagedDocument;

use crate::PdfError;
use crate::view::{Code, view_model};

const TEMPLATE: &str = include_str!("checkout.typ");
const FONTS: [&[u8]; 3] = [
    include_bytes!("../assets/fonts/LiberationSans-Regular.ttf"),
    include_bytes!("../assets/fonts/LiberationSans-Bold.ttf"),
    include_bytes!("../assets/fonts/LiberationMono-Regular.ttf"),
];

struct Shared {
    library: LazyHash<Library>,
    book: LazyHash<FontBook>,
    fonts: Vec<Font>,
}

static SHARED: LazyLock<Shared> = LazyLock::new(|| {
    let fonts: Vec<Font> = FONTS.iter().flat_map(|data| Font::iter(Bytes::new(*data))).collect();
    Shared {
        library: LazyHash::new(Library::default()),
        book: LazyHash::new(FontBook::from_fonts(&fonts)),
        fonts,
    }
});

fn file_id(path: &str) -> Result<FileId, PdfError> {
    let vpath = VirtualPath::new(path).map_err(|e| PdfError::Render(format!("{e:?}")))?;
    Ok(RootedPath::new(VirtualRoot::Project, vpath).intern())
}

struct CheckoutWorld {
    main: FileId,
    source: Source,
    files: HashMap<FileId, Bytes>,
}

impl World for CheckoutWorld {
    fn library(&self) -> &LazyHash<Library> {
        &SHARED.library
    }

    fn book(&self) -> &LazyHash<FontBook> {
        &SHARED.book
    }

    fn main(&self) -> FileId {
        self.main
    }

    fn source(&self, id: FileId) -> FileResult<Source> {
        if id == self.main {
            Ok(self.source.clone())
        } else {
            Err(FileError::NotSource)
        }
    }

    fn file(&self, id: FileId) -> FileResult<Bytes> {
        self.files
            .get(&id)
            .cloned()
            .ok_or_else(|| FileError::NotFound(id.get().vpath().get_without_slash().into()))
    }

    fn font(&self, index: usize) -> Option<Font> {
        SHARED.fonts.get(index).cloned()
    }

    fn today(&self, _offset: Option<Duration>) -> Option<Datetime> {
        None
    }
}

/// A QR code as SVG (alphanumeric mode, error correction M, quiet zone of 4 modules – like the Python version).
pub fn qr_svg(text: &str) -> Result<String, PdfError> {
    let code = QrCode::with_error_correction_level(text.as_bytes(), EcLevel::M)
        .map_err(|e| PdfError::Render(format!("QR-Code: {e}")))?;
    Ok(code
        .render::<svg::Color<'_>>()
        .quiet_zone(true)
        .min_dimensions(400, 400)
        .build())
}

fn messages(world: &CheckoutWorld, diagnostics: &[SourceDiagnostic]) -> String {
    diagnostics
        .iter()
        .map(|d| {
            let line = world
                .range(d.span)
                .and_then(|r| world.source.lines().byte_to_line(r.start))
                .map_or_else(String::new, |l| format!(" (Vorlage Zeile {})", l + 1));
            format!("{}{line}", d.message)
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// Render a check-out payload as a printable PDF with the data attached and printed as QR codes.
pub fn render_pdf(payload: &Value, device: &str) -> Result<Vec<u8>, PdfError> {
    let texts = encode_qr_texts(payload);
    let mut files = HashMap::new();
    let mut codes = Vec::new();
    for (i, text) in texts.iter().enumerate() {
        let name = format!("qr-{}.svg", i + 1);
        files.insert(file_id(&format!("/{name}"))?, Bytes::new(qr_svg(text)?.into_bytes()));
        codes.push(Code {
            file: name,
            part: i + 1,
            total: texts.len(),
        });
    }
    let view = view_model(payload, device, &codes).map_err(|e| PdfError::Render(e.to_string()))?;
    files.insert(file_id("/view.json")?, Bytes::new(view.to_string().into_bytes()));
    // the attachment as the Python version writes it: indented JSON without the final newline
    let attachment = payload_json(payload).trim_end_matches('\n').to_owned();
    files.insert(file_id("/payload.json")?, Bytes::new(attachment.into_bytes()));
    let main = file_id("/checkout.typ")?;
    let world = CheckoutWorld {
        main,
        source: Source::new(main, TEMPLATE.to_owned()),
        files,
    };
    let document: PagedDocument = typst::compile(&world)
        .output
        .map_err(|errors| PdfError::Render(messages(&world, &errors)))?;
    typst_pdf::pdf(&document, &typst_pdf::PdfOptions::default())
        .map_err(|errors| PdfError::Render(messages(&world, &errors)))
}
