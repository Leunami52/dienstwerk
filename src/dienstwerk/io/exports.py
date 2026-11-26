from __future__ import annotations

import sqlite3
from pathlib import Path

from ..util import atomic_write_text
from . import csv_export, json_export


def write_all(conn: sqlite3.Connection, out_dir: Path) -> list[Path]:
    """Write dienstwerk.json, services.csv and venues.csv into `out_dir`."""
    files = {
        out_dir / "dienstwerk.json": json_export.dumps(conn),
        out_dir / "services.csv": csv_export.services_csv(conn),
        out_dir / "venues.csv": csv_export.venues_csv(conn),
    }
    for path, text in files.items():
        atomic_write_text(path, text)
    return list(files)
