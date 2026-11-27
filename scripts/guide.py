"""The German guide for users (docs/anleitung/*.md, ROADMAP E5) as a PDF.

    uv run --no-project --with markdown --with weasyprint python scripts/guide.py OUT.pdf [VERSION]

The chapters are rendered in file-name order with the Liberation fonts the project ships (same look everywhere);
scripts/package.sh puts the PDF next to the packages and into them.
"""

from __future__ import annotations

import html
import sys
from pathlib import Path

import markdown
from weasyprint import HTML

ROOT = Path(__file__).resolve().parent.parent
FONTS = ROOT / "crates" / "dienstwerk-pdf" / "assets" / "fonts"

CSS = """
@font-face { font-family: "Doc"; src: url("{fonts}/LiberationSans-Regular.ttf"); }
@font-face { font-family: "Doc"; font-weight: bold; src: url("{fonts}/LiberationSans-Bold.ttf"); }
@font-face { font-family: "DocMono"; src: url("{fonts}/LiberationMono-Regular.ttf"); }
@page {
  size: A4; margin: 22mm 20mm 22mm 20mm;
  @bottom-center { content: counter(page); font: 9pt "Doc"; color: #666; }
  @top-right { content: "Dienstwerk – Anleitung · Version {version}"; font: 8pt "Doc"; color: #888; }
}
@page :first { @top-right { content: none; } @bottom-center { content: none; } }
body { font: 10.5pt/1.45 "Doc"; color: #1d1d1f; hyphens: auto; }
h1 { font-size: 26pt; margin: 60mm 0 4mm; color: #1d4e89; }
.subtitle { font-size: 13pt; color: #555; margin-bottom: 70mm; }
h2 { font-size: 16pt; color: #1d4e89; break-before: page; border-bottom: 1px solid #c9d6e8; padding-bottom: 2mm; }
h3 { font-size: 12pt; margin-top: 6mm; break-after: avoid; }
p, li { orphans: 3; widows: 3; }
li { margin-bottom: 1mm; }
code, pre { font-family: "DocMono"; font-size: 9pt; }
code { background: #f2f4f7; padding: 0 1mm; border-radius: 2px; }
pre { background: #f2f4f7; padding: 3mm; border-radius: 3px; white-space: pre-wrap; break-inside: avoid; }
pre code { background: none; padding: 0; }
table { border-collapse: collapse; margin: 3mm 0; break-inside: avoid; }
th, td { border: 1px solid #c9d6e8; padding: 1.5mm 3mm; text-align: left; vertical-align: top; }
th { background: #eef3f9; }
a { color: #1d4e89; text-decoration: none; }
strong { color: #000; }
em { font-style: normal; color: #1d4e89; }  /* menu paths (no italic font is shipped) */
.toc { break-before: page; }
.toc h2 { break-before: avoid; }
.toc a::after { content: leader(".") target-counter(attr(href), page); }
.toc ol { list-style: none; padding-left: 0; }
.toc li { margin: 2mm 0; }
"""


def render(out: Path, version: str) -> None:
    chapters = sorted((ROOT / "docs" / "anleitung").glob("*.md"))
    md = markdown.Markdown(extensions=["tables", "fenced_code", "toc"])
    body, toc = [], []
    for n, path in enumerate(chapters):
        text = path.read_text(encoding="utf-8")
        part = md.reset().convert(text)
        for token in md.toc_tokens:
            # chapters are level 2; the first file's level-1 title holds its chapter as a child
            heads = [token] if token["level"] == 2 else [t for t in token.get("children", []) if t["level"] == 2]
            for h in heads:
                toc.append((f"c{n}-{h['id']}", h["name"]))
        body.append(part.replace(' id="', f' id="c{n}-'))
    title, rest = body[0].split("</h1>", 1)
    toc_html = "".join(f'<li><a href="#{a}">{html.escape(html.unescape(name))}</a></li>' for a, name in toc)
    document = (
        f"<!doctype html><html lang='de'><head><meta charset='utf-8'><title>Dienstwerk – Anleitung</title>"
        f"<style>{CSS.replace('{fonts}', FONTS.as_uri()).replace('{version}', version)}</style></head><body>"
        f"{title}</h1><p class='subtitle'>Kirchendienste, Anforderungen und Zahlungen · Version {html.escape(version)}</p>"
        f"<section class='toc'><h2>Inhalt</h2><ol>{toc_html}</ol></section>"
        f"{rest}{''.join(body[1:])}</body></html>"
    )
    HTML(string=document, base_url=str(ROOT)).write_pdf(out)


if __name__ == "__main__":
    render(Path(sys.argv[1]), sys.argv[2] if len(sys.argv) > 2 else "")
