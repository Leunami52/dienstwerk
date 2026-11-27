## Installation

Dienstwerk gibt es für **Windows** und **Linux**. Die passende Datei hängt vom System ab:

| System | Datei |
|---|---|
| Windows 10 oder 11 | `Dienstwerk_…_x64-setup.exe` |
| Ubuntu, Linux Mint, Debian | `Dienstwerk_…_amd64.deb` |
| Fedora, openSUSE | `Dienstwerk-…x86_64.rpm` |
| andere Linux-Systeme, oder ohne Installation | `Dienstwerk_…_amd64.AppImage` |

### Windows

1. Die Datei `Dienstwerk_…_x64-setup.exe` doppelt anklicken.
2. Windows zeigt möglicherweise die Warnung **„Der Computer wurde durch Windows geschützt“**, weil Dienstwerk
   (noch) nicht von einer Firma signiert ist. Dann auf **„Weitere Informationen“** und danach auf
   **„Trotzdem ausführen“** klicken.
3. Der Installationsassistent führt durch die Installation. Administratorrechte sind nicht nötig – Dienstwerk wird
   nur für das eigene Benutzerkonto installiert.
4. Falls auf dem Computer die Komponente „Microsoft Edge WebView2“ fehlt (selten), lädt der Assistent sie
   automatisch – dafür braucht er einmal eine Internetverbindung.
5. Dienstwerk steht danach im **Startmenü**.

Entfernen: *Einstellungen → Apps → Installierte Apps → Dienstwerk → Deinstallieren*. Die Daten im Datenordner
bleiben dabei erhalten.

### Ubuntu, Linux Mint, Debian (.deb)

Die Datei doppelt anklicken; die Softwareverwaltung öffnet sich und bietet **Installieren** an. Oder im Terminal:

```
sudo apt install ./Dienstwerk_…_amd64.deb
```

### Fedora, openSUSE (.rpm)

Die Datei doppelt anklicken und in der Softwareverwaltung **Installieren** wählen. Oder im Terminal:

```
sudo dnf install ./Dienstwerk-…x86_64.rpm        (Fedora)
sudo zypper install ./Dienstwerk-…x86_64.rpm     (openSUSE)
```

Mit .deb und .rpm erscheint Dienstwerk im Anwendungsmenü (unter *Büro*), und im Terminal steht zusätzlich der
Befehl `dienstwerk` zur Verfügung.

### AppImage (alle Linux-Systeme, ohne Installation)

1. Die Datei an einen festen Ort legen, z. B. in den Ordner *Programme* im persönlichen Ordner.
2. Rechtsklick → *Eigenschaften* → *Berechtigungen* → **„Als Programm ausführen“** ankreuzen.
   (Im Terminal: `chmod +x Dienstwerk_…_amd64.AppImage`.)
3. Doppelt anklicken, um Dienstwerk zu starten.

Startet das AppImage nicht, fehlt meist das Paket *FUSE 2* (unter Ubuntu `libfuse2` bzw. `libfuse2t64`,
unter Fedora `fuse-libs`).

### Prüfsummen (für Vorsichtige)

Neben den Installationsdateien liegt `SHA256SUMS`. Damit lässt sich prüfen, ob eine Datei unverändert
angekommen ist – unter Linux im Ordner der Dateien mit `sha256sum -c SHA256SUMS --ignore-missing`.
