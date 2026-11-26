"""Schema migrations: numbered SQL files in `dienstwerk/db/migrations`, tracked via PRAGMA user_version.

Rules: released migration files are never edited; changes always come as a new file.

A migration that rebuilds a table (SQLite can't alter constraints) starts with the line
`-- migrate: foreign_keys=off`. It then runs with foreign-key enforcement switched off, as SQLite's documented
procedure requires, and must pass `PRAGMA foreign_key_check` before it is committed.
"""

from __future__ import annotations

import re
import sqlite3
from importlib import resources

_NAME = re.compile(r"^(\d{4})_[a-z0-9_]+\.sql$")
_FK_OFF = "-- migrate: foreign_keys=off"


class MigrationError(Exception):
    pass


class SchemaTooNew(Exception):
    def __init__(self, found: int, supported: int) -> None:
        super().__init__(
            f"Der Datenbestand hat Schema-Version {found}, diese Programmversion kennt nur bis {supported}. "
            "Bitte dienstwerk aktualisieren (uv tool upgrade dienstwerk)."
        )
        self.found = found
        self.supported = supported


def _load_migrations() -> list[tuple[int, str, str]]:
    found = []
    for entry in resources.files("dienstwerk.db.migrations").iterdir():
        if m := _NAME.match(entry.name):
            found.append((int(m.group(1)), entry.name, entry.read_text(encoding="utf-8")))
    found.sort()
    numbers = [n for n, _, _ in found]
    if numbers != list(range(1, len(numbers) + 1)):
        raise RuntimeError(f"Migrationen sind nicht lückenlos nummeriert: {numbers}")
    return found


MIGRATIONS = _load_migrations()
SCHEMA_VERSION = MIGRATIONS[-1][0]


def schema_version(conn: sqlite3.Connection) -> int:
    return conn.execute("PRAGMA user_version").fetchone()[0]


def migrate(conn: sqlite3.Connection, target: int | None = None) -> list[int]:
    """Apply all pending migrations (up to `target`), each in its own transaction."""
    target = SCHEMA_VERSION if target is None else target
    current = schema_version(conn)
    if current > SCHEMA_VERSION:
        raise SchemaTooNew(current, SCHEMA_VERSION)
    applied = []
    for number, _name, sql in MIGRATIONS:
        if number <= current or number > target:
            continue
        rebuild = sql.startswith(_FK_OFF)
        fk_before = conn.execute("PRAGMA foreign_keys").fetchone()[0]
        try:
            if rebuild:
                conn.execute("PRAGMA foreign_keys = OFF")   # only effective outside a transaction
                conn.executescript(f"BEGIN IMMEDIATE;\n{sql}\nPRAGMA user_version = {number};\n")
                if broken := conn.execute("PRAGMA foreign_key_check").fetchall():
                    raise MigrationError(f"Migration {number}: {len(broken)} ungültige Verweise – nichts geändert.")
                conn.execute("COMMIT")
            else:
                conn.executescript(f"BEGIN IMMEDIATE;\n{sql}\nPRAGMA user_version = {number};\nCOMMIT;\n")
        except BaseException:
            if conn.in_transaction:
                conn.execute("ROLLBACK")
            raise
        finally:
            if rebuild:
                conn.execute(f"PRAGMA foreign_keys = {'ON' if fk_before else 'OFF'}")
        applied.append(number)
    return applied
