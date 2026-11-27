"""Check-out data ↔ QR texts, and reading check-out data from files (PDF, JSON, scans, photos).

QR text format (QR alphanumeric mode only):  DW1:<check-out no>:<part>/<parts>:<CRC32 hex>:<base45 data>
The data of all parts joined is base45(zlib(compact JSON payload)).
"""

from __future__ import annotations

import json
import re
import zlib
from dataclasses import dataclass, field
from pathlib import Path

from ..domain.checkouts import CheckoutError, canonical, validate_payload
from ..util import base45_decode, base45_encode

PREFIX = "DW1"
LEGACY_PREFIXES = ("DB1",)   # QR codes printed until 1.1 ("Dienstbuch") – still readable
_QR_PREFIXES = tuple(f"{p}:" for p in (PREFIX, *LEGACY_PREFIXES))
CHUNK_CHARS = 1150  # ≈ QR version 23, error correction M – reads reliably from a 7 cm print
_LINE = re.compile(r"^(?:DW1|DB1):(\d+):(\d+)/(\d+):([0-9A-F]{8}):(.*)$")
IMAGE_SUFFIXES = {".png", ".jpg", ".jpeg", ".webp", ".tif", ".tiff", ".bmp", ".gif"}


def encode_qr_texts(payload: dict) -> list[str]:
    raw = canonical(payload).encode("utf-8")
    data = base45_encode(zlib.compress(raw, 9))
    crc = f"{zlib.crc32(raw) & 0xFFFFFFFF:08X}"
    parts = [data[i:i + CHUNK_CHARS] for i in range(0, len(data), CHUNK_CHARS)] or [""]
    number = payload["co"][0]
    return [f"{PREFIX}:{number}:{i}/{len(parts)}:{crc}:{p}" for i, p in enumerate(parts, 1)]


@dataclass
class Decoded:
    payloads: list[dict] = field(default_factory=list)
    problems: list[str] = field(default_factory=list)
    sources: list[str] = field(default_factory=list)   # human-readable: where each payload came from


def decode_qr_texts(texts: list[str]) -> Decoded:
    """Assemble payloads from QR texts (any order, duplicates allowed)."""
    result = Decoded()
    groups: dict[tuple[str, str], dict] = {}
    for text in texts:
        m = _LINE.match(text.strip("\r\n\t"))
        if not m:
            continue
        number, part, total, crc, data = m.group(1), int(m.group(2)), int(m.group(3)), m.group(4), m.group(5)
        g = groups.setdefault((number, crc), {"total": total, "parts": {}})
        g["parts"][part] = data
    for (number, crc), g in sorted(groups.items(), key=lambda kv: int(kv[0][0])):
        missing = [i for i in range(1, g["total"] + 1) if i not in g["parts"]]
        if missing:
            result.problems.append(f"Check-out Nr. {number}: Teil {', '.join(map(str, missing))} von {g['total']} fehlt "
                                   "– bitte auch diese QR-Codes einlesen.")
            continue
        try:
            raw = zlib.decompress(base45_decode("".join(g["parts"][i] for i in range(1, g["total"] + 1))))
            if f"{zlib.crc32(raw) & 0xFFFFFFFF:08X}" != crc:
                raise ValueError("Prüfsumme stimmt nicht")
            result.payloads.append(validate_payload(json.loads(raw)))
            result.sources.append(f"Check-out Nr. {number} (aus {g['total']} QR-Code{'s' if g['total'] != 1 else ''})")
        except (ValueError, zlib.error, CheckoutError) as e:
            result.problems.append(f"Check-out Nr. {number}: QR-Daten beschädigt ({e}).")
    return result


def _qr_texts_from_image(image) -> list[str]:
    import zxingcpp
    from PIL import ImageOps

    gray = ImageOps.exif_transpose(image).convert("L")
    texts = [r.text for r in zxingcpp.read_barcodes(gray) if r.text.startswith(_QR_PREFIXES)]
    if not texts:  # small or soft photos: try once more enlarged
        texts = [r.text for r in zxingcpp.read_barcodes(gray.resize((gray.width * 2, gray.height * 2)))
                 if r.text.startswith(_QR_PREFIXES)]
    return texts


def _qr_texts_from_pdf_pages(path: Path) -> list[str]:
    import pypdfium2

    texts = []
    pdf = pypdfium2.PdfDocument(str(path))
    try:
        for page in pdf:
            texts += _qr_texts_from_image(page.render(scale=200 / 72).to_pil())
    finally:
        pdf.close()
    return texts


def _attachments(path: Path) -> list[dict]:
    from pypdf import PdfReader

    found = []
    for name, contents in PdfReader(str(path)).attachments.items():
        if not name.lower().endswith(".json"):
            continue
        for content in contents:
            try:
                found.append(validate_payload(json.loads(content)))
            except (ValueError, CheckoutError):
                continue
    return found


def read_files(paths: list[Path], pasted_text: str = "") -> Decoded:
    """Collect check-out payloads from files and pasted QR texts.

    PDFs: the embedded data first; scanned PDFs (no embedded data) are searched for QR codes.
    Images (scans, photos): QR codes. QR parts may be spread over several files.
    """
    result = Decoded()
    qr_texts = [line for line in pasted_text.splitlines() if line.strip()]
    without_codes: list[str] = []  # pages without QR codes (e.g. the tables) are normal – reported only if nothing is found
    for path in paths:
        suffix = path.suffix.lower()
        try:
            if suffix == ".json":
                result.payloads.append(validate_payload(json.loads(path.read_text(encoding="utf-8"))))
                result.sources.append(f"{path.name} (JSON)")
            elif suffix == ".pdf":
                embedded = _attachments(path)
                if embedded:
                    result.payloads += embedded
                    result.sources += [f"{path.name} (eingebettete Daten)"] * len(embedded)
                else:
                    texts = _qr_texts_from_pdf_pages(path)
                    if not texts:
                        without_codes.append(path.name)
                    qr_texts += texts
            elif suffix in IMAGE_SUFFIXES:
                from PIL import Image

                with Image.open(path) as img:
                    texts = _qr_texts_from_image(img)
                if not texts:
                    without_codes.append(path.name)
                qr_texts += texts
            else:
                result.problems.append(f"{path.name}: unbekannter Dateityp (erlaubt: PDF, JSON, Bilder).")
        except (OSError, ValueError, CheckoutError) as e:
            result.problems.append(f"{path.name}: konnte nicht gelesen werden ({e}).")
        except Exception as e:  # malformed PDFs/images from scanners: report, don't crash
            result.problems.append(f"{path.name}: konnte nicht gelesen werden ({type(e).__name__}: {e}).")
    if without_codes and not qr_texts and not result.payloads:
        result.problems.append(f"In {', '.join(without_codes)} wurden weder eingebettete Daten noch QR-Codes erkannt – "
                               "die Seiten mit den QR-Codes schärfer oder heller scannen bzw. fotografieren.")
    if qr_texts:
        decoded = decode_qr_texts(qr_texts)
        result.payloads += decoded.payloads
        result.problems += decoded.problems
        result.sources += decoded.sources
    return result
