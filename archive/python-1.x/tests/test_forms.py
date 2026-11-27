"""The XLSX filler: values land in the right cells, checkboxes are set, nothing else changes."""

import io
import re
import shutil
import zipfile

import openpyxl
import pytest

from dienstwerk.forms import xlsx_filler
from dienstwerk.forms.xlsx_filler import FormData, FormError, euro_number, fill, load_template

FAKE = dict(name="Muster Maria", svnr="1237010180", birth_date="01.01.1980", address="Hauptstraße 1 & 2, 4000 Musterort",
            activity="Organist:in", month_name="Jänner", year=2026, iban="AT61 1904 3002 3457 3201", bic="",
            sign_date="05.02.2026", signature="Maria Muster")


def checked_boxes(content: bytes) -> tuple[set[str], int]:
    z = zipfile.ZipFile(io.BytesIO(content))
    ctrl = {n for n in z.namelist() if n.startswith("xl/ctrlProps/") and b'checked="Checked"' in z.read(n)}
    return ctrl, len(re.findall(rb"<x:Checked>1</x:Checked>", z.read("xl/drawings/vmlDrawing1.vml")))


@pytest.mark.needs_forms
def test_day_cells_follow_the_form_layout():
    tpl = load_template()
    assert [tpl.day_cell(d) for d in (1, 10, 11, 12, 21, 26, 30, 31)] == ["D11", "AE11", "D12", "G12", "D13", "S13", "AE13", "D14"]


@pytest.mark.needs_forms
def test_fill_transfer(tmp_path):
    tpl = load_template()
    content = fill(tpl, FormData(**FAKE, day_amounts={6: 2000, 11: 2000, 25: 1050}))
    path = tmp_path / "out.xlsx"
    path.write_bytes(content)
    ws = openpyxl.load_workbook(path).active
    assert ws["E3"].value == "Muster Maria"
    assert ws["E4"].value == 1237010180                     # numeric, like the filled example
    assert ws["E6"].value == "Hauptstraße 1 & 2, 4000 Musterort"  # escaped correctly
    assert (ws["B9"].value, ws["C10"].value, ws["L10"].value) == ("Organist:in", "Jänner", 2026)
    assert (ws["S11"].value, ws["D12"].value, ws["P13"].value) == (20, 20, 10.5)
    assert ws["E26"].value == "AT61 1904 3002 3457 3201"
    assert (ws["B31"].value, ws["Q31"].value) == ("05.02.2026", "Maria Muster")
    assert ws["M15"].value.startswith("=D11+")             # formula kept
    sheet = zipfile.ZipFile(path).read("xl/worksheets/sheet1.xml").decode()
    assert re.search(r'<c r="M15"[^>]*><f>[^<]+</f><v>50.5</v></c>', sheet)  # cached total
    assert 'fullCalcOnLoad="1"' in zipfile.ZipFile(path).read("xl/workbook.xml").decode()
    assert checked_boxes(content) == ({"xl/ctrlProps/ctrlProp3.xml", "xl/ctrlProps/ctrlProp4.xml"}, 2)


@pytest.mark.needs_forms
def test_fill_cash_checks_cash_box_and_omits_iban(tmp_path):
    content = fill(load_template(), FormData(**{**FAKE, "payment_method": "cash"}, day_amounts={1: 2000}))
    assert checked_boxes(content) == ({"xl/ctrlProps/ctrlProp2.xml", "xl/ctrlProps/ctrlProp4.xml"}, 2)
    path = tmp_path / "cash.xlsx"
    path.write_bytes(content)
    assert openpyxl.load_workbook(path).active["E26"].value is None


@pytest.mark.needs_forms
def test_only_the_intended_parts_change():
    tpl = load_template()
    content = fill(tpl, FormData(**FAKE, day_amounts={2: 2000}))
    original, filled = zipfile.ZipFile(tpl.path), zipfile.ZipFile(io.BytesIO(content))
    assert original.namelist() == filled.namelist()
    changed = {n for n in original.namelist() if original.read(n) != filled.read(n)}
    assert changed == {"xl/workbook.xml", "xl/worksheets/sheet1.xml", "xl/drawings/vmlDrawing1.vml",
                       "xl/ctrlProps/ctrlProp3.xml", "xl/ctrlProps/ctrlProp4.xml"}
    assert b"image1.jpeg" in b"".join(n.encode() for n in filled.namelist())  # logo still there


@pytest.mark.needs_forms
def test_day_over_form_limit_is_refused():
    with pytest.raises(FormError, match="höchstens 30"):
        fill(load_template(), FormData(**FAKE, day_amounts={3: 4000}))


@pytest.mark.needs_forms
def test_tampered_template_is_refused(tmp_path, monkeypatch):
    root = tmp_path / "templates" / "linz_kfp_v1"
    src = load_template().path.parent
    shutil.copytree(src, root)
    (root / "template.xlsx").write_bytes((root / "template.xlsx").read_bytes() + b"x")

    class Fake:
        def __truediv__(self, other):
            return tmp_path / other

    monkeypatch.setattr(xlsx_filler.resources, "files", lambda _pkg: Fake())
    with pytest.raises(FormError, match="verändert"):
        load_template()


def test_euro_number():
    assert [euro_number(c) for c in (2000, 1050, 1005, 0)] == ["20", "10.5", "10.05", "0"]
