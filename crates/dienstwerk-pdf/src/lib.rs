//! Check-out PDFs (port of `reports/checkout_pdf.py` and the PDF/image parts of `io/checkout_codec.py`):
//! rendering with Typst, and reading check-out data back from PDFs, scans and photos. A separate crate, so the
//! core stays free of the (large) typesetting and imaging dependencies.

mod render;
mod scan;
mod view;

pub use render::{qr_svg, render_pdf};
pub use scan::{Scanner, qr_texts_from_image};
pub use view::{QR_PER_PAGE, local_time, view_model};

#[derive(Debug, thiserror::Error)]
pub enum PdfError {
    #[error("Der Check-out konnte nicht als PDF erstellt werden: {0}")]
    Render(String),
}

/// The PDF renderer in the form `checkouts::create` expects.
pub fn renderer(device: &str) -> impl FnOnce(&serde_json::Value) -> dienstwerk_core::domain::Result<Vec<u8>> + '_ {
    move |payload| render_pdf(payload, device).map_err(|e| dienstwerk_core::domain::DomainError::Invalid(e.to_string()))
}
