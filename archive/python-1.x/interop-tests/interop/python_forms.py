"""Fill forms with the Python version (tests/interop_forms.rs compares the files with the Rust version's).
Usage: python python_forms.py <cases.json> <output folder> – writes <output folder>/<index>.xlsx per case;
       python python_forms.py --open <file>… – opens files with openpyxl and returns the name cell of each."""

import json
import sys
from pathlib import Path

from dienstwerk.forms.xlsx_filler import FormData, fill, load_template

if sys.argv[1] == "--open":
    import openpyxl

    print(json.dumps([openpyxl.load_workbook(p).active["E3"].value for p in sys.argv[2:]]))
    sys.exit(0)

cases = json.loads(Path(sys.argv[1]).read_text(encoding="utf-8"))
out = Path(sys.argv[2])
for i, case in enumerate(cases):
    template = load_template(case.pop("template"))
    case["day_amounts"] = {int(k): v for k, v in case.get("day_amounts", {}).items()}
    case["entries"] = [tuple(e) for e in case.get("entries", [])]
    (out / f"{i}.xlsx").write_bytes(fill(template, FormData(**case)))
print(json.dumps({"written": len(cases)}))
