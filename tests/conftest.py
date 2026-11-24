from __future__ import annotations

import shutil
import sqlite3
from pathlib import Path

import pytest

from dienstbuch import APP_ID
from dienstbuch.config import Device
from dienstbuch.db.connection import connect
from dienstbuch.db.migrate import migrate
from dienstbuch.db.schema import set_meta
from dienstbuch.domain import catalog, services
from dienstbuch.sync.store import CANONICAL_NAME, Store


class Env:
    def __init__(self, tmp: Path) -> None:
        self.tmp = tmp

    def store(self, device: str, data_dir: Path) -> Store:
        return Store(data_dir, self.tmp / "state" / device, Device(id=device, name=device))


@pytest.fixture
def env(tmp_path: Path) -> Env:
    return Env(tmp_path)


@pytest.fixture
def db(tmp_path: Path) -> sqlite3.Connection:
    conn = connect(tmp_path / "test.sqlite")
    migrate(conn)
    set_meta(conn, "app_id", APP_ID)
    set_meta(conn, "dataset_id", "test")
    yield conn
    conn.close()


def add_service(store: Store, date: str, venue: str = "Eidenberg", **kwargs) -> str:
    with store.transaction() as conn:
        venue_id = catalog.ensure_venue(conn, venue)
        return services.create_service(conn, date=date, venue_id=venue_id, **kwargs)


def rows(store: Store, sql: str, params: tuple = ()) -> list[tuple]:
    with store.read() as conn:
        return [tuple(r) for r in conn.execute(sql, params)]


def sync_files(src: Path, dst: Path, *, conflict: bool = False) -> None:
    """Simulate a file-sync tool copying everything from src to dst.

    With `conflict=True`, a canonical file that already exists in dst is kept and the incoming one is
    stored as a Syncthing-style conflict copy.
    """
    for path in src.rglob("*"):
        if not path.is_file():
            continue
        rel = path.relative_to(src)
        target = dst / rel
        if rel.name == CANONICAL_NAME and conflict and target.exists():
            target = dst / "dienstbuch.sync-conflict-20261124-120000-ABCDEFG.sqlite"
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(path, target)
