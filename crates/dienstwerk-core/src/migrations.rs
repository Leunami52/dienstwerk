//! Schema migrations: the numbered SQL files of the Python version, embedded at compile time.
//!
//! Released migration files are never edited; a new schema version is a new file. Adding a file on the Python
//! side without listing it here makes the test `every_python_migration_is_embedded` fail.

/// One migration: its number (= schema version after applying it), file name and SQL text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Migration {
    pub number: u32,
    pub name: &'static str,
    pub sql: &'static str,
}

macro_rules! migration {
    ($number:literal, $name:literal) => {
        Migration {
            number: $number,
            name: $name,
            sql: include_str!(concat!("../../../src/dienstwerk/db/migrations/", $name)),
        }
    };
}

/// All migrations, in order.
pub const MIGRATIONS: &[Migration] = &[
    migration!(1, "0001_initial.sql"),
    migration!(2, "0002_request_form_fields.sql"),
    migration!(3, "0003_cash_settlement.sql"),
    migration!(4, "0004_quarterly_forms.sql"),
    migration!(5, "0005_twoday_forms.sql"),
];

/// Schema version a fully migrated database has.
pub const SCHEMA_VERSION: u32 = 5;

/// First line of a migration that rebuilds a table and must run with foreign keys switched off.
pub const FOREIGN_KEYS_OFF_MARKER: &str = "-- migrate: foreign_keys=off";

impl Migration {
    /// Does this migration need foreign-key enforcement switched off (table rebuild)?
    pub fn needs_foreign_keys_off(&self) -> bool {
        self.sql.starts_with(FOREIGN_KEYS_OFF_MARKER)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbered_without_gaps_and_matching_file_names() {
        for (i, m) in MIGRATIONS.iter().enumerate() {
            assert_eq!(m.number as usize, i + 1);
            assert!(m.name.starts_with(&format!("{:04}_", m.number)), "{}", m.name);
            assert_ne!(m.sql.trim(), "");
        }
        assert_eq!(MIGRATIONS.last().map(|m| m.number), Some(SCHEMA_VERSION));
    }

    #[test]
    fn only_the_rebuild_needs_foreign_keys_off() {
        let off: Vec<u32> = MIGRATIONS
            .iter()
            .filter(|m| m.needs_foreign_keys_off())
            .map(|m| m.number)
            .collect();
        assert_eq!(off, vec![5]);
    }
}
