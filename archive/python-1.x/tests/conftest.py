from __future__ import annotations

import shutil
import sqlite3
from pathlib import Path

import pytest

from dienstwerk import APP_ID
from dienstwerk.config import Device
from dienstwerk.db.connection import connect
from dienstwerk.db.migrate import migrate
from dienstwerk.db.schema import set_meta
from dienstwerk.domain import catalog, services
from dienstwerk.sync.store import CANONICAL_NAME, Store


# The diocese's form templates are not in git (not ours to distribute): tests that fill forms skip without them.
_FORMS = Path(__file__).parent.parent / "src" / "dienstwerk" / "forms" / "templates"
_HAVE_FORMS = all((_FORMS / t / "template.xlsx").is_file() for t in ("linz_kfp_v1", "linz_kfp_q_v1", "linz_kfp_2t_v1"))


def pytest_collection_modifyitems(config: pytest.Config, items: list[pytest.Item]) -> None:
    if _HAVE_FORMS:
        return
    skip = pytest.mark.skip(reason="the diocese's form templates are not in this working copy (not distributed)")
    for item in items:
        if "needs_forms" in item.keywords:
            item.add_marker(skip)


@pytest.fixture(autouse=True)
def _isolated_home(tmp_path_factory: pytest.TempPathFactory, monkeypatch: pytest.MonkeyPatch) -> None:
    """No test may read or write the real per-device folders (settings, personal data, launcher)."""
    home = tmp_path_factory.mktemp("home")
    monkeypatch.setenv("HOME", str(home))
    monkeypatch.setenv("XDG_CONFIG_HOME", str(home / ".config"))
    monkeypatch.setenv("XDG_DATA_HOME", str(home / ".local" / "share"))
    monkeypatch.setenv("DIENSTWERK_CONFIG_DIR", str(home / ".config" / "dienstwerk"))
    monkeypatch.setenv("DIENSTWERK_STATE_DIR", str(home / ".local" / "share" / "dienstwerk"))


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
            target = dst / "dienstwerk.sync-conflict-20261124-120000-ABCDEFG.sqlite"
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(path, target)
