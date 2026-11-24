"""Three-way merge of two database copies against their common ancestor (DESIGN.md §5.4).

All copies must already be migrated to the same schema. The result is written into `mine`.
"""

from __future__ import annotations

import json
import sqlite3
from dataclasses import dataclass, field

from ..db.schema import TABLES, columns
from ..util import fmt_date, new_id, utc_now

_MISSING = object()
_META_COLUMNS = {"created_at", "updated_at", "deleted_at"}
_NUMBERED_TABLES = ("service", "pay_request", "checkout")
# table → (natural key column, references to re-point when duplicates are combined)
_NATURAL_KEYS = {
    "payer": ("short_name", (
        ("payer", "parent_id"), ("venue", "default_payer_id"), ("service", "payer_id"),
        ("payment", "payer_id"), ("pay_request", "payer_id"),
    )),
    "venue": ("name", (("service", "venue_id"),)),
}
_LABELS = {
    "setting": "Einstellung", "payer": "Zahler", "venue": "Ort", "payment": "Zahlung",
    "service": "Dienst", "pay_request": "Anforderung", "request_item": "Anforderungsposten",
    "checkout": "Check-out", "checkout_item": "Check-out-Posten", "merge_log": "Merge-Protokoll",
    "generation_log": "Versionsprotokoll",
}

Key = tuple
Row = dict


class MergeError(Exception):
    pass


@dataclass
class MergeReport:
    source: str = ""
    two_way: bool = False
    conflicts: list[dict] = field(default_factory=list)
    renumbered: list[dict] = field(default_factory=list)
    deduplicated: list[dict] = field(default_factory=list)
    restored: list[dict] = field(default_factory=list)
    changed: bool = False

    @property
    def noteworthy(self) -> bool:
        return bool(self.conflicts or self.renumbered or self.deduplicated or self.restored)

    def summary(self) -> list[str]:
        lines = []
        prefix = f"Zusammenführung ({self.source}): " if self.source else "Zusammenführung: "
        if self.two_way and self.conflicts:
            lines.append(prefix + "kein gemeinsamer Stand gefunden – Unterschiede nach Zeitstempel entschieden.")
        for c in self.conflicts:
            label = _LABELS.get(c["table"], c["table"])
            if c["column"] == "*":
                lines.append(prefix + f"{label} {c['key'][0][:8]}… auf beiden Geräten geändert – neuere Version übernommen.")
            else:
                lines.append(
                    prefix + f"{label}, Feld „{c['column']}“ auf beiden Geräten geändert: "
                    f"„{c['mine']}“ (hier) / „{c['theirs']}“ (anderes Gerät) → „{c['chosen']}“ übernommen."
                )
        for r in self.renumbered:
            if r["table"] == "service":
                lines.append(
                    prefix + f"Nr. {r['old']} war doppelt vergeben – der Dienst vom {fmt_date(r.get('date'))} "
                    f"hat jetzt Nr. {r['new']}."
                )
            else:
                lines.append(prefix + f"{_LABELS.get(r['table'], r['table'])} Nr. {r['old']} → Nr. {r['new']} (doppelt vergeben).")
        for d in self.deduplicated:
            lines.append(prefix + f"{_LABELS.get(d['table'], d['table'])} „{d['value']}“ war doppelt angelegt – zusammengelegt.")
        for r in self.restored:
            lines.append(
                prefix + f"Ein gelöschter Eintrag ({_LABELS.get(r['table'], r['table'])}) wurde wiederhergestellt, "
                "weil er auf einem anderen Gerät bearbeitet wurde."
            )
        return lines

    def to_json(self) -> dict:
        return {
            "source": self.source,
            "two_way": self.two_way,
            "conflicts": self.conflicts,
            "renumbered": self.renumbered,
            "deduplicated": self.deduplicated,
            "restored": self.restored,
            "summary": self.summary(),
        }


def _load(conn: sqlite3.Connection, table: str, pk: tuple[str, ...]) -> dict[Key, Row]:
    return {tuple(r[c] for c in pk): dict(r) for r in conn.execute(f"SELECT * FROM {table}")}


def _newer(a: Row, b: Row) -> bool:
    return (a.get("updated_at") or "") > (b.get("updated_at") or "")


def _merge_row(table: str, key: Key, cols: list[str], rb: Row | None, rm: Row, rt: Row, report: MergeReport) -> Row:
    res: Row = {}
    for c in cols:
        bv = rb.get(c, _MISSING) if rb is not None else _MISSING
        mv, tv = rm[c], rt[c]
        if mv == tv:
            res[c] = mv
        elif mv == bv:
            res[c] = tv
        elif tv == bv:
            res[c] = mv
        elif c == "updated_at":
            res[c] = max(mv or "", tv or "") or None
        elif c == "deleted_at" and mv is not None and tv is not None:
            res[c] = min(mv, tv)  # deleted on both sides
        else:
            chosen = tv if _newer(rt, rm) else mv
            res[c] = chosen
            report.conflicts.append(
                {"table": table, "key": list(key), "column": c, "mine": mv, "theirs": tv, "chosen": chosen}
            )
    # Deleted on one side but edited on the other → keep the edit, undo the deletion.
    if rb is not None and "deleted_at" in cols and rb.get("deleted_at") is None and res.get("deleted_at"):
        mine_deleted = rm.get("deleted_at") is not None and rt.get("deleted_at") is None
        theirs_deleted = rt.get("deleted_at") is not None and rm.get("deleted_at") is None
        if mine_deleted or theirs_deleted:
            other = rt if mine_deleted else rm
            if any(other[c] != rb.get(c) for c in cols if c not in _META_COLUMNS):
                res["deleted_at"] = None
                report.restored.append({"table": table, "key": list(key)})
    return res


def _merge_table(
    table: str, cols: list[str], b: dict, m: dict, t: dict, report: MergeReport, two_way: bool
) -> dict[Key, Row]:
    out: dict[Key, Row] = {}
    for key in b.keys() | m.keys() | t.keys():
        rb, rm, rt = b.get(key), m.get(key), t.get(key)
        if rm == rt:
            if rm is not None:
                out[key] = rm
            continue
        if two_way:
            if rm is None or rt is None:
                out[key] = rt if rm is None else rm
            else:
                winner = rt if _newer(rt, rm) else rm
                out[key] = winner
                report.conflicts.append({
                    "table": table, "key": list(key), "column": "*", "mine": None, "theirs": None,
                    "chosen": "theirs" if winner is rt else "mine",
                })
            continue
        if rm is None or rt is None:  # hard-deleted on one side (only link tables are ever hard-deleted)
            present = rt if rm is None else rm
            if rb is None:
                out[key] = present  # new on one side
            elif present != rb:
                out[key] = present  # deleted there, edited here → keep
                report.restored.append({"table": table, "key": list(key)})
            continue
        out[key] = _merge_row(table, key, cols, rb, rm, rt, report)
    return out


def _fix_numbers(final: dict, base: dict, report: MergeReport, now: str) -> None:
    for table in _NUMBERED_TABLES:
        rows = final[table]
        by_number: dict[int, list[Key]] = {}
        for key, row in rows.items():
            by_number.setdefault(row["number"], []).append(key)
        highest = max((r["number"] for r in rows.values()), default=0)
        for number in sorted(by_number):
            keys = by_number[number]
            if len(keys) < 2:
                continue
            # Already published rows keep their number; otherwise the earlier-created one does.
            keys.sort(key=lambda k: (k not in base[table], rows[k].get("created_at") or "", k))
            for key in keys[1:]:
                highest += 1
                row = dict(rows[key], number=highest, updated_at=now)
                rows[key] = row
                entry = {"table": table, "id": key[0], "old": number, "new": highest}
                if table == "service":
                    entry["date"] = row["date"]
                report.renumbered.append(entry)


def _dedupe(final: dict, base: dict, report: MergeReport, now: str) -> None:
    for table, (column, refs) in _NATURAL_KEYS.items():
        rows = final[table]
        groups: dict[str, list[Key]] = {}
        for key, row in rows.items():
            if row.get("deleted_at") is None:
                groups.setdefault(row[column], []).append(key)
        for value, keys in groups.items():
            if len(keys) < 2:
                continue
            keys.sort(key=lambda k: (k not in base[table], rows[k].get("created_at") or "", k))
            survivor = keys[0][0]
            for key in keys[1:]:
                loser = key[0]
                for ref_table, ref_col in refs:
                    for ref_key, ref_row in list(final[ref_table].items()):
                        if ref_row.get(ref_col) == loser:
                            updated = dict(ref_row, **{ref_col: survivor})
                            if "updated_at" in updated:
                                updated["updated_at"] = now
                            final[ref_table][ref_key] = updated
                rows[key] = dict(rows[key], deleted_at=now, updated_at=now)
                report.deduplicated.append({"table": table, "value": value, "kept": survivor, "removed": loser})


def merge3(
    base: sqlite3.Connection | None,
    mine: sqlite3.Connection,
    theirs: sqlite3.Connection,
    *,
    device: str,
    source: str = "",
) -> MergeReport:
    """Merge `theirs` into `mine`. Without `base`, falls back to row-level last-writer-wins."""
    report = MergeReport(source=source, two_way=base is None)
    now = utc_now()
    loaded_base: dict[str, dict] = {}
    loaded_mine: dict[str, dict] = {}
    final: dict[str, dict] = {}
    cols_by_table: dict[str, list[str]] = {}

    for t in TABLES:
        cols = columns(mine, t.name)
        if columns(theirs, t.name) != cols or (base is not None and columns(base, t.name) != cols):
            raise MergeError(f"Tabellenstruktur von „{t.name}“ stimmt nicht überein.")
        cols_by_table[t.name] = cols
        b = _load(base, t.name, t.pk) if base is not None else {}
        m = _load(mine, t.name, t.pk)
        th = _load(theirs, t.name, t.pk)
        loaded_base[t.name], loaded_mine[t.name] = b, m
        final[t.name] = _merge_table(t.name, cols, b, m, th, report, base is None)

    _fix_numbers(final, loaded_base, report, now)
    _dedupe(final, loaded_base, report, now)

    if report.noteworthy:
        log_id = new_id()
        final["merge_log"][(log_id,)] = {
            "id": log_id, "happened_at": now, "device": device,
            "details_json": json.dumps(report.to_json(), ensure_ascii=False), "acknowledged": 0,
        }

    report.changed = any(final[t.name] != loaded_mine[t.name] for t in TABLES)
    if not report.changed:
        return report

    mine.execute("BEGIN IMMEDIATE")
    try:
        mine.execute("PRAGMA defer_foreign_keys = ON")
        for t in reversed(TABLES):
            mine.execute(f"DELETE FROM {t.name}")
        for t in TABLES:
            cols = cols_by_table[t.name]
            sql = f"INSERT INTO {t.name} ({', '.join(cols)}) VALUES ({', '.join('?' * len(cols))})"
            mine.executemany(sql, [tuple(row[c] for c in cols) for _, row in sorted(final[t.name].items())])
        violations = mine.execute("PRAGMA foreign_key_check").fetchall()
        if violations:
            raise MergeError(f"Zusammenführung würde Verweise verletzen: {[tuple(v) for v in violations[:5]]}")
        mine.execute("COMMIT")
    except BaseException:
        if mine.in_transaction:
            mine.execute("ROLLBACK")
        raise
    return report
