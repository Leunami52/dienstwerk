"""File names of generated forms – one pattern per form type (settings form.filename_month/_quarter/_twoday)."""

from __future__ import annotations

import re
import string

SETTING_KEYS = {"month": "form.filename_month", "quarter": "form.filename_quarter", "twoday": "form.filename_twoday"}

_COMMON = {"surname": "Familienname", "given_name": "Vorname", "payer_short": "Zahler (Kurzname)", "year": "Jahr"}
PLACEHOLDERS: dict[str, dict[str, str]] = {
    "month": {**_COMMON, "mon": "Monat Jän…Dez", "month": "Monat 01…12"},
    "quarter": {**_COMMON, "quarter": "Q1…Q4", "part": "„_Teil1“ … (leer, wenn nur ein Formular)"},
    "twoday": {**_COMMON, "dates": "Datum bzw. „Datum+Datum“", "date1": "erstes Datum", "date2": "zweites Datum (oder leer)",
               "seq": "laufende Nummer 2T01 …", "mon": "Monat Jän…Dez", "month": "Monat 01…12"},
}
_UNSAFE = re.compile(r'[/\\:*?"<>|\x00-\x1f]')


def placeholders(pattern: str) -> set[str]:
    """Names used in a pattern; raises ValueError for unbalanced braces."""
    return {name for _, name, _, _ in string.Formatter().parse(pattern) if name is not None}


def validate(form_type: str, pattern: str) -> str | None:
    """Error message for an unusable pattern, else None."""
    if not pattern.lower().endswith(".xlsx"):
        return "Der Dateiname muss auf .xlsx enden."
    try:
        used = placeholders(pattern)
    except ValueError:
        return "Ungültiges Muster (geschweifte Klammern prüfen)."
    if "" in used or any(not n.isidentifier() for n in used):
        return "Platzhalter brauchen einen Namen, z. B. {year}."
    if unknown := used - set(PLACEHOLDERS[form_type]):
        return f"Unbekannte Platzhalter: {', '.join('{' + u + '}' for u in sorted(unknown))}"
    return None


def render(form_type: str, pattern: str, values: dict[str, object]) -> str:
    """The file name (without folder), made safe for every file system.

    A quarterly form split into parts always gets "_Teil<n>", even if the pattern lacks {part}.
    """
    name = pattern.format(**{k: values.get(k, "") for k in PLACEHOLDERS[form_type]})
    if form_type == "quarter" and values.get("part") and "{part}" not in pattern:
        stem = name[:-5] if name.lower().endswith(".xlsx") else name
        name = f"{stem}{values['part']}.xlsx"
    name = _UNSAFE.sub("-", name).strip()
    if not name or name.lower() == ".xlsx":
        return "Anforderung.xlsx"
    return name if name.lower().endswith(".xlsx") else name + ".xlsx"


EXAMPLE_VALUES = {
    "month": {"year": 2026, "mon": "Jul", "month": "07"},
    "quarter": {"year": 2026, "quarter": "Q3", "part": ""},
    "twoday": {"year": 2026, "dates": "07.06.2026+12.06.2026", "date1": "07.06.2026", "date2": "12.06.2026",
               "seq": "2T01", "mon": "Jun", "month": "06"},
}


def example(form_type: str, pattern: str, surname: str = "Muster", given_name: str = "Maria",
            payer_short: str = "Eidenberg") -> str:
    values = {"surname": surname or "Muster", "given_name": given_name or "Maria", "payer_short": payer_short,
              **EXAMPLE_VALUES[form_type]}
    return render(form_type, pattern, values)
