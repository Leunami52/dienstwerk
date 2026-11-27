"""Small helpers: ids, timestamps, parsing and formatting of user input, atomic file writes."""

from __future__ import annotations

import datetime as dt
import os
import re
import uuid
from decimal import Decimal, InvalidOperation
from pathlib import Path


# ---------------------------------------------------------------- ids & time

def new_id() -> str:
    """Time-ordered UUIDv7 where available (Python ≥ 3.14), else UUIDv4."""
    gen = getattr(uuid, "uuid7", None)
    return str(gen() if gen is not None else uuid.uuid4())


def utc_now() -> str:
    return dt.datetime.now(dt.timezone.utc).isoformat(timespec="milliseconds").replace("+00:00", "Z")


def parse_utc(ts: str) -> dt.datetime:
    return dt.datetime.fromisoformat(ts.replace("Z", "+00:00"))


def today_iso() -> str:
    return dt.date.today().isoformat()


# ---------------------------------------------------------------- parsing

_DATE_DE = re.compile(r"^(\d{1,2})\.(\d{1,2})\.(\d{4})$")
_DATE_ISO = re.compile(r"^(\d{4})-(\d{1,2})-(\d{1,2})$")
_TIME = re.compile(r"^(\d{1,2})[:.](\d{2})$")
_CURRENCY = re.compile(r"(€|euro|eur)", re.IGNORECASE)

YES = {"ja", "j", "yes", "y", "x", "1"}
NO = {"", "nein", "n", "no", "0"}


def parse_date(text: str) -> str:
    """'6.1.2025', '06.01.2025' or '2025-01-06' → '2025-01-06'."""
    s = text.strip()
    if m := _DATE_DE.match(s):
        d, mo, y = (int(g) for g in m.groups())
    elif m := _DATE_ISO.match(s):
        y, mo, d = (int(g) for g in m.groups())
    else:
        raise ValueError(f"„{text}“ ist kein gültiges Datum (erwartet TT.MM.JJJJ)")
    try:
        return dt.date(y, mo, d).isoformat()
    except ValueError:
        raise ValueError(f"„{text}“ ist kein existierendes Datum") from None


def parse_time(text: str) -> str:
    """'9:30', '09:30' or '9.30' → '09:30'."""
    m = _TIME.match(text.strip())
    if not m:
        raise ValueError(f"„{text}“ ist keine gültige Uhrzeit (erwartet HH:MM)")
    h, mi = int(m.group(1)), int(m.group(2))
    if h > 23 or mi > 59:
        raise ValueError(f"„{text}“ ist keine gültige Uhrzeit")
    return f"{h:02d}:{mi:02d}"


def parse_amount_cents(text: str) -> int:
    """'20', '20,00', '20.00', '20,-', '€ 25', '1.000,50' → cents."""
    s = _CURRENCY.sub("", text).strip().replace(" ", "").replace(" ", "")
    for suffix in (",-", ".-", ",–", ",—"):
        if s.endswith(suffix):
            s = s[: -len(suffix)]
    if "," in s:
        s = s.replace(".", "").replace(",", ".")
    try:
        value = Decimal(s)
    except InvalidOperation:
        raise ValueError(f"„{text}“ ist kein gültiger Betrag") from None
    if not value.is_finite() or value < 0:
        raise ValueError(f"„{text}“ ist kein gültiger Betrag")
    cents = value * 100
    if cents != cents.to_integral_value():
        raise ValueError(f"„{text}“ hat mehr als zwei Nachkommastellen")
    return int(cents)


def parse_flag_or_date(text: str) -> tuple[bool, str | None]:
    """Empty/'nein' → (False, None); 'ja'/'x' → (True, None); a date → (True, date)."""
    s = text.strip()
    if s.lower() in NO:
        return False, None
    if s.lower() in YES:
        return True, None
    try:
        return True, parse_date(s)
    except ValueError:
        raise ValueError(f"„{text}“: erwartet leer, „ja“/„x“ oder ein Datum (TT.MM.JJJJ)") from None


# ---------------------------------------------------------------- formatting

def fmt_date(iso: str | None) -> str:
    if not iso:
        return ""
    y, m, d = iso.split("-")
    return f"{d}.{m}.{y}"


def fmt_cents(cents: int | None) -> str:
    """2000 → '20,00 €', 100050 → '1.000,50 €'."""
    if cents is None:
        return ""
    sign = "-" if cents < 0 else ""
    euros, rest = divmod(abs(cents), 100)
    return f"{sign}{euros:,}".replace(",", ".") + f",{rest:02d} €"


def fmt_amount_csv(cents: int) -> str:
    """2000 → '20,00' (no thousands separator, for CSV round trips)."""
    return f"{cents // 100},{cents % 100:02d}"


# ---------------------------------------------------------------- files

def atomic_write_bytes(path: Path, data: bytes) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp = path.with_name(f".{path.name}.tmp")
    with open(tmp, "wb") as f:
        f.write(data)
        f.flush()
        os.fsync(f.fileno())
    os.replace(tmp, path)


def atomic_write_text(path: Path, text: str) -> None:
    atomic_write_bytes(path, text.encode("utf-8"))


def fsync_dir(path: Path) -> None:
    fd = os.open(path, os.O_RDONLY)
    try:
        os.fsync(fd)
    finally:
        os.close(fd)


# ---------------------------------------------------------------- base45 (RFC 9285) – compact text for QR codes

_B45 = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ $%*+-./:"
_B45_INDEX = {c: i for i, c in enumerate(_B45)}


def base45_encode(data: bytes) -> str:
    out = []
    for i in range(0, len(data) - 1, 2):
        n = data[i] * 256 + data[i + 1]
        c, n = divmod(n, 45 * 45)
        b, a = divmod(n, 45)
        out += [_B45[a], _B45[b], _B45[c]]
    if len(data) % 2:
        b, a = divmod(data[-1], 45)
        out += [_B45[a], _B45[b]]
    return "".join(out)


def base45_decode(text: str) -> bytes:
    try:
        values = [_B45_INDEX[c] for c in text]
    except KeyError as e:
        raise ValueError(f"Ungültiges Zeichen {e.args[0]!r}") from None
    out = bytearray()
    for i in range(0, len(values), 3):
        chunk = values[i:i + 3]
        if len(chunk) == 3:
            n = chunk[0] + chunk[1] * 45 + chunk[2] * 45 * 45
            if n > 0xFFFF:
                raise ValueError("Ungültige base45-Daten")
            out += bytes(divmod(n, 256))
        elif len(chunk) == 2:
            n = chunk[0] + chunk[1] * 45
            if n > 0xFF:
                raise ValueError("Ungültige base45-Daten")
            out.append(n)
        else:
            raise ValueError("Ungültige Länge der base45-Daten")
    return bytes(out)


# ---------------------------------------------------------------- lenient input for the web forms (always German format)

_DATE_SHORT = re.compile(r"^(\d{1,2})\.(\d{1,2})\.?(\d{2}|\d{4})?$")


def parse_date_input(text: str, today: dt.date | None = None) -> str:
    """Like parse_date, plus shorthand typed into forms: '6.1.' / '6.1' (current year), '6.1.25'."""
    s = text.strip()
    m = _DATE_SHORT.match(s)
    if m and (m.group(3) is None or len(m.group(3)) == 2):
        year = (today or dt.date.today()).year if m.group(3) is None else 2000 + int(m.group(3))
        s = f"{int(m.group(1))}.{int(m.group(2))}.{year}"
    return parse_date(s)


def parse_time_input(text: str) -> str:
    """Like parse_time, plus shorthand: '930' → 09:30, '18' → 18:00, '9h30', '9 Uhr'."""
    s = text.strip().lower().replace("uhr", "").strip().replace("h", ":")
    if re.fullmatch(r"\d{3,4}", s):
        s = f"{s[:-2]}:{s[-2:]}"
    elif re.fullmatch(r"\d{1,2}:?", s):
        s = f"{s.rstrip(':')}:00"
    try:
        return parse_time(s)
    except ValueError:
        raise ValueError(f"„{text}“ ist keine gültige Uhrzeit (erwartet HH:MM, 24-Stunden)") from None
