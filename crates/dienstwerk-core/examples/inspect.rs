//! Read a database copy into the typed models and print counts (developer check, never writes the original).
//! Usage: cargo run --example inspect -- <path to a COPY of dienstwerk.sqlite>

use std::process::ExitCode;

use dienstwerk_core::db;
use dienstwerk_core::model::{PayRequest, Payer, Payment, Service, ServiceView, Venue, load_all};

fn run(path: &str) -> Result<(), db::DbError> {
    let conn = db::connect(std::path::Path::new(path))?;
    let applied = db::migrate(&conn)?;
    println!("Schema {} (migriert: {applied:?})", db::schema_version(&conn)?);
    println!(
        "Zahler {}, Orte {}, Zahlungen {}, Dienste {}, Anforderungen {}",
        load_all::<Payer>(&conn)?.len(),
        load_all::<Venue>(&conn)?.len(),
        load_all::<Payment>(&conn)?.len(),
        load_all::<Service>(&conn)?.len(),
        load_all::<PayRequest>(&conn)?.len()
    );
    let services = ServiceView::all(&conn)?;
    let total = dienstwerk_core::types::Cents::sum(services.iter().map(|s| s.fee));
    println!(
        "aktive Dienste {}, Summe {}",
        services.len(),
        total.map_or_else(|| "Überlauf".into(), |c| c.to_string())
    );
    Ok(())
}

fn main() -> ExitCode {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("Pfad zu einer Kopie der Datenbank angeben");
        return ExitCode::FAILURE;
    };
    match run(&path) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Fehler: {e}");
            ExitCode::FAILURE
        }
    }
}
