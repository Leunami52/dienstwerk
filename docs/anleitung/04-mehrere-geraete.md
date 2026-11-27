## Mehrere Geräte (mit Syncthing)

Dienstwerk speichert alles in **einem Ordner**. Wird dieser Ordner zwischen Geräten abgeglichen, haben alle
Geräte denselben Stand. Dafür eignet sich **Syncthing** – kostenlos, ohne Cloud-Konto: die Geräte gleichen sich
direkt miteinander ab. (Andere Programme wie Nextcloud funktionieren ebenfalls.)

### Syncthing einrichten

1. **Installieren**, auf jedem Gerät:
   - Windows: das Installationsprogramm von <https://syncthing.net> (Abschnitt *Downloads*, „Windows“).
   - Linux: das Paket `syncthing` aus der Softwareverwaltung; danach in den Einstellungen des Systems als
     Autostart einrichten oder im Terminal `systemctl --user enable --now syncthing`.
2. Syncthing öffnet seine Oberfläche im Browser (Adresse `http://127.0.0.1:8384`).
3. **Geräte verbinden:** Auf dem ersten Gerät *Aktionen → Kennung anzeigen*; auf dem zweiten Gerät
   *Gerät hinzufügen* und diese Kennung eintragen. Das erste Gerät fragt dann nach, ob es die Verbindung annehmen
   soll – bestätigen.
4. **Ordner teilen:** Auf dem ersten Gerät *Ordner hinzufügen*, als Ordnerpfad den Dienstwerk-Datenordner angeben
   (z. B. `Dokumente/Dienstwerk`) und unter *Teilen* das zweite Gerät ankreuzen. Auf dem zweiten Gerät erscheint
   eine Anfrage – annehmen und einen Ort für den Ordner wählen.
5. Warten, bis Syncthing „Aktuell“ anzeigt.

### Dienstwerk auf dem zweiten Gerät

Dienstwerk installieren, starten, **Bestehenden öffnen** wählen und den abgeglichenen Ordner angeben. Fertig –
ab jetzt überträgt Dienstwerk jede Änderung in den Ordner, Syncthing verteilt sie.

### Gut zu wissen

- Dienstwerk arbeitet auf jedem Gerät auf einer eigenen Kopie und schreibt den gemeinsamen Stand in einem Schritt.
  Wurde auf zwei Geräten gleichzeitig etwas geändert, führt Dienstwerk die Änderungen zusammen; was es dabei
  entscheiden musste, steht unter *Mehr → Synchronisation*.
- Ist der Ordner gerade nicht erreichbar, arbeitet Dienstwerk weiter und überträgt später.
- Die Datei `dienstwerk.sqlite` im Datenordner nie selbst öffnen oder verändern.
- Persönliche Daten und die Darstellung (hell/dunkel) gelten nur für das jeweilige Gerät.
