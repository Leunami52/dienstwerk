## Datensicherung

### Was Dienstwerk selbst sichert

Im Datenordner legt Dienstwerk automatisch an:

- `history/` – **Sicherungen** des Datenbestands, nach Jahr und Monat geordnet (komprimiert, `….sqlite.gz`).
- `export/` – den ganzen Datenbestand **lesbar**: `dienstwerk.json` und Tabellen (`services.csv`, `venues.csv`),
  die sich auch ohne Dienstwerk öffnen lassen.
- `requests/` und `checkouts/` – die erzeugten Formulare und Check-outs.

### Wichtig: Syncthing ist keine Sicherung

Syncthing gleicht ab – auch Fehler: Wird auf einem Gerät etwas gelöscht, verschwindet es auf allen. Deshalb den
**ganzen Datenordner regelmäßig zusätzlich sichern**, zum Beispiel:

- Windows: den **Dateiversionsverlauf** (in der Systemsteuerung) mit einer externen Festplatte einrichten und
  den Datenordner einbeziehen;
- Linux: das Sicherungsprogramm des Systems (z. B. „Datensicherung“/Déjà Dup) auf einen USB-Stick oder eine
  externe Festplatte;
- oder einfach von Zeit zu Zeit den Ordner auf einen USB-Stick kopieren.

### Check-outs auf Papier

Ein **Check-out** (*Mehr → Check-outs*) ist ein Ausdruck aller neuen oder geänderten Dienste, Anforderungen und
Zahlungen – mit QR-Codes, aus denen Dienstwerk die Daten wiederherstellen kann. Zum Beispiel einmal im Quartal
einen Check-out drucken und zu den Unterlagen legen; einmal im Jahr einen vollständigen.
