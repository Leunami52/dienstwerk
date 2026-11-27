//! Dienstwerk command line (port of `dienstwerk/cli.py`): same commands, same German output, same exit codes.
//!
//! Not ported: `serve` (the web interface – replaced by the desktop app, phase C) and `launcher` (menu entries –
//! created by the packages, phase E).

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{CommandFactory, FromArgMatches, Parser, Subcommand, ValueEnum};
use dienstwerk_core::config::{self, Config};
use dienstwerk_core::db::{self, get_meta};
use dienstwerk_core::domain::checkouts;
use dienstwerk_core::domain::form_rules;
use dienstwerk_core::domain::services::status_label;
use dienstwerk_core::domain::{DomainError, rules, settings};
use dienstwerk_core::io::csv_import::{ImportReport, import_csv};
use dienstwerk_core::io::{exports, json_export};
use dienstwerk_core::migrations::SCHEMA_VERSION;
use dienstwerk_core::model::ServiceView;
use dienstwerk_core::sync::store::{Store, StoreError};
use dienstwerk_core::types::{Cents, CheckoutKind, Date, ServiceStatus, Settlement};

#[derive(Parser)]
#[command(
    name = "dienstwerk",
    about = "Dienstwerk – Kirchendienste, Anforderungen und Zahlungen."
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Gerät einrichten: neuen Datenbestand anlegen oder bestehendem beitreten
    Init {
        /// synchronisierter Datenordner, z. B. ~/Sync/Dienstwerk
        data_dir: PathBuf,
        /// neuen, leeren Datenbestand anlegen
        #[arg(long)]
        new: bool,
        /// Name dieses Geräts (Standard: Rechnername)
        #[arg(long)]
        device_name: Option<String>,
        /// vorhandenen lokalen Datenbestand sichern und ersetzen
        #[arg(long)]
        force: bool,
    },
    /// Zustand von Datenbestand und Synchronisation anzeigen
    Status,
    /// mit dem Datenordner synchronisieren
    Sync,
    #[command(about = "Papieraufzeichnungen aus CSV importieren (siehe CSV_IMPORT_GUIDE.md)")]
    Import {
        /// services.csv
        services: PathBuf,
        /// venues.csv (Orte und Zahler)
        #[arg(long)]
        venues: Option<PathBuf>,
        /// unbekannte Orte/Zahler automatisch anlegen
        #[arg(long)]
        auto_venues: bool,
        /// nur prüfen, nichts speichern
        #[arg(long)]
        dry_run: bool,
    },
    /// JSON- und CSV-Export schreiben (geschieht auch automatisch)
    Export {
        /// Zielordner (Standard: <Datenordner>/export)
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Datenbestand aus einem JSON-Export in einem leeren Ordner wiederherstellen
    Restore {
        export_file: PathBuf,
        data_dir: PathBuf,
        /// vorhandenen lokalen Datenbestand sichern und ersetzen
        #[arg(long)]
        force: bool,
    },
    /// Dienste auflisten
    List {
        /// nur dieses Jahr
        #[arg(long)]
        year: Option<i32>,
        /// nur dieser Ort
        #[arg(long)]
        venue: Option<String>,
        /// nur dieser Status
        #[arg(long, value_enum)]
        status: Option<StatusArg>,
    },
    /// Datenbestand prüfen (Integrität, Limits, Zahlungsbeträge)
    Doctor,
    /// Check-out (PDF zum Archivieren) erstellen
    Checkout {
        /// vollständig statt nur Neues/Geändertes
        #[arg(long)]
        full: bool,
    },
    /// Hinweise aus Zusammenführungen als gelesen markieren
    Ack,
}

#[derive(Clone, Copy, ValueEnum)]
enum StatusArg {
    Offen,
    Entwurf,
    Angefordert,
    Bezahlt,
    Erledigt,
}

impl StatusArg {
    fn status(self) -> ServiceStatus {
        match self {
            StatusArg::Offen => ServiceStatus::Open,
            StatusArg::Entwurf => ServiceStatus::Draft,
            StatusArg::Angefordert => ServiceStatus::Requested,
            StatusArg::Bezahlt => ServiceStatus::Paid,
            StatusArg::Erledigt => ServiceStatus::Settled,
        }
    }
}

/// Order of the status labels in summaries (as in the Python version).
const STATUS_ORDER: [ServiceStatus; 5] = [
    ServiceStatus::Open,
    ServiceStatus::Draft,
    ServiceStatus::Requested,
    ServiceStatus::Paid,
    ServiceStatus::Settled,
];

/// A failed command: the message is printed as `Fehler: …` (exit code 1).
#[derive(Debug)]
struct Failure(String);

impl<E: std::fmt::Display> From<E> for Failure {
    fn from(e: E) -> Self {
        Failure(e.to_string())
    }
}

type Outcome = Result<u8, Failure>;

fn err(text: &str) {
    eprintln!("{text}");
}

fn print_messages(store: &mut Store) {
    for message in store.messages.drain(..) {
        err(&format!("Hinweis: {message}"));
    }
}

fn local_time(iso: Option<&str>) -> String {
    iso.map_or_else(|| "–".to_owned(), dienstwerk_pdf::local_time)
}

fn fmt_date(date: Option<Date>) -> String {
    date.map(|d| d.german()).unwrap_or_default()
}

/// `~/x` expanded and made absolute (like Python's `expanduser().resolve()`).
fn resolve(path: &Path) -> PathBuf {
    let path = config::expand_user(path);
    std::fs::canonicalize(&path).unwrap_or_else(|_| std::path::absolute(&path).unwrap_or(path))
}

/// Open the configured dataset, run `f`, then print the store's notes.
fn with_store(f: impl FnOnce(&mut Store) -> Outcome) -> Outcome {
    let cfg = config::load_config()?;
    let Some(data_dir) = cfg.data_dir else {
        return Err(Failure(
            "Noch nicht eingerichtet. Zuerst: dienstwerk init <Datenordner> [--new]".to_owned(),
        ));
    };
    let sdir = config::state_dir()?;
    let device = config::load_or_create_device(&sdir, None)?;
    let mut store = Store::new(data_dir, sdir, device)?;
    let result = store.open().map_err(Failure::from).and_then(|()| f(&mut store));
    print_messages(&mut store);
    result
}

fn width(text: &str) -> usize {
    text.chars().count()
}

fn table(headers: &[&str], rows: &[Vec<String>], right: &[usize]) -> String {
    let widths: Vec<usize> = headers
        .iter()
        .enumerate()
        .map(|(i, h)| rows.iter().map(|r| width(&r[i])).max().unwrap_or(0).max(width(h)))
        .collect();
    let fmt = |cells: Vec<&str>| {
        cells
            .iter()
            .zip(&widths)
            .enumerate()
            .map(|(i, (c, w))| {
                let pad = " ".repeat(w.saturating_sub(width(c)));
                if right.contains(&i) {
                    format!("{pad}{c}")
                } else {
                    format!("{c}{pad}")
                }
            })
            .collect::<Vec<_>>()
            .join("  ")
            .trim_end()
            .to_owned()
    };
    let mut lines = vec![fmt(headers.to_vec())];
    lines.push(widths.iter().map(|w| "─".repeat(*w)).collect::<Vec<_>>().join("  "));
    lines.extend(rows.iter().map(|r| fmt(r.iter().map(String::as_str).collect())));
    lines.join("\n")
}

// ---------------------------------------------------------------- commands

fn cmd_init(data_dir: &Path, new: bool, device_name: Option<&str>, force: bool) -> Outcome {
    let shown = data_dir.display().to_string();
    let data_dir = resolve(data_dir);
    let sdir = config::state_dir()?;
    let device = config::load_or_create_device(&sdir, device_name)?;
    let mut store = Store::new(&data_dir, sdir, device)?;
    let result = (|| -> Outcome {
        if store.has_working() && !force {
            let same = store.canonical_path().exists() && {
                let conn = db::connect(&store.canonical_path())?;
                get_meta(&conn, "dataset_id")? == store.dataset_id()?
            };
            if !same {
                err(
                    "Auf diesem Gerät existiert bereits ein lokaler Datenbestand, der nicht zu diesem Ordner passt.\n\
                     Mit --force wird er gesichert und ersetzt.",
                );
                return Ok(1);
            }
            config::save_config(&Config {
                data_dir: Some(data_dir.clone()),
                ..Config::default()
            })?;
            store.open()?;
            println!("Bereits eingerichtet – Datenordner: {}", data_dir.display());
            return Ok(0);
        }
        if store.canonical_path().exists() {
            if new {
                err(&format!(
                    "Im Ordner {} existiert bereits ein Datenbestand – --new ist nicht möglich.",
                    data_dir.display()
                ));
                return Ok(1);
            }
            store.join()?;
            println!(
                "Gerät „{}“ ist dem Datenbestand in {} beigetreten.",
                store.device().name,
                data_dir.display()
            );
        } else {
            if !new {
                err(&format!(
                    "Im Ordner {} wurde kein Datenbestand gefunden.\nNeuen anlegen mit: dienstwerk init {shown} --new",
                    data_dir.display()
                ));
                return Ok(1);
            }
            store.create_new()?;
            println!("Neuer Datenbestand angelegt in {}.", data_dir.display());
        }
        config::save_config(&Config {
            data_dir: Some(data_dir.clone()),
            ..Config::default()
        })?;
        Ok(0)
    })();
    print_messages(&mut store);
    result
}

fn cmd_status(store: &mut Store) -> Outcome {
    let conn = store.read()?;
    let mut counts = std::collections::BTreeMap::new();
    for s in ServiceView::all(&conn)? {
        *counts.entry(s.status).or_insert(0_usize) += 1;
    }
    let total: usize = counts.values().sum();
    let detail: Vec<String> = STATUS_ORDER
        .iter()
        .filter_map(|s| counts.get(s).map(|n| format!("{}: {n}", status_label(*s))))
        .collect();
    let reachable = if store.data_dir_available() {
        "erreichbar"
    } else {
        "NICHT erreichbar"
    };
    println!("Datenordner:      {} ({reachable})", store.data_dir().display());
    println!("Gerät:            {}", store.device().name);
    println!(
        "Datenbestand:     {}",
        get_meta(&conn, "dataset_id")?.unwrap_or_else(|| "None".to_owned())
    );
    println!("Schema-Version:   {}", db::schema_version(&conn)?);
    println!(
        "Letzter Stand:    {} von {}",
        local_time(get_meta(&conn, "written_at")?.as_deref()),
        get_meta(&conn, "written_by_device")?
            .filter(|d| !d.is_empty())
            .unwrap_or_else(|| "–".to_owned())
    );
    println!(
        "Unveröffentlicht: {}",
        if store.dirty() {
            "ja – wird beim nächsten Sync übertragen"
        } else {
            "nein"
        }
    );
    let detail = if detail.is_empty() {
        String::new()
    } else {
        format!(" ({})", detail.join(", "))
    };
    println!("Dienste:          {total}{detail}");
    if store.read_only {
        println!("Modus:            NUR LESEN (Programm-Update nötig)");
    }
    let mut stmt = conn.prepare(
        "SELECT happened_at, device, details_json FROM merge_log WHERE acknowledged = 0 ORDER BY happened_at",
    )?;
    let logs: Vec<(String, String, String)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    if !logs.is_empty() {
        println!(
            "\nZusammenführungen mit Hinweisen ({}) – bestätigen mit „dienstwerk ack“:",
            logs.len()
        );
        for (happened_at, device, details) in logs {
            println!("  {} auf {device}:", local_time(Some(&happened_at)));
            let details: serde_json::Value = serde_json::from_str(&details).unwrap_or_default();
            for line in details["summary"].as_array().into_iter().flatten() {
                println!("    – {}", line.as_str().unwrap_or_default());
            }
        }
    }
    Ok(0)
}

#[allow(clippy::unnecessary_wraps)] // same signature as the other commands (run through `with_store`)
fn cmd_sync(store: &mut Store) -> Outcome {
    println!(
        "{}",
        if store.dirty() {
            "Änderungen konnten noch nicht übertragen werden."
        } else {
            "Synchronisiert."
        }
    );
    Ok(0)
}

fn print_report(report: &ImportReport) {
    for issue in &report.errors {
        err(&format!("FEHLER   {issue}"));
    }
    for issue in &report.warnings {
        err(&format!("Warnung  {issue}"));
    }
    for info in &report.infos {
        err(&format!("Info     {info}"));
    }
}

fn cmd_import(store: &mut Store, services: &Path, venues: Option<&Path>, auto_venues: bool, dry_run: bool) -> Outcome {
    let today = Date::today();
    let report = import_csv(&store.read()?, services, venues, auto_venues, true, today)?;
    print_report(&report);
    if !report.ok() {
        err(&format!(
            "\n{} Fehler – es wurde nichts importiert.",
            report.errors.len()
        ));
        return Ok(2);
    }
    if dry_run {
        println!(
            "\nProbelauf ohne Fehler: {}. Es wurde nichts gespeichert.",
            report.summary()
        );
        return Ok(0);
    }
    store.snapshot("pre-import")?;
    let final_report = store.transaction(|tx| -> Result<ImportReport, DomainError> {
        let final_report = import_csv(tx, services, venues, auto_venues, false, today)?;
        if !final_report.ok() {
            print_report(&final_report);
            return Err(StoreError::Other("Import abgebrochen – es wurde nichts gespeichert.".to_owned()).into());
        }
        Ok(final_report)
    })?;
    println!("\nImportiert: {}.", final_report.summary());
    Ok(0)
}

fn cmd_export(store: &mut Store, out: Option<&Path>) -> Outcome {
    let out = out.map_or_else(|| store.export_dir(), config::expand_user);
    for path in exports::write_all(&store.read()?, &out)? {
        println!("{}", path.display());
    }
    Ok(0)
}

fn cmd_restore(export_file: &Path, data_dir: &Path, force: bool) -> Outcome {
    let data = json_export::load(export_file)?;
    let data_dir = resolve(data_dir);
    if data_dir.exists() && std::fs::read_dir(&data_dir)?.next().is_some() {
        err(&format!(
            "Der Ordner {} ist nicht leer. Wiederherstellung nur in einen leeren Ordner.",
            data_dir.display()
        ));
        return Ok(1);
    }
    let sdir = config::state_dir()?;
    let device = config::load_or_create_device(&sdir, None)?;
    let mut store = Store::new(&data_dir, sdir, device)?;
    let result = (|| -> Outcome {
        if store.has_working() && !force {
            err(
                "Auf diesem Gerät existiert bereits ein lokaler Datenbestand. Mit --force wird er gesichert und ersetzt.",
            );
            return Ok(1);
        }
        store.restore(&data)?;
        config::save_config(&Config {
            data_dir: Some(data_dir.clone()),
            ..Config::default()
        })?;
        println!(
            "Datenbestand aus {} wiederhergestellt in {}.",
            export_file.display(),
            data_dir.display()
        );
        Ok(0)
    })();
    print_messages(&mut store);
    result
}

fn cmd_list(store: &mut Store, year: Option<i32>, venue: Option<&str>, status: Option<StatusArg>) -> Outcome {
    let rows: Vec<ServiceView> = ServiceView::all(&store.read()?)?
        .into_iter()
        .filter(|r| year.is_none_or(|y| r.date.iso().get(..4) == Some(y.to_string().as_str())))
        .filter(|r| venue.is_none_or(|v| r.venue_name == v))
        .filter(|r| status.is_none_or(|s| r.status == s.status()))
        .collect();
    let lines: Vec<Vec<String>> = rows
        .iter()
        .map(|r| {
            let cash = if r.settlement == Settlement::Cash { " (bar)" } else { "" };
            let requested =
                matches!(r.status, ServiceStatus::Requested | ServiceStatus::Paid) && r.request_id.is_some();
            let or_yes = |d: Option<Date>| {
                Some(fmt_date(d))
                    .filter(|t| !t.is_empty())
                    .unwrap_or_else(|| "ja".to_owned())
            };
            vec![
                r.number.to_string(),
                r.date.german(),
                r.start_time.map(|t| t.text()).unwrap_or_default(),
                r.venue_name.clone(),
                r.fee.to_string(),
                format!("{}{cash}", status_label(r.status)),
                if requested {
                    or_yes(r.requested_on)
                } else {
                    String::new()
                },
                if r.status == ServiceStatus::Paid {
                    or_yes(r.paid_on)
                } else {
                    String::new()
                },
                r.note.as_deref().unwrap_or_default().chars().take(40).collect(),
            ]
        })
        .collect();
    let headers = [
        "Nr.",
        "Datum",
        "Beginn",
        "Ort",
        "Betrag",
        "Status",
        "angefordert",
        "bezahlt",
        "Notiz",
    ];
    println!("{}", table(&headers, &lines, &[0, 4]));
    let sum = |statuses: &[ServiceStatus]| {
        Cents(
            rows.iter()
                .filter(|r| statuses.contains(&r.status))
                .map(|r| r.fee.0)
                .sum(),
        )
    };
    println!(
        "\n{} Dienste · Summe {} · offen {} · angefordert {} · bezahlt {}",
        rows.len(),
        sum(&STATUS_ORDER),
        sum(&[ServiceStatus::Open, ServiceStatus::Draft]),
        sum(&[ServiceStatus::Requested]),
        sum(&[ServiceStatus::Paid])
    );
    Ok(0)
}

fn cmd_doctor(store: &mut Store) -> Outcome {
    let conn = store.read()?;
    let integrity: String = conn.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
    let mut stmt = conn.prepare("PRAGMA foreign_key_check")?;
    let fk = stmt.query_map([], |_| Ok(()))?.count();
    println!("Integrität der lokalen Kopie: {integrity}");
    println!(
        "Verweise:                     {}",
        if fk == 0 {
            "ok".to_owned()
        } else {
            format!("{fk} Fehler")
        }
    );
    let problems = u8::from(integrity != "ok") + u8::from(fk > 0);
    let gaps = rules::number_gaps(&conn)?;
    if !gaps.is_empty() {
        let shown: Vec<String> = gaps
            .iter()
            .map(|(a, b)| if a == b { a.to_string() } else { format!("{a}–{b}") })
            .collect();
        println!("Lücken in der Nummerierung:   {}", shown.join(", "));
    }
    for (date, payer_id, _total) in rules::day_totals_over_limit(&conn)? {
        if let Some(advice) = rules::day_limit_advice(&conn, date, None, None, payer_id.as_deref())? {
            println!("Warnung: Tageslimit – {}", advice.text());
        }
    }
    let year_limit = settings::get_cents(&conn, "limit_year_cents")?;
    let scope = if rules::limit_per_payer(&conn)? {
        "pro Zahler"
    } else {
        "für alle Zahler zusammen"
    };
    println!("Grenzen gelten {scope}.");
    for u in rules::year_limit_usage(&conn)? {
        let marker = if u.used() > year_limit {
            "  ← über der Jahresgrenze!"
        } else {
            ""
        };
        let who = u
            .payer
            .as_ref()
            .filter(|p| !p.is_empty())
            .map(|p| format!(" {p}"))
            .unwrap_or_default();
        println!(
            "{}{who}: Dienste {}, erhalten {} (Grenze {year_limit}){marker}",
            u.year, u.by_service_date, u.by_payment_date
        );
    }
    for o in form_rules::overlaps(&conn)? {
        println!("Warnung: Überschneidung – {}", o.text());
    }
    for p in rules::payment_mismatches(&conn)? {
        let date = Some(fmt_date(p.received_on))
            .filter(|d| !d.is_empty())
            .unwrap_or_else(|| "?".to_owned());
        println!(
            "Warnung: Zahlung vom {date} über {} – zugeordnete Dienste ergeben {}",
            p.amount, p.expected
        );
    }
    if problems == 0 {
        println!("\nKeine Fehler gefunden.");
        Ok(0)
    } else {
        println!("\n{problems} Fehler gefunden.");
        Ok(1)
    }
}

fn cmd_checkout(store: &mut Store, full: bool) -> Outcome {
    let kind = if full { CheckoutKind::Full } else { CheckoutKind::Delta };
    let (data_dir, device) = (store.data_dir().to_path_buf(), store.device().name.clone());
    let created = store.transaction(|tx| -> Result<checkouts::Created, DomainError> {
        checkouts::create(tx, kind, &data_dir, &[], dienstwerk_pdf::renderer(&device))
    })?;
    println!(
        "Check-out Nr. {} ({} Dienste): {}",
        created.number,
        created.count,
        data_dir.join(&created.pdf_file).display()
    );
    Ok(0)
}

fn cmd_ack(store: &mut Store) -> Outcome {
    let pending: i64 = store
        .read()?
        .query_row("SELECT COUNT(*) FROM merge_log WHERE acknowledged = 0", [], |r| {
            r.get(0)
        })?;
    if pending > 0 {
        store.transaction(|tx| -> Result<(), DomainError> {
            tx.execute("UPDATE merge_log SET acknowledged = 1 WHERE acknowledged = 0", [])?;
            Ok(())
        })?;
    }
    println!("{pending} Hinweis(e) bestätigt.");
    Ok(0)
}

fn run(command: Command) -> Outcome {
    match command {
        Command::Init {
            data_dir,
            new,
            device_name,
            force,
        } => cmd_init(&data_dir, new, device_name.as_deref(), force),
        Command::Restore {
            export_file,
            data_dir,
            force,
        } => cmd_restore(&export_file, &data_dir, force),
        Command::Status => with_store(cmd_status),
        Command::Sync => with_store(cmd_sync),
        Command::Import {
            services,
            venues,
            auto_venues,
            dry_run,
        } => with_store(|s| cmd_import(s, &services, venues.as_deref(), auto_venues, dry_run)),
        Command::Export { out } => with_store(|s| cmd_export(s, out.as_deref())),
        Command::List { year, venue, status } => with_store(|s| cmd_list(s, year, venue.as_deref(), status)),
        Command::Doctor => with_store(cmd_doctor),
        Command::Checkout { full } => with_store(|s| cmd_checkout(s, full)),
        Command::Ack => with_store(cmd_ack),
    }
}

fn main() -> ExitCode {
    let version = format!("{} (Schema {SCHEMA_VERSION})", dienstwerk_core::VERSION);
    let matches = Cli::command().version(&*version.leak()).get_matches();
    let cli = match Cli::from_arg_matches(&matches) {
        Ok(cli) => cli,
        Err(e) => e.exit(),
    };
    let code = match run(cli.command) {
        Ok(code) => code,
        Err(Failure(text)) => {
            err(&format!("Fehler: {text}"));
            1
        }
    };
    let _ = std::io::stdout().flush();
    ExitCode::from(code)
}
