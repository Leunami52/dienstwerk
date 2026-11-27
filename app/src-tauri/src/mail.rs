//! E-mail to a payer about requests (ROADMAP D-3): the draft shown in the dialog; the mail program does the
//! rest (`mailto:`), attachments are added there by hand (decision D8).

// Tauri hands state to commands by value (`State<'_, T>` is a cheap reference wrapper).
#![allow(clippy::needless_pass_by_value)]

use dienstwerk_core::domain::mail;
use serde::Serialize;
use tauri::State;
use ts_rs::TS;

use crate::error::{ApiResult, guarded};
use crate::session::AppState;

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct MailDraft {
    /// The payer's addresses (comma-separated; empty when none are stored).
    pub to: String,
    pub payer_id: String,
    pub payer_short: String,
    /// Every subject preset filled in; `subject` is the default one.
    pub subjects: Vec<String>,
    pub subject: String,
    pub body: String,
    /// Folder of the forms (to drag them into the mail), when they exist on this device.
    pub folder: Option<String>,
    pub files: Vec<String>,
}

#[tauri::command]
pub fn mail_draft(state: State<'_, AppState>, request_ids: Vec<String>) -> ApiResult<MailDraft> {
    let state = state.inner();
    guarded(std::panic::AssertUnwindSafe(|| {
        // the sender's name comes from the personal data of this device (may still be empty)
        let profile = dienstwerk_core::config::profile_path()
            .and_then(|p| dienstwerk_core::profile::load(&p))
            .unwrap_or_default();
        state.with_store(|store| {
            let data_dir = store.data_dir().to_path_buf();
            let conn = store.read()?;
            let r = mail::recipient(&conn, &request_ids, &profile.surname, &profile.given_name)?;
            let (presets, chosen) = mail::subjects(&conn)?;
            let files: Vec<std::path::PathBuf> = r
                .files
                .iter()
                .map(|f| data_dir.join(f))
                .filter(|p| p.exists())
                .collect();
            Ok(MailDraft {
                to: r.email.unwrap_or_default(),
                payer_id: r.payer_id,
                payer_short: r.context.payer_short.clone(),
                subjects: presets.iter().map(|p| mail::render(p, &r.context)).collect(),
                subject: mail::render(&chosen, &r.context),
                body: mail::render(&mail::body(&conn)?, &r.context),
                folder: files.first().and_then(|f| f.parent()).map(|d| d.display().to_string()),
                files: files.iter().map(|f| f.display().to_string()).collect(),
            })
        })
    }))
}
