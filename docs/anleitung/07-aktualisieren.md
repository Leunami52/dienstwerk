## Neue Versionen

- **Windows:** die neue `…-setup.exe` ausführen – sie ersetzt die alte Version; Daten und Einstellungen bleiben.
- **.deb / .rpm:** die neue Datei genauso installieren wie die erste.
- **AppImage:** die alte Datei durch die neue ersetzen.

Ändert eine neue Version den Aufbau des Datenbestands, aktualisiert Dienstwerk ihn beim ersten Start
automatisch (vorher wird eine Sicherung angelegt). Geräte mit einer älteren Version können ihn dann nur noch
lesen – deshalb **alle Geräte zeitnah auf dieselbe Version bringen**.

### Umstieg von Dienstwerk 1

1. **Dienstwerk 2 installieren** (siehe *Installation*) und starten. Es übernimmt automatisch alles von
   Dienstwerk 1: den Datenordner, den Namen des Geräts, die persönlichen Daten und die Einstellungen. Den
   Datenbestand bringt es beim ersten Start auf den neuen Stand (vorher legt es eine Sicherung an).
2. **Den alten Starter entfernen:** Dienstwerk 2 zeigt oben einen Hinweis „Dienstwerk 1 ist auf diesem Gerät noch
   eingerichtet“ – dort auf **„Alten Starter entfernen“** klicken. Im Menü steht dann nur noch Dienstwerk 2.
3. **Das alte Programm entfernen** (Linux, wenn es mit `uv` installiert wurde) – im Terminal:

   ```
   uv tool uninstall dienstwerk
   ```

   Danach startet der Befehl `dienstwerk` im Terminal die neue Version.
4. **Die anderen Geräte** genauso umstellen, am besten zeitnah: Sobald ein Gerät mit Dienstwerk 2 gespeichert hat,
   kann Dienstwerk 1 den Datenbestand nur noch lesen (Nur-Lese-Modus) – verloren geht dabei nichts.

Die Formularvorlagen (Excel-Dateien der Diözese) einmal unter *Mehr → Einstellungen → Formularvorlagen*
hinzufügen – sie liegen danach im Datenordner und gelten für alle Geräte.
