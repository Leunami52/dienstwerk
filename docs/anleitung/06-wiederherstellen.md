## Wiederherstellen

### Aus einer Sicherung des Datenordners

Der einfachste Weg: den gesicherten Datenordner zurückkopieren, Dienstwerk starten und **Bestehenden öffnen**
wählen (bzw. unter *Datenbestände ▾ → Datenbestand hinzufügen …*). Dienstwerk prüft den Datenbestand und
arbeitet damit weiter.

### Aus Check-outs

Unter *Mehr → Import → Aus Check-out wiederherstellen*:

- die **PDF-Dateien** der Check-outs (aus `checkouts/`) oder ihre JSON-Dateien wählen, oder
- die ausgedruckten Seiten mit den QR-Codes **scannen oder fotografieren** und die Bilder wählen, oder
- die QR-Codes mit dem Handy scannen und die Texte einfügen.

Dienstwerk zeigt zuerst, was es ergänzen würde; erst nach der Bestätigung wird etwas gespeichert (vorher legt es
eine Sicherung an). Normalerweise wird nur **Fehlendes ergänzt**; wahlweise übernimmt es auch Abweichungen.

### Aus dem Export (für Fortgeschrittene, Linux)

Mit dem Befehl `dienstwerk restore Datenordner/export/dienstwerk.json NeuerOrdner` entsteht aus einem Export ein
neuer Datenbestand in einem leeren Ordner, der sich danach mit **Bestehenden öffnen** verwenden lässt.
