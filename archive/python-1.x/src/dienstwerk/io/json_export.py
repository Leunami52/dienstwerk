"""Canonical JSON export and lossless restore (DESIGN.md §8.3, §9).

Every future version must be able to restore every older format/schema version.
"""

from __future__ import annotations

import json
import sqlite3
from pathlib import Path

from .. import APP_ID, __version__
from ..db.connection import transaction
from ..db.migrate import SCHEMA_VERSION, migrate, schema_version
from ..db.schema import TABLES, columns, get_meta, set_meta, table_names
from ..util import new_id, utc_now

FORMAT = "dienstwerk-export"
LEGACY_FORMATS = ("dienstbuch-export",)   # exports written until 1.1 – still restorable
FORMAT_VERSION = 1


class ExportFormatError(Exception):
    pass


def build(conn: sqlite3.Connection) -> dict:
    tables = {}
    for t in TABLES:
        order = ", ".join(t.pk)
        tables[t.name] = [dict(r) for r in conn.execute(f"SELECT * FROM {t.name} ORDER BY {order}")]
    return {
        "format": FORMAT,
        "format_version": FORMAT_VERSION,
        "app_version": __version__,
        "schema_version": schema_version(conn),
        "dataset_id": get_meta(conn, "dataset_id"),
        "generation": get_meta(conn, "generation"),
        "tables": tables,
    }


def dumps(conn: sqlite3.Connection) -> str:
    return json.dumps(build(conn), ensure_ascii=False, indent=1, sort_keys=True) + "\n"


def load(path: Path) -> dict:
    try:
        data = json.loads(Path(path).read_text(encoding="utf-8"))
    except (OSError, ValueError) as e:
        raise ExportFormatError(f"Exportdatei kann nicht gelesen werden: {e}") from e
    _validate(data)
    return data


def _validate(data: object) -> None:
    if not isinstance(data, dict) or data.get("format") not in (FORMAT, *LEGACY_FORMATS):
        raise ExportFormatError("Das ist keine Dienstwerk-Exportdatei.")
    version = data.get("format_version")
    if not isinstance(version, int) or version > FORMAT_VERSION:
        raise ExportFormatError(f"Exportformat-Version {version} wird von dieser Programmversion nicht unterstützt.")
    schema = data.get("schema_version")
    if not isinstance(schema, int) or not 1 <= schema <= SCHEMA_VERSION:
        raise ExportFormatError(f"Schema-Version {schema} wird von dieser Programmversion nicht unterstützt.")
    if not isinstance(data.get("tables"), dict):
        raise ExportFormatError("Exportdatei enthält keine Tabellen.")


def restore(conn: sqlite3.Connection, data: dict) -> None:
    """Recreate a dataset from an export in an empty database (gets a new dataset id)."""
    _validate(data)
    if schema_version(conn) != 0:
        raise ExportFormatError("Die Zieldatenbank ist nicht leer.")
    migrate(conn, target=data["schema_version"])
    known_tables = table_names(conn) - {"meta"}
    with transaction(conn):
        conn.execute("PRAGMA defer_foreign_keys = ON")
        for name, rows in data["tables"].items():
            if name not in known_tables:
                raise ExportFormatError(f"Unbekannte Tabelle „{name}“ in der Exportdatei.")
            if not rows:
                continue
            allowed = set(columns(conn, name))
            cols = list(rows[0].keys())
            if not set(cols) <= allowed:
                raise ExportFormatError(f"Unbekannte Spalten in „{name}“: {sorted(set(cols) - allowed)}")
            conn.executemany(
                f"INSERT INTO {name} ({', '.join(cols)}) VALUES ({', '.join('?' * len(cols))})",
                [tuple(row.get(c) for c in cols) for row in rows],
            )
        set_meta(conn, "app_id", APP_ID)
        set_meta(conn, "dataset_id", new_id())
        set_meta(conn, "created_at", utc_now())
        set_meta(conn, "generation", "")
        set_meta(conn, "restored_from", f"{data.get('dataset_id')}@{data.get('generation')}")
    migrate(conn)
