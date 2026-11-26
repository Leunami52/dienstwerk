"""Working copy + atomic publish + merge: safe storage in a folder synced by any file-sync tool.

See DESIGN.md §5. The app never opens the database inside the synced folder; it works on a local
working copy and publishes complete files by atomic rename.
"""

from __future__ import annotations

import contextlib
import datetime as dt
import fcntl
import gzip
import json
import os
import re
import shutil
import sqlite3
from collections.abc import Iterator
from pathlib import Path
from typing import IO

from .. import ACCEPTED_APP_IDS, APP_ID, LEGACY_APP_IDS, __version__
from ..config import Device
from ..db.connection import connect, transaction
from ..db.migrate import SCHEMA_VERSION, SchemaTooNew, migrate, schema_version
from ..db.schema import get_meta, set_meta
from ..util import atomic_write_bytes, atomic_write_text, fsync_dir, new_id, parse_utc, utc_now
from .merge import MergeReport, merge3

CANONICAL_NAME = "dienstwerk.sqlite"
LEGACY_CANONICAL_NAME = "dienstbuch.sqlite"   # name until 1.1 ("Dienstbuch") – renamed automatically (_adopt_legacy_files)
LEGACY_EXPORT_NAME = "dienstbuch.json"
TMP_NAME = ".dienstwerk.sqlite.tmp"
SQLITE_MAGIC = b"SQLite format 3\x00"
SNAPSHOT_RE = re.compile(r"^(?:dienstwerk|dienstbuch)-(\d{8}T\d{6})Z-([0-9a-f-]{36})\.sqlite\.gz$")
ORPHAN_GRACE = dt.timedelta(minutes=15)


class StoreError(Exception):
    pass


class NotInitialized(StoreError):
    pass


class InvalidDatabase(StoreError):
    pass


class WrongDataset(StoreError):
    pass


class ReadOnly(StoreError):
    pass


# ---------------------------------------------------------------- generation graph

def _load_graph(*conns: sqlite3.Connection) -> tuple[dict[str, list[str]], dict[str, str]]:
    graph: dict[str, list[str]] = {}
    times: dict[str, str] = {}
    for conn in conns:
        for r in conn.execute("SELECT id, parent_id, merged_ids, written_at FROM generation_log"):
            parents = [r["parent_id"]] if r["parent_id"] else []
            if r["merged_ids"]:
                parents += json.loads(r["merged_ids"])
            graph[r["id"]] = parents
            times[r["id"]] = r["written_at"]
    return graph, times


def _ancestors(graph: dict[str, list[str]], head: str | None) -> set[str]:
    seen: set[str] = set()
    stack = [head] if head else []
    while stack:
        g = stack.pop()
        if g not in seen:
            seen.add(g)
            stack.extend(graph.get(g, []))
    return seen


# ---------------------------------------------------------------- history retention

def snapshots_to_delete(
    entries: list[tuple[dt.datetime, str, Path]], known: set[str], now: dt.datetime
) -> list[Path]:
    """All snapshots of the last 30 days, newest per day for a year, newest per month forever.

    Snapshots of generations not yet integrated (`known`) are always kept.
    """
    keep: set[Path] = set()
    per_day: dict[object, tuple[dt.datetime, Path]] = {}
    per_month: dict[object, tuple[dt.datetime, Path]] = {}
    for ts, gen, path in entries:
        age = now - ts
        if gen not in known or age <= dt.timedelta(days=30):
            keep.add(path)
            continue
        bucket, key = (per_day, ts.date()) if age <= dt.timedelta(days=365) else (per_month, (ts.year, ts.month))
        if key not in bucket or ts > bucket[key][0]:
            bucket[key] = (ts, path)
    keep |= {p for _, p in per_day.values()} | {p for _, p in per_month.values()}
    return [p for _, _, p in entries if p not in keep]


def _ts_compact(iso: str) -> str:
    return parse_utc(iso).strftime("%Y%m%dT%H%M%S")


# ---------------------------------------------------------------- store

class Store:
    def __init__(self, data_dir: Path, state_dir: Path, device: Device) -> None:
        self.data_dir = Path(data_dir)
        self.state_dir = Path(state_dir)
        self.device = device
        self.messages: list[str] = []
        self.read_only = False
        self._lock_file: IO[str] | None = None
        self._state = self._load_state()

    # ------------------------------------------------------------ paths

    @property
    def canonical_path(self) -> Path:
        return self.data_dir / CANONICAL_NAME

    @property
    def history_dir(self) -> Path:
        return self.data_dir / "history"

    @property
    def export_dir(self) -> Path:
        return self.data_dir / "export"

    @property
    def working_path(self) -> Path:
        return self.state_dir / "working.sqlite"

    @property
    def base_path(self) -> Path:
        return self.state_dir / "base.sqlite"

    @property
    def data_dir_available(self) -> bool:
        return self.data_dir.is_dir()

    def has_working(self) -> bool:
        return self.working_path.exists()

    # ------------------------------------------------------------ locking

    def __enter__(self) -> Store:
        self.state_dir.mkdir(parents=True, exist_ok=True)
        self._lock_file = open(self.state_dir / ".lock", "w")
        fcntl.flock(self._lock_file, fcntl.LOCK_EX)
        return self

    def __exit__(self, *exc: object) -> None:
        shutil.rmtree(self.state_dir / "tmp", ignore_errors=True)
        if self._lock_file is not None:
            fcntl.flock(self._lock_file, fcntl.LOCK_UN)
            self._lock_file.close()
            self._lock_file = None

    # ------------------------------------------------------------ local state

    def _load_state(self) -> dict:
        try:
            return json.loads((self.state_dir / "state.json").read_text(encoding="utf-8"))
        except (FileNotFoundError, ValueError):
            return {"dirty": False, "pending_merged": []}

    def _save_state(self) -> None:
        self.state_dir.mkdir(parents=True, exist_ok=True)
        atomic_write_text(self.state_dir / "state.json", json.dumps(self._state))

    @property
    def dirty(self) -> bool:
        """True while local changes have not been published to the data folder."""
        return bool(self._state.get("dirty"))

    def _set_dirty(self, value: bool) -> None:
        self._state["dirty"] = value
        if not value:
            self._state["pending_merged"] = []
        self._save_state()

    def _add_pending_merge(self, generation: str | None) -> None:
        if generation:
            self._state.setdefault("pending_merged", []).append(generation)
        self._set_dirty(True)

    def _msg(self, text: str) -> None:
        if text not in self.messages:
            self.messages.append(text)

    # ------------------------------------------------------------ file helpers

    def _tmp_path(self) -> Path:
        d = self.state_dir / "tmp"
        d.mkdir(parents=True, exist_ok=True)
        return d / f"{new_id()}.sqlite"

    @staticmethod
    def _copy_db(src: Path, dst: Path) -> None:
        """Consistent copy via SQLite's backup API (overwrites the content of `dst`)."""
        s = sqlite3.connect(src)
        d = sqlite3.connect(dst)
        try:
            s.backup(d)
        finally:
            d.close()
            s.close()

    @staticmethod
    def _head(path: Path) -> str | None:
        conn = connect(path)
        try:
            return get_meta(conn, "generation") or None
        finally:
            conn.close()

    def _fetch(self, path: Path, *, gz: bool = False) -> Path:
        """Copy a database out of the data folder into a local temp file and validate it."""
        tmp = self._tmp_path()
        try:
            if gz:
                with gzip.open(path, "rb") as f, open(tmp, "wb") as out:
                    shutil.copyfileobj(f, out)
            else:
                shutil.copyfile(path, tmp)
        except (OSError, EOFError) as e:
            raise InvalidDatabase(f"{path.name}: nicht lesbar ({e})") from e
        with open(tmp, "rb") as f:
            if f.read(16) != SQLITE_MAGIC:
                raise InvalidDatabase(f"{path.name}: keine SQLite-Datenbank")
        try:
            conn = connect(tmp)
            try:
                result = conn.execute("PRAGMA quick_check").fetchone()[0]
                if result != "ok":
                    raise InvalidDatabase(f"{path.name}: beschädigt ({result})")
                if get_meta(conn, "app_id") not in ACCEPTED_APP_IDS:
                    raise InvalidDatabase(f"{path.name}: kein Dienstwerk-Datenbestand")
            finally:
                conn.close()
        except sqlite3.DatabaseError as e:
            raise InvalidDatabase(f"{path.name}: beschädigt ({e})") from e
        return tmp

    def _inspect(self, path: Path) -> dict:
        conn = connect(path)
        try:
            info = {
                "dataset_id": get_meta(conn, "dataset_id"),
                "generation": get_meta(conn, "generation") or None,
                "schema": schema_version(conn),
            }
        finally:
            conn.close()
        if self.has_working():
            mine = self.dataset_id()
            if mine and info["dataset_id"] != mine:
                raise WrongDataset(
                    f"Der Datenordner {self.data_dir} enthält einen anderen Datenbestand als dieses Gerät."
                )
        if info["schema"] > SCHEMA_VERSION:
            raise SchemaTooNew(info["schema"], SCHEMA_VERSION)
        return info

    def _move_aside(self, path: Path, sub: str) -> None:
        dest_dir = self.history_dir / sub
        dest_dir.mkdir(parents=True, exist_ok=True)
        dest = dest_dir / path.name
        n = 1
        while dest.exists():
            n += 1
            dest = dest_dir / f"{path.stem}-{n}{path.suffix}"
        shutil.move(path, dest)

    def dataset_id(self) -> str | None:
        with self.read() as conn:
            return get_meta(conn, "dataset_id")

    # ------------------------------------------------------------ setup

    def _backup_local_dbs(self) -> None:
        existing = [p for p in (self.working_path, self.base_path) if p.exists()]
        if not existing:
            return
        dest = self.state_dir / "replaced" / dt.datetime.now().strftime("%Y%m%d-%H%M%S")
        dest.mkdir(parents=True, exist_ok=True)
        for p in existing:
            shutil.move(p, dest / p.name)
        self._msg(f"Bisherige lokale Daten wurden nach {dest} gesichert.")

    def create_new(self) -> None:
        """Create a new, empty dataset in the data folder."""
        if self.canonical_path.exists():
            raise StoreError(f"Im Datenordner {self.data_dir} existiert bereits ein Datenbestand.")
        self.data_dir.mkdir(parents=True, exist_ok=True)
        self._backup_local_dbs()
        conn = connect(self.working_path)
        try:
            migrate(conn)
            with transaction(conn):
                set_meta(conn, "app_id", APP_ID)
                set_meta(conn, "dataset_id", new_id())
                set_meta(conn, "created_at", utc_now())
                set_meta(conn, "generation", "")
        finally:
            conn.close()
        self._state = {"dirty": True, "pending_merged": []}
        self._save_state()
        self._publish_now()

    def _adopt_legacy_app_id(self) -> None:
        """Data sets created as "Dienstbuch" (≤ 1.1) get the new identifier once; it is published like any change."""
        conn = connect(self.working_path)
        try:
            changed = get_meta(conn, "app_id") in LEGACY_APP_IDS
            if changed:
                with conn:
                    set_meta(conn, "app_id", APP_ID)
        finally:
            conn.close()
        if changed:
            self._set_dirty(True)

    def _adopt_legacy_files(self) -> None:
        """Take over a data folder from the time the program was called "Dienstbuch" (≤ 1.1).

        Only the old database present → rename it. Both present (e.g. an old version wrote again on another
        device) → leave it: it is then picked up as a conflict copy, merged and moved aside.
        """
        legacy = self.data_dir / LEGACY_CANONICAL_NAME
        try:
            if legacy.is_file() and not self.canonical_path.exists():
                os.replace(legacy, self.canonical_path)
                fsync_dir(self.data_dir)
                self._msg(f"Datenbank {LEGACY_CANONICAL_NAME} wurde in {CANONICAL_NAME} umbenannt (neuer Programmname).")
        except OSError as e:
            self._msg(f"Alte Dateinamen im Datenordner konnten nicht übernommen werden: {e}")

    def join(self) -> None:
        """Set this device up with the dataset already present in the data folder."""
        if self.data_dir_available:
            self._adopt_legacy_files()
        if not self.canonical_path.exists():
            raise NotInitialized(f"Im Datenordner {self.data_dir} wurde kein Datenbestand gefunden.")
        incoming = self._fetch(self.canonical_path)
        self._backup_local_dbs()
        self._inspect(incoming)
        self._copy_db(incoming, self.base_path)
        self._copy_db(incoming, self.working_path)
        self._state = {"dirty": False, "pending_merged": []}
        self._save_state()
        self._migrate_working()
        self.sync()

    def restore(self, export_data: dict) -> None:
        """Create a new dataset in an empty data folder from a JSON export."""
        from ..io import json_export

        if self.canonical_path.exists():
            raise StoreError(f"Im Datenordner {self.data_dir} existiert bereits ein Datenbestand.")
        self.data_dir.mkdir(parents=True, exist_ok=True)
        self._backup_local_dbs()
        conn = connect(self.working_path)
        try:
            json_export.restore(conn, export_data)
        finally:
            conn.close()
        self._state = {"dirty": True, "pending_merged": []}
        self._save_state()
        self._publish_now()

    def _migrate_working(self) -> None:
        conn = connect(self.working_path)
        try:
            version = schema_version(conn)
        finally:
            conn.close()
        if version > SCHEMA_VERSION:
            raise SchemaTooNew(version, SCHEMA_VERSION)
        self._adopt_legacy_app_id()
        if version == SCHEMA_VERSION:
            return
        self.snapshot(f"pre-migration-v{version}")
        conn = connect(self.working_path)
        try:
            migrate(conn)
        finally:
            conn.close()
        self._set_dirty(True)
        self._msg(f"Datenbestand auf Schema-Version {SCHEMA_VERSION} aktualisiert.")

    def open(self) -> None:
        """Prepare for use: migrate the working copy and synchronise with the data folder."""
        if not self.has_working():
            raise NotInitialized(
                "Auf diesem Gerät ist noch kein Datenbestand eingerichtet. Zuerst: dienstwerk init <Datenordner>"
            )
        self._migrate_working()
        try:
            self.sync()
        except SchemaTooNew as e:
            self.read_only = True
            self._msg(f"{e} Bis dahin ist nur Lesen möglich.")

    # ------------------------------------------------------------ public API

    @contextlib.contextmanager
    def read(self) -> Iterator[sqlite3.Connection]:
        conn = connect(self.working_path)
        try:
            yield conn
        finally:
            conn.close()

    @contextlib.contextmanager
    def transaction(self) -> Iterator[sqlite3.Connection]:
        """Write transaction on the working copy, published to the data folder on success."""
        if self.read_only:
            raise ReadOnly("Nur-Lese-Modus – Änderungen sind erst nach einem Update möglich.")
        self._integrate_inputs()
        was_dirty = self.dirty
        self._set_dirty(True)
        conn = connect(self.working_path)
        try:
            with transaction(conn):
                yield conn
        except BaseException:
            conn.close()
            if not was_dirty:
                self._set_dirty(False)
            raise
        conn.close()
        self._integrate_inputs()
        self._publish_now()

    def sync(self) -> None:
        self._integrate_inputs()
        if self.dirty:
            self._publish_now()

    def snapshot(self, label: str) -> Path | None:
        """Compressed backup of the working copy, e.g. before a migration or an import."""
        if not self.has_working():
            return None
        now = utc_now()
        root = self.history_dir if self.data_dir_available else self.state_dir / "backups"
        gen = self._head(self.working_path) or "none"
        tmp = self._tmp_path()
        self._copy_db(self.working_path, tmp)
        dest = root / label / f"{label}-{_ts_compact(now)}Z-{gen}.sqlite.gz"
        atomic_write_bytes(dest, gzip.compress(tmp.read_bytes()))
        return dest

    # ------------------------------------------------------------ integrating changes from elsewhere

    def _integrate_inputs(self) -> None:
        if not self.data_dir_available:
            self._msg(
                f"Datenordner {self.data_dir} ist nicht erreichbar – Änderungen bleiben vorerst lokal gespeichert."
            )
            return
        self._adopt_legacy_files()
        self._integrate_canonical()
        for path in self._conflict_copies():
            self._integrate_file(path, kind="conflict")
        for path in self._orphan_snapshots():
            self._integrate_file(path, kind="orphan")

    def _integrate_canonical(self) -> None:
        if not self.canonical_path.exists():
            self._msg("Die Datenbank im Datenordner fehlt – sie wird aus der lokalen Kopie neu geschrieben.")
            self._set_dirty(True)
            return
        try:
            incoming = self._fetch(self.canonical_path)
        except InvalidDatabase as e:
            self._msg(f"Die Datenbank im Datenordner ist unbrauchbar ({e}) – sie wird aus der lokalen Kopie neu geschrieben.")
            self._set_dirty(True)
            return
        info = self._inspect(incoming)  # raises WrongDataset / SchemaTooNew
        theirs = info["generation"]
        base = self._head(self.base_path) if self.base_path.exists() else None
        if theirs == base:
            return
        head = self._head(self.working_path)
        wc, ic = connect(self.working_path), connect(incoming)
        try:
            graph, _ = _load_graph(wc, ic)
        finally:
            wc.close()
            ic.close()

        if theirs in _ancestors(graph, head):
            if theirs != head:
                self._msg("Die Datenbank im Datenordner ist älter als der lokale Stand – sie wird aktualisiert.")
                self._set_dirty(True)
            self._copy_db(incoming, self.base_path)
            return
        if not self.dirty and head in _ancestors(graph, theirs):
            # Fast-forward: the folder simply has a newer version.
            self._copy_db(incoming, self.working_path)
            self._copy_db(incoming, self.base_path)
            self._migrate_working()
            return
        self._merge_from(incoming, "Datenordner")
        self._copy_db(incoming, self.base_path)
        self._add_pending_merge(theirs)

    def _integrate_file(self, path: Path, *, kind: str) -> None:
        try:
            incoming = self._fetch(path, gz=(kind == "orphan"))
            info = self._inspect(incoming)
        except (InvalidDatabase, WrongDataset) as e:
            self._msg(f"{path.name} wird ignoriert: {e}")
            if kind == "orphan":
                self._state.setdefault("ignored_snapshots", []).append(path.name)
                self._save_state()
            return
        theirs = info["generation"]
        wc, ic = connect(self.working_path), connect(incoming)
        try:
            graph, _ = _load_graph(wc, ic)
            head = get_meta(wc, "generation") or None
        finally:
            wc.close()
            ic.close()
        if not (theirs and theirs in _ancestors(graph, head)):
            source = "Konfliktkopie" if kind == "conflict" else "verlorene Version aus dem Verlauf"
            self._merge_from(incoming, source)
            self._add_pending_merge(theirs)
        if kind == "conflict":
            self._move_aside(path, "merged")
            self._msg(f"Konfliktkopie {path.name} wurde eingearbeitet.")
        else:
            self._msg(f"Eine verlorene Version ({path.name}) wurde aus dem Verlauf wiederhergestellt.")

    def _merge_from(self, incoming: Path, source: str) -> MergeReport:
        other = self._tmp_path()
        self._copy_db(incoming, other)  # `incoming` may become the new base; keep it unmodified
        oc, wc = connect(other), connect(self.working_path)
        bc = None
        try:
            migrate(oc)
            graph, times = _load_graph(wc, oc)
            common = _ancestors(graph, get_meta(wc, "generation") or None) & _ancestors(
                graph, get_meta(oc, "generation") or None
            )
            lca = max(common, key=lambda g: times.get(g, "")) if common else None
            base_path = self._locate_generation(lca) if lca else None
            if base_path is not None:
                bc = connect(base_path)
                migrate(bc)
            report = merge3(bc, wc, oc, device=self.device.name, source=source)
        finally:
            for c in (oc, wc, bc):
                if c is not None:
                    c.close()
        for line in report.summary():
            self._msg(line)
        return report

    def _locate_generation(self, gen: str) -> Path | None:
        candidates = [self.base_path] + ([] if self.dirty else [self.working_path])
        for p in candidates:
            if p.exists() and self._head(p) == gen:
                tmp = self._tmp_path()
                self._copy_db(p, tmp)
                return tmp
        if self.history_dir.is_dir():
            for p in self.history_dir.glob(f"*/*/*-{gen}.sqlite.gz"):
                if not SNAPSHOT_RE.match(p.name):
                    continue
                try:
                    return self._fetch(p, gz=True)
                except InvalidDatabase:
                    continue
        return None

    def _conflict_copies(self) -> list[Path]:
        """Any non-hidden SQLite file next to the canonical one – independent of the sync tool's naming."""
        found = []
        for p in sorted(self.data_dir.iterdir()):
            if p.name == CANONICAL_NAME or p.name.startswith(".") or not p.is_file():
                continue
            if p.name.endswith(("-journal", "-wal", "-shm", ".tmp")):
                continue
            try:
                with open(p, "rb") as f:
                    if f.read(16) != SQLITE_MAGIC:
                        continue
            except OSError:
                continue
            found.append(p)
        return found

    def _snapshot_entries(self) -> list[tuple[dt.datetime, str, Path]]:
        entries = []
        if self.history_dir.is_dir():
            for p in self.history_dir.glob("*/*/*.sqlite.gz"):
                if m := SNAPSHOT_RE.match(p.name):
                    ts = dt.datetime.strptime(m.group(1), "%Y%m%dT%H%M%S").replace(tzinfo=dt.timezone.utc)
                    entries.append((ts, m.group(2), p))
        return sorted(entries)

    def _known_generations(self) -> set[str]:
        with self.read() as conn:
            return {r[0] for r in conn.execute("SELECT id FROM generation_log")}

    def _orphan_snapshots(self) -> list[Path]:
        known = self._known_generations()
        ignored = set(self._state.get("ignored_snapshots", []))
        now = dt.datetime.now(dt.timezone.utc)
        return [
            p for ts, gen, p in self._snapshot_entries()
            if gen not in known and p.name not in ignored and now - ts >= ORPHAN_GRACE
        ]

    # ------------------------------------------------------------ publishing

    def _publish_now(self) -> bool:
        if not self.data_dir_available:
            self._msg(
                f"Datenordner {self.data_dir} ist nicht erreichbar – Änderungen bleiben vorerst lokal gespeichert."
            )
            return False
        now = utc_now()
        gen = new_id()
        tmp = self.data_dir / TMP_NAME
        conn = connect(self.working_path)
        try:
            with transaction(conn):
                parent = get_meta(conn, "generation") or None
                merged = self._state.get("pending_merged") or []
                conn.execute(
                    "INSERT INTO generation_log (id, parent_id, merged_ids, device, written_at) VALUES (?, ?, ?, ?, ?)",
                    (gen, parent, json.dumps(merged) if merged else None, self.device.name, now),
                )
                set_meta(conn, "generation", gen)
                set_meta(conn, "parent_generation", parent)
                set_meta(conn, "written_by_device", self.device.name)
                set_meta(conn, "written_at", now)
                set_meta(conn, "app_version", __version__)
            tmp.unlink(missing_ok=True)
            out = sqlite3.connect(tmp)
            try:
                conn.backup(out)
            finally:
                out.close()
        finally:
            conn.close()
        with open(tmp, "rb") as f:
            os.fsync(f.fileno())
        os.replace(tmp, self.canonical_path)
        fsync_dir(self.data_dir)
        self._copy_db(self.working_path, self.base_path)
        self._set_dirty(False)

        try:
            from ..io import exports

            with self.read() as rc:
                exports.write_all(rc, self.export_dir)
            (self.export_dir / LEGACY_EXPORT_NAME).unlink(missing_ok=True)  # replaced by the file just written
        except Exception as e:  # exports are a convenience; never fail a publish because of them
            self._msg(f"Export konnte nicht geschrieben werden: {e}")
        try:
            ts = _ts_compact(now)
            snap = self.history_dir / ts[:4] / ts[4:6] / f"dienstwerk-{ts}Z-{gen}.sqlite.gz"
            atomic_write_bytes(snap, gzip.compress(self.working_path.read_bytes(), compresslevel=6))
            self._prune_history()
        except OSError as e:
            self._msg(f"Verlaufssicherung konnte nicht geschrieben werden: {e}")
        return True

    def _prune_history(self) -> None:
        known = self._known_generations()
        now = dt.datetime.now(dt.timezone.utc)
        for p in snapshots_to_delete(self._snapshot_entries(), known, now):
            p.unlink(missing_ok=True)
