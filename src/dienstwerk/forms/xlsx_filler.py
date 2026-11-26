"""Fill the official XLSX form by patching its XML directly (DESIGN.md §8.1).

Common XLSX libraries drop the form-control checkboxes when saving, so we copy the template byte for byte
and only replace the few cells, checkbox states and the calc flag we need. Every other part stays identical.
"""

from __future__ import annotations

import hashlib
import io
import re
import tomllib
import zipfile
from dataclasses import dataclass, field
from importlib import resources
from pathlib import Path
from xml.sax.saxutils import escape

DEFAULT_TEMPLATE = "linz_kfp_v1"          # monthly form
QUARTER_TEMPLATE = "linz_kfp_q_v1"        # quarterly form (1–8 days)
TWODAY_TEMPLATE = "linz_kfp_2t_v1"        # two-day form (1–2 services)
TEMPLATE_FOR = {"month": DEFAULT_TEMPLATE, "quarter": QUARTER_TEMPLATE, "twoday": TWODAY_TEMPLATE}
ROW_LAYOUTS = ("quarter", "twoday")       # forms with date/amount rows instead of one cell per day of the month
_CONTROL_CHARS = re.compile(r"[\x00-\x08\x0b\x0c\x0e-\x1f]")


class FormError(Exception):
    pass


@dataclass(frozen=True)
class FormTemplate:
    id: str
    name: str
    path: Path
    sheet: str
    vml: str
    max_day_cents: int
    cells: dict[str, str]
    checkboxes: dict[str, dict[str, str]]
    layout: str = "month"                       # "month": one cell per day of the month; "quarter"/"twoday": rows
    first_row: int = 0
    columns: tuple[str, ...] = ()
    date_cells: tuple[str, ...] = ()
    amount_cells: tuple[str, ...] = ()

    @property
    def max_rows(self) -> int:
        return len(self.date_cells)

    def day_cell(self, day: int) -> str:
        if not 1 <= day <= 31:
            raise FormError(f"Ungültiger Tag {day}")
        return f"{self.columns[(day - 1) % 10]}{self.first_row + (day - 1) // 10}"


def load_template(template_id: str = DEFAULT_TEMPLATE) -> FormTemplate:
    root = resources.files("dienstwerk.forms") / "templates" / template_id
    spec = tomllib.loads((root / "spec.toml").read_text(encoding="utf-8"))
    path = Path(str(root / "template.xlsx"))
    if hashlib.sha256(path.read_bytes()).hexdigest() != spec["sha256"]:
        raise FormError(f"Die Formularvorlage {template_id} wurde verändert – sie wird aus Sicherheitsgründen nicht verwendet.")
    layout = spec.get("layout", "month")
    common = dict(
        id=spec["id"], name=spec["name"], path=path, sheet=spec["sheet"], vml=spec["vml"],
        max_day_cents=int(spec["max_day_cents"]), cells=dict(spec["cells"]),
        checkboxes={k: dict(v) for k, v in spec["checkboxes"].items()}, layout=layout,
    )
    if layout in ROW_LAYOUTS:
        return FormTemplate(**common, date_cells=tuple(spec["rows"]["dates"]), amount_cells=tuple(spec["rows"]["amounts"]))
    return FormTemplate(**common, first_row=int(spec["days"]["first_row"]), columns=tuple(spec["days"]["columns"]))


@dataclass
class FormData:
    name: str                         # "Familienname Vorname"
    svnr: str
    birth_date: str                   # TT.MM.JJJJ
    address: str
    activity: str
    month_name: str = ""              # monthly form: "Juli"
    year: int = 0                     # monthly form
    day_amounts: dict[int, int] = field(default_factory=dict)  # monthly form: day of month → cents
    entries: list[tuple[str, int]] = field(default_factory=list)  # row forms: (TT.MM.JJJJ, cents), chronological
    payment_method: str = "transfer"  # or "cash"
    iban: str = ""
    bic: str = ""
    sign_date: str = ""               # TT.MM.JJJJ
    signature: str = ""

    @property
    def total_cents(self) -> int:
        return sum(self.day_amounts.values()) + sum(c for _, c in self.entries)


def euro_number(cents: int) -> str:
    """2000 → '20', 1050 → '10.5' (XML number literal)."""
    text = f"{cents // 100}.{cents % 100:02d}"
    return text.rstrip("0").rstrip(".")


def _set_cell(xml: str, ref: str, value: str | int | None, *, number: bool = False) -> str:
    pattern = re.compile(rf'<c r="{ref}"(?P<attrs>[^>]*?)(?:/>|>(?P<body>.*?)</c>)', re.S)
    m = pattern.search(xml)
    if m is None:
        raise FormError(f"Zelle {ref} fehlt in der Vorlage.")
    attrs = re.sub(r'\s+t="[^"]*"', "", m.group("attrs"))
    if value is None or value == "":
        new = f'<c r="{ref}"{attrs}/>'
    elif number:
        new = f'<c r="{ref}"{attrs}><v>{value}</v></c>'
    else:
        text = escape(_CONTROL_CHARS.sub("", str(value)))
        new = f'<c r="{ref}"{attrs} t="inlineStr"><is><t xml:space="preserve">{text}</t></is></c>'
    return xml[:m.start()] + new + xml[m.end():]


def _set_cached_value(xml: str, ref: str, value: str) -> str:
    pattern = re.compile(rf'(<c r="{ref}"[^>]*>\s*<f>.*?</f>)\s*(?:<v>.*?</v>)?(\s*</c>)', re.S)
    if not pattern.search(xml):
        raise FormError(f"Formelzelle {ref} fehlt in der Vorlage.")
    return pattern.sub(lambda m: f"{m.group(1)}<v>{value}</v>{m.group(2)}", xml, count=1)


def _set_ctrl_checked(xml: str, checked: bool) -> str:
    xml = re.sub(r'\s+checked="[^"]*"', "", xml)
    if checked:
        xml, n = re.subn(r'(objectType="CheckBox")', r'\1 checked="Checked"', xml, count=1)
        if n != 1:
            raise FormError("Kontrollkästchen in der Vorlage nicht gefunden.")
    return xml


def _set_vml_checked(vml: str, shape: str, checked: bool) -> str:
    m = re.search(rf'<v:shape id="{re.escape(shape)}".*?</v:shape>', vml, re.S)
    if m is None:
        raise FormError(f"Kontrollkästchen {shape} fehlt in der Vorlage.")
    block = re.sub(r"\s*<x:Checked>[^<]*</x:Checked>", "", m.group(0))
    if checked:
        if "<x:NoThreeD/>" in block:
            block = block.replace("<x:NoThreeD/>", "<x:Checked>1</x:Checked>\n   <x:NoThreeD/>", 1)
        else:
            block = block.replace("</x:ClientData>", "<x:Checked>1</x:Checked></x:ClientData>", 1)
    return vml[:m.start()] + block + vml[m.end():]


def fill(template: FormTemplate, data: FormData) -> bytes:
    amounts = list(data.day_amounts.items()) + [(d, c) for d, c in data.entries]
    for day, cents in amounts:
        if cents > template.max_day_cents:
            where = f"Am {day}." if isinstance(day, int) else f"Am {day}"
            raise FormError(f"{where} ergäben sich {euro_number(cents)} € – das Formular erlaubt höchstens "
                            f"{euro_number(template.max_day_cents)} € pro Tag.")
    if template.layout in ROW_LAYOUTS and len(data.entries) > template.max_rows:
        raise FormError(f"Das Formular hat nur {template.max_rows} Zeilen – {len(data.entries)} Einträge passen nicht.")
    if data.payment_method not in ("transfer", "cash"):
        raise FormError(f"Unbekannte Zahlungsart {data.payment_method}")

    with zipfile.ZipFile(template.path) as src:
        c = template.cells
        sheet = src.read(template.sheet).decode("utf-8")
        svnr = re.sub(r"\s+", "", data.svnr)
        sheet = _set_cell(sheet, c["name"], data.name)
        if re.fullmatch(r"[1-9]\d{9}", svnr):
            sheet = _set_cell(sheet, c["svnr"], svnr, number=True)  # like the filled example
        else:
            sheet = _set_cell(sheet, c["svnr"], data.svnr)
        sheet = _set_cell(sheet, c["birth_date"], data.birth_date)
        sheet = _set_cell(sheet, c["address"], data.address)
        sheet = _set_cell(sheet, c["activity"], data.activity)
        if template.layout in ROW_LAYOUTS:
            # Dates as text: the template's date cells are formatted mm-dd-yy, a real date would show US-style.
            for i, (date_cell, amount_cell) in enumerate(zip(template.date_cells, template.amount_cells)):
                date_text, cents = data.entries[i] if i < len(data.entries) else (None, None)
                sheet = _set_cell(sheet, date_cell, date_text)
                sheet = _set_cell(sheet, amount_cell, euro_number(cents) if cents else None, number=True)
        else:
            sheet = _set_cell(sheet, c["month"], data.month_name)
            sheet = _set_cell(sheet, c["year"], data.year, number=True)
            for day in range(1, 32):
                cents = data.day_amounts.get(day)
                sheet = _set_cell(sheet, template.day_cell(day), euro_number(cents) if cents else None, number=True)
        sheet = _set_cached_value(sheet, c["total"], euro_number(data.total_cents))
        transfer = data.payment_method == "transfer"
        sheet = _set_cell(sheet, c["iban"], data.iban if transfer else "")
        sheet = _set_cell(sheet, c["bic"], data.bic if transfer else "")
        sheet = _set_cell(sheet, c["sign_date"], data.sign_date)
        sheet = _set_cell(sheet, c["signature"], data.signature)

        states = {"confirmation": True, "transfer": transfer, "cash": not transfer}
        replaced = {template.sheet: sheet.encode("utf-8")}
        vml = src.read(template.vml).decode("utf-8")
        for name, checked in states.items():
            box = template.checkboxes[name]
            replaced[box["ctrl"]] = _set_ctrl_checked(src.read(box["ctrl"]).decode("utf-8"), checked).encode("utf-8")
            vml = _set_vml_checked(vml, box["shape"], checked)
        replaced[template.vml] = vml.encode("utf-8")

        workbook = src.read("xl/workbook.xml").decode("utf-8")
        if "fullCalcOnLoad" not in workbook:
            workbook, n = re.subn(r"<calcPr\b", '<calcPr fullCalcOnLoad="1"', workbook, count=1)
            if n != 1:
                raise FormError("Berechnungseinstellungen fehlen in der Vorlage.")
        replaced["xl/workbook.xml"] = workbook.encode("utf-8")

        out = io.BytesIO()
        with zipfile.ZipFile(out, "w") as dst:
            for info in src.infolist():
                dst.writestr(info, replaced.get(info.filename, src.read(info.filename)), compress_type=info.compress_type)
    return out.getvalue()
