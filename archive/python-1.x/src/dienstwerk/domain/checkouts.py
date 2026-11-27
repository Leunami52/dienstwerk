"""Archival check-outs (DESIGN.md §8.2): what gets printed, and the data needed to restore it.

Every check-out stores a frozen *snapshot* per service (the service with its venue, payer, payment and
requests, exactly as printed). Deltas compare current snapshots with the latest checked-out ones.
The *payload* is a compact, self-contained form of a check-out's data. It is embedded in the PDF,
written as JSON next to it, and printed as QR codes, so that paper alone suffices for a restore.
"""

from __future__ import annotations

import hashlib
import json
import sqlite3
from dataclasses import dataclass
from pathlib import Path

from ..util import atomic_write_bytes, atomic_write_text, parse_utc, utc_now
from . import repo

PAYLOAD_FORMAT = "dwco"
LEGACY_PAYLOAD_FORMATS = ("dbco",)   # check-outs written until 1.1 ("Dienstbuch") – still restorable
PAYLOAD_VERSION = 3   # v3 (1.2): requests carry the two-day number; v2 (1.1): form type and part; v1/v2 still read
KIND_LABELS = {"full": "vollständig", "delta": "neu und geändert", "combined": "Rekonstruktion"}
CHANGE_LABELS = {"new": "neu", "changed": "geändert", "removed": "gelöscht", "unchanged": ""}
_CHANGE_CODES = {"new": "n", "changed": "c", "removed": "r", "unchanged": "u"}
CHANGE_FROM_CODE = {v: k for k, v in _CHANGE_CODES.items()}


class CheckoutError(Exception):
    pass


def payment_key(payment_id: str) -> str:
    """Short, stable identifier of a payment for paper (random part of its UUID)."""
    return payment_id.replace("-", "")[-10:].upper()


def canonical(obj: object) -> str:
    return json.dumps(obj, ensure_ascii=False, sort_keys=True, separators=(",", ":"))


def snapshot_hash(snapshot: dict) -> str:
    return hashlib.sha256(canonical(snapshot).encode("utf-8")).hexdigest()


# ---------------------------------------------------------------- snapshots

def service_snapshots(conn: sqlite3.Connection) -> dict[str, dict]:
    """Current snapshot of every service (deleted ones included, flagged)."""
    requests: dict[str, list[dict]] = {}
    for r in conn.execute(
        "SELECT i.service_id, i.amount_cents, r.number, r.period, r.status, r.submitted_on, r.origin, "
        "r.form_type, r.part, r.parts, r.seq, "
        "rp.short_name AS payer FROM request_item i JOIN pay_request r ON r.id = i.request_id AND r.deleted_at IS NULL "
        "JOIN payer rp ON rp.id = r.payer_id ORDER BY r.number"
    ):
        entry = {
            "nr": r["number"], "payer": r["payer"], "period": r["period"], "status": r["status"],
            "submitted_on": r["submitted_on"], "origin": r["origin"], "amount": r["amount_cents"],
        }
        if r["form_type"] == "quarter":  # only then – keeps snapshots of monthly requests unchanged
            entry.update(form="quarter", part=r["part"], parts=r["parts"])
        elif r["form_type"] == "twoday":
            entry.update(form="twoday", seq=r["seq"])
        requests.setdefault(r["service_id"], []).append(entry)
    snapshots = {}
    for s in conn.execute(
        "SELECT s.*, v.name AS v_name, v.full_name AS v_full, v.municipality AS v_municipality, "
        " v.default_settlement AS v_settlement, vp.short_name AS v_payer, vp.name AS v_payer_name, "
        " p.short_name AS p_short, p.name AS p_name, pp.short_name AS p_parent, "
        " pm.id AS pm_id, pm.received_on AS pm_received, pm.amount_cents AS pm_amount, pm.method AS pm_method, "
        " pm.reference AS pm_reference, pm.note AS pm_note, pmp.short_name AS pm_payer "
        "FROM service s JOIN venue v ON v.id = s.venue_id JOIN payer vp ON vp.id = v.default_payer_id "
        "JOIN payer p ON p.id = s.payer_id LEFT JOIN payer pp ON pp.id = p.parent_id "
        "LEFT JOIN payment pm ON pm.id = s.payment_id AND pm.deleted_at IS NULL "
        "LEFT JOIN payer pmp ON pmp.id = pm.payer_id"
    ):
        snapshots[s["id"]] = {
            "nr": s["number"], "date": s["date"], "time": s["start_time"], "fee": s["fee_cents"],
            "settlement": s["settlement"], "note": s["note"], "deleted": s["deleted_at"] is not None,
            "venue": {"name": s["v_name"], "full_name": s["v_full"], "municipality": s["v_municipality"],
                      "payer": s["v_payer"], "payer_name": s["v_payer_name"], "settlement": s["v_settlement"]},
            "payer": {"short": s["p_short"], "name": s["p_name"], "parent": s["p_parent"]},
            "payment": None if s["pm_id"] is None else {
                "key": payment_key(s["pm_id"]), "received_on": s["pm_received"], "amount": s["pm_amount"],
                "method": s["pm_method"], "reference": s["pm_reference"], "note": s["pm_note"], "payer": s["pm_payer"],
            },
            "requests": requests.get(s["id"], []),
        }
    return snapshots


def _latest_checked(conn: sqlite3.Connection) -> dict[str, tuple[str, dict]]:
    """service id → (hash, snapshot) of its most recent check-out."""
    latest: dict[str, tuple[str, dict]] = {}
    for r in conn.execute(
        "SELECT ci.service_id, ci.snapshot_hash, ci.snapshot_json FROM checkout_item ci "
        "JOIN checkout c ON c.id = ci.checkout_id WHERE c.deleted_at IS NULL ORDER BY c.number"
    ):
        latest[r["service_id"]] = (r["snapshot_hash"], json.loads(r["snapshot_json"]))
    return latest


@dataclass
class Item:
    service_id: str
    change: str
    snapshot: dict

    @property
    def hash(self) -> str:
        return snapshot_hash(self.snapshot)


def plan(conn: sqlite3.Connection, kind: str, source_ids: list[str] | None = None) -> list[Item]:
    """The services a new check-out of this kind would contain."""
    items: list[Item] = []
    if kind in ("full", "delta"):
        latest = _latest_checked(conn)
        for sid, snap in service_snapshots(conn).items():
            prev = latest.get(sid)
            if snap["deleted"]:
                if kind == "delta" and prev is not None and not prev[1].get("deleted"):
                    items.append(Item(sid, "removed", snap))
                continue
            change = "new" if prev is None else ("changed" if prev[0] != snapshot_hash(snap) else "unchanged")
            if kind == "full" or change != "unchanged":
                items.append(Item(sid, change, snap))
    elif kind == "combined":
        if not source_ids:
            raise CheckoutError("Bitte mindestens einen früheren Check-out auswählen.")
        placeholders = ", ".join("?" * len(source_ids))
        rows = conn.execute(
            f"SELECT ci.service_id, ci.change, ci.snapshot_json FROM checkout_item ci JOIN checkout c ON c.id = ci.checkout_id "
            f"WHERE c.id IN ({placeholders}) AND c.deleted_at IS NULL ORDER BY c.number", source_ids)
        by_service = {r["service_id"]: Item(r["service_id"], r["change"], json.loads(r["snapshot_json"])) for r in rows}
        items = list(by_service.values())
    else:
        raise CheckoutError(f"Unbekannte Art {kind}")
    return sorted(items, key=lambda i: i.snapshot["nr"])


def pending_changes(conn: sqlite3.Connection) -> int:
    return len(plan(conn, "delta"))


# ---------------------------------------------------------------- payload

def build_payload(number: int, kind: str, created_at: str, source_numbers: list[int], items: list[Item]) -> dict:
    payers: dict[str, list] = {}
    venues: dict[str, list] = {}
    reqs: dict[int, list] = {}
    pays: dict[str, list] = {}
    services = []

    def payer(short: str | None, name: str | None = None, parent: str | None = None) -> None:
        if not short:
            return
        known = payers.get(short)
        if known is None or (name and known[1] == known[0]) or (parent and not known[2]):
            payers[short] = [short, name or (known[1] if known else short), parent or (known[2] if known else None)]

    for it in items:
        s = it.snapshot
        payer(s["payer"]["short"], s["payer"]["name"], s["payer"]["parent"])
        payer(s["payer"]["parent"])
        v = s["venue"]
        payer(v["payer"], v["payer_name"])
        venues[v["name"]] = [v["name"], v["full_name"], v["municipality"], v["payer"], v["settlement"]]
        for r in s["requests"]:
            payer(r["payer"])
            reqs[r["nr"]] = [r["nr"], r["payer"], r["period"], r["status"], r["submitted_on"], r["origin"],
                             r.get("form", "month"), r.get("part"), r.get("parts"), r.get("seq")]
        pm = s["payment"]
        if pm:
            payer(pm["payer"])
            pays[pm["key"]] = [pm["key"], pm["received_on"], pm["amount"], pm["method"], pm["payer"], pm["reference"], pm["note"]]
        services.append([
            s["nr"], s["date"], s["time"], v["name"], s["payer"]["short"], s["fee"], s["settlement"], s["note"],
            pm["key"] if pm else None, [[r["nr"], r["amount"]] for r in s["requests"]],
            _CHANGE_CODES[it.change], 1 if s["deleted"] else 0,
        ])
    return {
        "f": PAYLOAD_FORMAT, "v": PAYLOAD_VERSION,
        "co": [number, kind, created_at, source_numbers],
        "P": sorted(payers.values()), "V": sorted(venues.values()),
        "R": [reqs[k] for k in sorted(reqs)], "Z": [pays[k] for k in sorted(pays)], "S": services,
    }


def validate_payload(data: object) -> dict:
    if not isinstance(data, dict) or data.get("f") not in (PAYLOAD_FORMAT, *LEGACY_PAYLOAD_FORMATS):
        raise CheckoutError("Das sind keine Check-out-Daten von Dienstwerk.")
    if not isinstance(data.get("v"), int) or data["v"] > PAYLOAD_VERSION:
        raise CheckoutError(f"Check-out-Format {data.get('v')} wird von dieser Programmversion nicht unterstützt.")
    for key in ("co", "P", "V", "R", "Z", "S"):
        if not isinstance(data.get(key), list):
            raise CheckoutError(f"Check-out-Daten unvollständig ({key} fehlt).")
    return data


# ---------------------------------------------------------------- creating

@dataclass
class Created:
    checkout_id: str
    number: int
    kind: str
    count: int
    pdf_file: str
    json_file: str


def create(conn: sqlite3.Connection, *, kind: str, data_dir: Path, source_ids: list[str] | None = None,
           device: str = "") -> Created:
    """Create a check-out: plan it, render the PDF (+ JSON) into the data folder, record items. Caller's transaction."""
    from ..reports.checkout_pdf import render_pdf

    items = plan(conn, kind, source_ids)
    if not items:
        raise CheckoutError("Seit dem letzten Check-out hat sich nichts geändert – es gibt nichts Neues zu drucken.")
    source_numbers = []
    if kind == "combined":
        source_numbers = [r[0] for r in conn.execute(
            f"SELECT number FROM checkout WHERE id IN ({', '.join('?' * len(source_ids))}) ORDER BY number", source_ids)]
    number = repo.next_number(conn, "checkout")
    created_at = utc_now()
    payload = build_payload(number, kind, created_at, source_numbers, items)
    pdf = render_pdf(payload, device=device)
    local_date = parse_utc(created_at).astimezone().strftime("%Y-%m-%d")
    stem = f"checkouts/{local_date[:4]}/checkout-{number:04d}-{kind}-{local_date}"
    pdf_rel, json_rel = f"{stem}.pdf", f"{stem}.json"
    atomic_write_bytes(data_dir / pdf_rel, pdf)
    try:
        atomic_write_text(data_dir / json_rel, json.dumps(payload, ensure_ascii=False, indent=1) + "\n")
        checkout_id = repo.insert(conn, "checkout", {
            "number": number, "kind": kind, "source_checkout_ids": json.dumps(source_ids) if source_ids else None,
            "file_name": pdf_rel, "file_sha256": hashlib.sha256(pdf).hexdigest(), "created_at": created_at,
            "updated_at": created_at,
        })
        for it in items:
            repo.insert(conn, "checkout_item", {
                "checkout_id": checkout_id, "service_id": it.service_id, "change": it.change,
                "snapshot_json": canonical(it.snapshot), "snapshot_hash": it.hash,
            })
    except BaseException:
        (data_dir / pdf_rel).unlink(missing_ok=True)
        (data_dir / json_rel).unlink(missing_ok=True)
        raise
    return Created(checkout_id, number, kind, len(items), pdf_rel, json_rel)
