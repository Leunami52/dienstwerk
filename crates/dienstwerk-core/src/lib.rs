//! Dienstwerk core: everything except the user interface (ROADMAP.md phase B).
//!
//! The data folder stays byte-compatible with Dienstwerk 1.x: same SQLite schema and migrations, same sync
//! protocol, same export and check-out formats. Shared assets are embedded from the places the Python version
//! uses them, so both always agree.

pub mod config;
pub mod datasets;
pub mod db;
pub mod domain;
pub mod forms;
pub mod fsutil;
pub mod input;
pub mod io;
pub mod legacy;
pub mod migrations;
pub mod model;
pub mod profile;
pub mod setup;
pub mod sync;
pub mod types;

/// Version of this program (2.0 pre-releases while the port is in progress).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
