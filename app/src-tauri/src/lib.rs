//! Dienstwerk desktop app (ROADMAP.md phase C): one window around `dienstwerk-core`.
//!
//! Closing the window publishes pending changes and ends the program; a second start brings the running window
//! to the front; everything is logged to a file; failures show a message instead of the window disappearing.

mod api;
mod checkouts;
mod datasets;
mod error;
mod history;
mod legacy;
mod mail;
mod misc;
mod payments;
mod places;
mod prefs;
mod requests;
mod services;
mod session;
mod templates;
mod update;
mod wizard;

use std::sync::Mutex;

use tauri::{Manager, WindowEvent};
use tauri_plugin_log::{Target, TargetKind};

use crate::session::{AppState, Session};

/// Log failures that would otherwise go unnoticed (panics outside commands).
fn install_panic_hook() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        log::error!("Absturz: {info}");
        default(info);
    }));
}

fn focus_main(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// Every command the window may call.
fn commands() -> impl Fn(tauri::ipc::Invoke<tauri::Wry>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![
        api::app_info,
        api::status,
        api::sync_now,
        api::license_text,
        api::guide_path,
        wizard::wizard_info,
        wizard::inspect_folder,
        wizard::setup_data_set,
        wizard::get_profile,
        wizard::save_profile,
        wizard::import_csv_files,
        datasets::list_datasets,
        datasets::switch_dataset,
        datasets::add_dataset,
        datasets::update_dataset,
        datasets::remove_dataset,
        services::entry_context,
        services::list_services,
        services::check_service,
        services::save_service,
        services::get_service,
        services::delete_service,
        services::restore_service,
        services::export_services_csv,
        services::save_series,
        update::get_update_check,
        update::set_update_check,
        services::delete_services,
        services::restore_services,
        services::list_trash,
        services::mark_paid_today,
        services::delete_payment,
        places::get_catalog,
        places::save_venue,
        places::delete_venue,
        places::save_payer,
        places::delete_payer,
        requests::list_requests,
        requests::request_detail,
        requests::submit_request,
        requests::unsubmit_request,
        requests::void_request,
        requests::regenerate_request,
        requests::request_selection,
        requests::request_preview,
        requests::generate_requests,
        requests::mark_manual,
        requests::resolve_day_limit,
        payments::list_payments,
        payments::payment_candidates,
        payments::create_payment,
        payments::pay_request,
        payments::payment_detail,
        payments::update_payment,
        payments::add_to_payment,
        payments::match_payment_amount,
        payments::unlink_from_payment,
        misc::overview,
        misc::acknowledge_arrived,
        history::undo_state,
        history::undo,
        history::redo,
        misc::get_settings,
        misc::save_settings,
        misc::sync_info,
        misc::acknowledge_merges,
        misc::auto_sync,
        checkouts::list_checkouts,
        checkouts::create_checkout,
        checkouts::checkout_detail,
        checkouts::restore_check,
        checkouts::restore_apply,
        checkouts::save_csv_template,
        mail::mail_draft,
        templates::template_status,
        templates::import_templates,
        legacy::remove_legacy_launcher,
        legacy::dismiss_legacy_hint,
        prefs::get_theme,
        prefs::set_theme,
    ]
}

pub fn run() {
    install_panic_hook();
    // On Wayland the desktop shows a window's icon from the menu entry named like the window's application id
    // (by default the binary name, "dienstwerk-app"); the packages install `Dienstwerk.desktop`. So the program
    // calls itself "Dienstwerk" – also its X11 window class (`StartupWMClass` of the menu entry).
    #[cfg(target_os = "linux")]
    glib::set_prgname(Some("Dienstwerk"));
    let result = tauri::Builder::default()
        // must be the first plugin: a second start only focuses the running window
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| focus_main(app)))
        .plugin(
            tauri_plugin_log::Builder::new()
                .targets([
                    Target::new(TargetKind::LogDir {
                        file_name: Some("dienstwerk".into()),
                    }),
                    Target::new(TargetKind::Stdout),
                ])
                .level(log::LevelFilter::Info)
                .build(),
        )
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(AppState(Mutex::new(Session::closed())))
        .setup(|app| {
            log::info!("Dienstwerk {} startet", dienstwerk_core::VERSION);
            let state = app.state::<AppState>();
            *state.lock() = Session::open_recent();
            prefs::apply_to_window(app, &prefs::theme());
            prefs::restore_window(app);
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { .. } = event {
                log::info!("Fenster wird geschlossen – Änderungen werden übertragen");
                prefs::remember_window(window);
                window.state::<AppState>().close();
            }
        })
        .invoke_handler(commands())
        .run(tauri::generate_context!());
    if let Err(e) = result {
        log::error!("Dienstwerk konnte nicht starten: {e}");
        eprintln!("Dienstwerk konnte nicht starten: {e}");
        std::process::exit(1);
    }
}
