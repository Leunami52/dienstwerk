<script lang="ts">
  // Help inside the app: first steps, what the banners mean, the rules, the CSV guide (no external documents).
  import { onMount, tick } from "svelte";
  import { api } from "../lib/api";
  import { openFile } from "../lib/files";
  import { SERVICE_COLUMNS, VENUE_COLUMNS } from "../lib/csvColumns";

  interface Props { section: string | null }
  let { section }: Props = $props();

  const SECTIONS: [string, string][] = [
    ["start", "Erste Schritte"],
    ["geraete", "Weitere Geräte"],
    ["hinweise", "Was die Hinweise bedeuten"],
    ["regeln", "Grenzen und Formulare"],
    ["csv", "Papieraufzeichnungen (CSV) importieren"],
    ["liste", "Die Dienstliste"],
    ["tasten", "Tastenkürzel"],
    ["rueckgaengig", "Rückgängig"],
    ["daten", "Wo die Daten liegen"],
    ["ueber", "Über Dienstwerk und Lizenz"],
  ];
  let licenseText = $state<string | null>(null);
  let guide = $state<string | null>(null);
  void api.guidePath().then((p) => (guide = p), () => undefined);
  async function showLicense(e: Event): Promise<void> {
    if ((e.currentTarget as HTMLDetailsElement).open && licenseText === null) licenseText = await api.licenseText();
  }

  function show(id: string): void {
    document.getElementById(`hilfe-${id}`)?.scrollIntoView({ behavior: "smooth", block: "start" });
  }
  onMount(async () => {
    if (section) {
      await tick();
      document.getElementById(`hilfe-${section}`)?.scrollIntoView({ block: "start" });
    }
  });
</script>

<h2>Hilfe</h2>
{#if guide}
  {@const path = guide}
  <p><button class="secondary" onclick={() => openFile(path)} data-testid="open-guide">Anleitung (PDF) öffnen</button>
    <small class="muted">– Installation, mehrere Geräte mit Syncthing, Datensicherung, Wiederherstellen</small></p>
{/if}
<nav class="toc" aria-label="Inhalt" data-testid="help-toc">
  {#each SECTIONS as [id, title] (id)}<button class="link" onclick={() => show(id)}>{title}</button>{/each}
</nav>

<article id="hilfe-start">
  <header><strong>Erste Schritte</strong></header>
  <ol>
    <li><strong>Datenordner einrichten.</strong> Beim ersten Start fragt Dienstwerk nach einem Ordner, den dein
      Synchronisationsprogramm (Syncthing, Nextcloud …) abgleicht, z. B. <code>~/Sync/Dienstwerk</code>. Dort liegt der
      gemeinsame Datenbestand aller Geräte.</li>
    <li><strong>Persönliche Daten eintragen</strong> (<em>Mehr → Persönliche Daten</em>): Name,
      Sozialversicherungsnummer, Geburtsdatum, Anschrift, IBAN. Sie stehen im Anforderungsformular, werden aber
      <strong>nur auf diesem Gerät</strong> gespeichert und nie synchronisiert.</li>
    <li><strong>Formularvorlagen hinzufügen</strong> (<em>Mehr → Einstellungen → Formularvorlagen</em>): Die
      Anforderungsformulare der Diözese Linz (Monats-, Quartals- und 2-Tage-Aufzeichnung zum kleinen
      Freiwilligenpauschale) gehören der Diözese und werden deshalb nicht mit Dienstwerk mitgeliefert. Die Excel-Dateien
      der Formulare einmal besorgen (bei der Diözese bzw. der Pfarre) und dort hinzufügen – Dienstwerk erkennt sie am
      Inhalt, der Dateiname ist egal. Sie landen im Datenordner unter <code>vorlagen/</code>, damit alle Geräte sie
      haben. Erkannt werden genau die Fassungen, für die Dienstwerk die Felder kennt; ändert die Diözese ein Formular,
      braucht es dafür eine neue Dienstwerk-Version.</li>
    <li><strong>Orte und Zahler</strong> anlegen – oder die Papieraufzeichnungen importieren
      (<em>Mehr → Import</em>, siehe <button class="link" onclick={() => show("csv")}>CSV-Import</button>). Jeder Ort hat einen
      Zahler (Pfarre bzw. Pfarrteilgemeinde), einen Standardbetrag und einen üblichen Beginn.</li>
    <li><strong>Dienste erfassen</strong> (<em>Dienste</em>): Datum, Ort – Betrag, Zahler und Beginn kommen vom Ort.
      Kurzschreibweisen: <code>6.9.</code> oder <code>6.9.26</code> für das Datum, <code>930</code> für 9:30.</li>
    <li><strong>Nummern in den Listen:</strong> Die Spalte <strong>#</strong> zählt genau das, was gerade angezeigt wird,
      chronologisch ab 1 – nach Filtern also neu. Die feste Nummer jedes Dienstes (wie auf dem Papier) bleibt gespeichert:
      sie erscheint beim Darüberfahren mit der Maus, auf der Detailseite und auf den Check-out-Ausdrucken.</li>
    <li><strong>Anforderungen erstellen</strong> (<em>Anforderungen → Neue Anforderung</em>): Dienste auswählen,
      Vorschau prüfen, Formulare erzeugen. Die Dateien liegen im Datenordner unter <code>requests/&lt;Jahr&gt;/</code>.
      <em>E-Mail an Zahler</em> bereitet die Nachricht vor (Empfänger aus <em>Orte &amp; Zahler</em>, Betreff nach einer
      Vorlage aus den Einstellungen); die Formulare dann im E-Mail-Programm anhängen.
      Nach dem Abgeben die Anforderung als <em>eingereicht</em> markieren.</li>
    <li><strong>Zahlungen erfassen</strong> (<em>Zahlungen → Zahlung erfassen</em>): die bezahlten Dienste ankreuzen;
      eine Zahlung kann viele Dienste abdecken. Für einzelne Dienste geht es auch direkt in der Liste mit
      <em>Als bezahlt markieren</em> (heute bezahlt). Ist eine ganze Anforderung bezahlt worden: in der Liste der
      Anforderungen oder auf ihrer Seite <em>Als bezahlt markieren …</em> – heute oder an einem anderen Tag. Erfasst wird
      eine Zahlung für alle Dienste der Anforderung, die noch nicht bezahlt sind.</li>
    <li><strong>Check-outs</strong> (<em>Mehr → Check-outs</em>) von Zeit zu Zeit ausdrucken: ein Archiv auf Papier,
      aus dem sich alles wiederherstellen lässt – auch über die QR-Codes vom Ausdruck.</li>
  </ol>
</article>

<article id="hilfe-geraete">
  <header><strong>Weitere Geräte</strong></header>
  <p>Warten, bis das Synchronisationsprogramm den Datenordner auf das neue Gerät gebracht hat, dann Dienstwerk starten
    und im Assistenten <em>Bestehenden öffnen</em> wählen. Jedes Gerät arbeitet auf einer lokalen Kopie und
    überträgt Änderungen beim Speichern, beim Schließen und mit <em>Jetzt synchronisieren</em>. Wurde auf zwei Geräten
    gleichzeitig etwas geändert, führt Dienstwerk die Änderungen zusammen. Die persönlichen Daten und die Darstellung
    (hell/dunkel) werden auf jedem Gerät eigens eingestellt.</p>
  <p><strong>Umstieg von Dienstwerk 1:</strong> Alle Geräte gemeinsam auf Dienstwerk 2 umstellen. Sobald ein Gerät den
    Datenbestand mit Version 2 gespeichert hat, kann Dienstwerk 1 ihn nur noch lesen (Nur-Lese-Modus) – verloren geht
    dabei nichts.</p>
  <p>Mehrere Datenbestände (z. B. Testdaten zum Ausprobieren) verwaltet <em>Datenbestände ▾</em>.</p>
</article>

<article id="hilfe-hinweise" data-testid="help-banners">
  <header><strong>Was die Hinweise bedeuten</strong></header>
  <dl>
    <dt><span class="swatch banner-info">Quartal … ist vorbei</span></dt>
    <dd>Ein Quartal ist zu Ende, und offiziell bezahlte Dienste daraus sind noch nicht eingereicht. Bis zwei Wochen nach
      Quartalsende sollen die Formulare abgegeben sein. <em>Jetzt erstellen</em> wählt die Dienste des Quartals vor.</dd>
    <dt><span class="swatch banner-error">Überfällig</span></dt>
    <dd>Die zwei Wochen nach Quartalsende sind vorbei, und es fehlen noch Formulare. Bar bezahlte Dienste ohne Formular
      werden nie angemahnt.</dd>
    <dt><span class="swatch banner-warning">Es gibt noch nicht übertragene Änderungen</span></dt>
    <dd>Die Änderungen sind lokal gespeichert, aber noch nicht im Datenordner. Sie werden beim nächsten Synchronisieren
      übertragen.</dd>
    <dt><span class="swatch banner-warning">Der Datenordner ist nicht erreichbar</span></dt>
    <dd>Der Ordner fehlt gerade (z. B. ein nicht eingehängtes Laufwerk). Du kannst weiterarbeiten; übertragen wird,
      sobald er wieder da ist.</dd>
    <dt><span class="swatch banner-error">Nur-Lese-Modus</span></dt>
    <dd>Ein anderes Gerät hat den Datenbestand mit einer neueren Dienstwerk-Version gespeichert. Bitte dieses Gerät
      aktualisieren; bis dahin lässt sich nichts ändern, damit nichts verloren geht.</dd>
    <dt><span class="swatch banner-info">Beim Zusammenführen gab es Hinweise</span></dt>
    <dd>Zwei Geräte haben dasselbe geändert, und Dienstwerk musste sich für eine Fassung entscheiden. Was entschieden
      wurde, steht unter <em>Mehr → Synchronisation</em>; dort lassen sich die Hinweise als gelesen markieren.</dd>
    <dt><span class="swatch banner-info">Auf einem anderen Gerät wurde etwas geändert</span></dt>
    <dd>Beim Zurückkehren ins Fenster sind Änderungen von anderen Geräten angekommen. <em>Neu laden</em> zeigt sie
      (noch nicht gespeicherte Eingaben gehen dabei verloren).</dd>
    <dt><span class="swatch test-stripe">Orange gestreifte Kopfzeile, „Testdaten“</span></dt>
    <dd>Ein als Testdaten markierter Datenbestand ist offen – zum Ausprobieren, getrennt von den echten Daten.</dd>
    <dt><span class="swatch banner-warning">Es fehlen Formularvorlagen</span></dt>
    <dd>Für das gewählte Formular ist die Excel-Datei der Diözese noch nicht hinzugefügt (siehe
      <button class="link" onclick={() => show("start")}>Erste Schritte</button>). Bis dahin lassen sich Anforderungen
      nur als „auf Papier ausgefüllt“ vermerken.</dd>
    <dt><span class="swatch banner-warning">Tageslimit überschritten</span></dt>
    <dd>Ein Zahler käme an einem Tag auf mehr als das Tageslimit. Vorschläge: einen Dienst auf den Vortag verschieben
      (z. B. die Osternacht auf Samstag), ihn bar ohne Formular abrechnen oder den Betrag kürzen.</dd>
    <dt><span class="swatch banner-warning">Überschneidende Anforderungen</span></dt>
    <dd>Für denselben Ort gibt es Formulare mit überlappendem Zeitraum, z. B. nach einem Import oder einer
      Ersatz-Anforderung. Ist eines davon verloren oder ersetzt, dieses verwerfen.</dd>
    <dt><span class="swatch banner-warning">Betrag weicht ab</span></dt>
    <dd>Eine Zahlung ist höher oder niedriger als die Summe ihrer Dienste. Entweder die Dienste anpassen oder
      <em>Betrag auf Summe setzen</em>.</dd>
  </dl>
</article>

<article id="hilfe-regeln">
  <header><strong>Grenzen und Formulare</strong></header>
  <ul>
    <li><strong>Tageslimit</strong> (laut Formular 30 €) und <strong>Jahresgrenze</strong> (1.000 €) des kleinen
      Freiwilligenpauschales gelten pro Zahler oder für alle Zahler zusammen – einstellbar unter
      <em>Mehr → Einstellungen</em>. Bar bezahlte Dienste <strong>ohne Formular</strong> zählen nie dazu.</li>
    <li><strong>Quartalsformular</strong>: für ein abgeschlossenes Quartal, ein Formular pro Zahler, bis zu 8 Tage;
      mehr Tage werden auf „Teil 1“, „Teil 2“ … aufgeteilt.</li>
    <li><strong>Monatsformular</strong>: für abgeschlossene Monate des laufenden Quartals, oder wenn es ausdrücklich
      gewählt wird.</li>
    <li><strong>2-Tage-Formular</strong>: für ein bis zwei Dienste, nur wenn ausdrücklich gewählt. Jedes bekommt pro
      Zahler und Jahr eine laufende Nummer (2T01 …).</li>
    <li>Die Zeiträume eines Orts dürfen sich nicht überschneiden. Die Option <em>Notfall</em> erlaubt das ausnahmsweise,
      z. B. als Ersatz für ein verlorenes Formular.</li>
    <li>Ein Formular ist erst möglich, wenn sein Zeitraum vorbei ist. Verlangt ein Zahler es ausnahmsweise früher (z. B.
      alles für das 4. Quartal noch vor Weihnachten), die künftigen Dienste eintragen und bei der neuen Anforderung
      <em>Im Voraus</em> ankreuzen. „Automatisch“ nimmt dann auch für das laufende Quartal das Quartalsformular.</li>
    <li><span class="badge st-ahead">im Voraus</span> markiert Dienste, die noch nicht stattgefunden haben, Anforderungen,
      deren Zeitraum noch nicht vorbei ist, und Zahlungen, die erst kommen oder für künftige Dienste sind. Die
      Markierung verschwindet von selbst, sobald der Tag bzw. Zeitraum vorbei ist.</li>
    <li><span class="badge st-today">heute</span> markiert, was heute stattfindet: Dienste von heute, heute erwartete
      Zahlungen und Anforderungen, deren Zeitraum heute endet. War es im Voraus erfasst, steht dabei
      <span class="badge st-today was-ahead">heute · im Voraus erfasst</span> (gestrichelt) – bitte prüfen, ob es so
      eingetreten ist. Die Übersicht sammelt alles im Voraus Erfasste, dessen Tag inzwischen gekommen ist, bis
      <em>Alles geprüft</em> geklickt wird – auch wenn Dienstwerk an dem Tag nicht geöffnet war.</li>
    <li>Die Dateinamen der Formulare lassen sich unter <em>Mehr → Einstellungen</em> anpassen.</li>
  </ul>
</article>

<article id="hilfe-liste" data-testid="help-list">
  <header><strong>Die Dienstliste</strong></header>
  <ul>
    <li><strong>Serien:</strong> unter dem Eingabeformular „Als Serie speichern“ – z. B. jeden Sonntag 9:30 in
      Eidenberg bis Jahresende. Alle Dienste entstehen in einem Schritt (ein Klick auf ↶ nimmt die ganze Serie zurück).</li>
    <li><strong>Kopieren:</strong> auf der Seite eines Dienstes übernimmt „Kopieren“ alle Angaben in einen neuen Dienst;
      nur das Datum ist neu einzutragen.</li>
    <li><strong>Mehrere auf einmal:</strong> Dienste links ankreuzen (die Kopfzeile kreuzt alle angezeigten an) – dann
      eine Anforderung oder eine Zahlung für sie erstellen oder sie gemeinsam löschen.</li>
    <li><strong>Zeitpunkt:</strong> der Filter zeigt Dienste im Voraus, von heute, oder – „inzwischen eingetreten“ –
      im Voraus erfasste, deren Tag inzwischen gekommen ist (zum Nachprüfen).</li>
    <li><strong>Kalender:</strong> „Kalender“ über der Liste zeigt einen Monat; ‹ und › blättern, ein Klick öffnet den
      Dienst. Die übrigen Filter gelten auch hier.</li>
    <li><strong>Auswertung nach Monaten:</strong> das Diagramm über der Liste zählt genau die angezeigten Dienste – also
      nach Ort, Zahler, Status, Suche … gefiltert. „Betrag“ und „Dienste“ schalten zwischen Betrag pro Monat und Anzahl
      der Dienste pro Monat um (auch in der Übersicht); ein Klick auf „Auswertung nach Monaten“ klappt es zu.</li>
    <li><strong>CSV-Export:</strong> „Angezeigte Dienste als CSV exportieren“ speichert genau die gefilterte Liste –
      im selben Format wie der Import, also z. B. für LibreOffice Calc.</li>
  </ul>
</article>

<article id="hilfe-tasten" data-testid="help-keys">
  <header><strong>Tastenkürzel</strong></header>
  <table>
    <tbody>
      <tr><td><kbd>F11</kbd></td><td>Vollbild ein/aus (beim Start ist das Fenster maximiert; seine Größe merkt sich Dienstwerk)</td></tr>
      <tr><td><kbd>Strg</kbd> + <kbd>Z</kbd></td><td>Letzte Änderung rückgängig machen (auch über ↶ oben; in einem Textfeld macht
        <kbd>Strg</kbd> + <kbd>Z</kbd> wie gewohnt nur das Tippen rückgängig)</td></tr>
      <tr><td><kbd>Strg</kbd> + <kbd>Y</kbd> oder <kbd>Strg</kbd> + <kbd>Umschalt</kbd> + <kbd>Z</kbd></td><td>Rückgängig Gemachtes
        wiederherstellen (↷)</td></tr>
      <tr><td><kbd>Strg</kbd> + <kbd>N</kbd></td><td>Neuer Dienst (Cursor im Datumsfeld)</td></tr>
      <tr><td><kbd>Strg</kbd> + <kbd>S</kbd></td><td>Das geöffnete Formular speichern</td></tr>
      <tr><td><kbd>Strg</kbd> + <kbd>F</kbd></td><td>In das Suchfeld der Liste springen</td></tr>
      <tr><td><kbd>Alt</kbd> + <kbd>1</kbd> … <kbd>5</kbd></td><td>Übersicht, Dienste, Anforderungen, Zahlungen, Orte &amp; Zahler</td></tr>
      <tr><td><kbd>Esc</kbd></td><td>Abbrechen bzw. Dialog schließen</td></tr>
      <tr><td><kbd>F1</kbd></td><td>Hilfe zur aktuellen Seite</td></tr>
      <tr><td><kbd>Strg</kbd> + <kbd>+</kbd> / <kbd>−</kbd> / <kbd>0</kbd></td><td>Schrift größer / kleiner / normal</td></tr>
    </tbody>
  </table>
</article>

<article id="hilfe-rueckgaengig" data-testid="help-undo">
  <header><strong>Rückgängig und Wiederherstellen</strong></header>
  <p>Jede Änderung dieser Sitzung lässt sich mit ↶ (oder <kbd>Strg</kbd> + <kbd>Z</kbd>) zurücknehmen, auch mehrere
    nacheinander; ↷ stellt sie wieder her. Der Tooltip der Schaltfläche sagt, was zurückgenommen würde. Zurückgenommen
    wird genau diese eine Änderung – was danach geändert wurde, auch auf einem anderen Gerät, bleibt erhalten.</p>
  <p>Grenzen: Die Liste gilt nur bis zum Schließen des Fensters bzw. zum Wechsel des Datenbestands. Ein erzeugtes
    Formular wird beim Zurücknehmen aus dem Datenordner entfernt, solange es unverändert ist. Versandte E-Mails,
    Check-out-PDFs, die persönlichen Daten und die Einstellungen dieses Geräts lassen sich nicht zurücknehmen.</p>
</article>

<article id="hilfe-csv" data-testid="help-csv">
  <header><strong>Papieraufzeichnungen (CSV) importieren</strong></header>
  <p>Bis zu zwei Dateien, z. B. mit LibreOffice Calc erstellt: <code>services.csv</code> (Pflicht, eine Zeile pro Dienst)
    und <code>venues.csv</code> (empfohlen, eine Zeile pro Ort: wer zahlt, Standardbetrag, üblicher Beginn). Leere
    Vorlagen gibt es unter <em>Mehr → Import</em>. Dort wird zuerst nur <strong>geprüft</strong>; importiert wird erst nach
    deiner Bestätigung, ganz oder gar nicht, und vorher wird eine Sicherung angelegt.</p>
  <h4>Format</h4>
  <ul>
    <li><strong>Zeichensatz</strong> UTF-8, <strong>erste Zeile</strong> = Spaltennamen (englisch oder deutsch, Groß-/Kleinschreibung egal),
      <strong>Trennzeichen</strong> Strichpunkt <code>;</code> (Komma geht auch). Reihenfolge der Spalten egal, leere Zelle = kein Wert.</li>
    <li>Text mit Trennzeichen oder Zeilenumbruch in Anführungszeichen: <code>"Hochzeit; vertreten"</code>.</li>
    <li><strong>Datum</strong> <code>06.01.2025</code>, <code>6.1.2025</code> oder <code>2025-01-06</code> (immer vierstelliges Jahr) ·
      <strong>Uhrzeit</strong> <code>9:30</code>, <code>09:30</code>, <code>9.30</code> · <strong>Betrag</strong> <code>20</code>,
      <code>20,00</code>, <code>20,-</code>, <code>€ 25</code> · <strong>Ja</strong> <code>ja</code>/<code>x</code>/<code>1</code>,
      <strong>Nein</strong> leer/<code>nein</code>/<code>0</code>.</li>
  </ul>
  {#each [["Spalten von services.csv", SERVICE_COLUMNS], ["Spalten von venues.csv", VENUE_COLUMNS]] as const as [title, columns] (title)}
    <details>
      <summary>{title}</summary>
      <table>
        <thead><tr><th>Spalte</th><th>Pflicht</th><th>Bedeutung</th></tr></thead>
        <tbody>{#each columns as [name, required, meaning] (name)}<tr><td><code>{name}</code></td><td>{required}</td><td>{meaning}</td></tr>{/each}</tbody>
      </table>
    </details>
  {/each}
  <h4>Regeln</h4>
  <ul>
    <li><strong>Betrag 0</strong>: der Dienst gilt als erledigt (unbezahlt); <code>requested</code> und <code>paid_on</code> werden ignoriert.</li>
    <li>Ohne <code>venues.csv</code> wird mit <em>Unbekannte Orte und Zahler automatisch anlegen</em> jeder Ort sein eigener
      Zahler – später unter <em>Orte &amp; Zahler</em> anpassbar.</li>
    <li><strong>Höchstens 30 € pro Tag</strong>: ergeben zwei Dienste an einem Tag mehr (Osternacht und Ostersonntag), warnt
      der Import und schlägt vor, die Nachtfeier auf den Samstag zu datieren.</li>
    <li><code>settlement</code> = <code>bar</code> heißt <strong>bar ohne Formular</strong>: zählt zu keinem Limit und kommt nie
      auf ein Formular. Das ist etwas anderes als <code>payment_method</code> = <code>bar</code>, das nur sagt, <em>wie</em>
      eine Zahlung ankam.</li>
  </ul>
  <h4>Wie Anforderungen und Zahlungen entstehen</h4>
  <ul>
    <li><strong>Anforderungen:</strong> Dienste mit gleichem Zahler, Monat, <code>requested</code>-Wert und
      <code>request_group</code> bilden eine Anforderung (als Monatsformular). <code>request_group</code> kann nur aufteilen,
      z. B. zwei Formulare desselben Monats, am selben Tag abgegeben.</li>
    <li><strong>Zahlungen:</strong> Dienste mit gleichem Zahler, <code>paid_on</code>, <code>payment_method</code> und
      <code>payment_ref</code> bilden eine Zahlung über die Summe ihrer Beträge. <code>payment_group</code> legt die Zahlung
      vollständig fest – auch über mehrere Zahler hinweg (eine Überweisung für zwei Zahler).</li>
    <li>Alles lässt sich danach in der App korrigieren.</li>
  </ul>
  <h4>Beispiel</h4>
  <pre><code>nr;date;time;venue;fee;requested;paid_on;payment_method;note
1;06.01.2025;09:30;Eidenberg;;12.02.2025;03.03.2025;bank;Hl. Drei Könige
2;02.02.2025;10:00;Musterort;0;;;;"Probe; unbezahlt"
3;16.03.2025;09:30;Eidenberg;25;x;;;Firmung
4;20.04.2025;05:30;Eidenberg;;;;;Osternacht</code></pre>
  <p>Nr. 1 ist angefordert (12.02.) und bezahlt (03.03.), Nr. 2 erledigt ohne Bezahlung, Nr. 3 angefordert (Datum
    unbekannt), Nr. 4 offen.</p>
  <h4>LibreOffice Calc</h4>
  <ol>
    <li>Vorlage öffnen (Trennzeichen Strichpunkt, Zeichensatz UTF-8).</li>
    <li>Vor dem Tippen die Spalten mit Datum und Uhrzeit markieren → <em>Format → Zellen → Text</em>, damit Calc nichts umformatiert.</li>
    <li><em>Datei → Speichern unter</em> → „Text CSV (.csv)“ → Zeichensatz UTF-8, Feldtrenner <code>;</code>,
      Zeichenkettentrenner <code>"</code>, „Zelleninhalt wie angezeigt speichern“ ankreuzen.</li>
  </ol>
</article>

<article id="hilfe-daten">
  <header><strong>Wo die Daten liegen</strong></header>
  <ul>
    <li><strong>Datenordner</strong> (synchronisiert): <code>dienstwerk.sqlite</code> (der gemeinsame Datenbestand),
      <code>export/</code> (JSON und CSV, menschenlesbar), <code>history/</code> (automatische Sicherungen),
      <code>requests/&lt;Jahr&gt;/</code> (erzeugte Formulare), <code>vorlagen/</code> (die Formularvorlagen der Diözese), <code>checkouts/&lt;Jahr&gt;/</code> (Check-outs als PDF und JSON).</li>
    <li><strong>Auf jedem Gerät</strong> (nicht synchronisiert): die Arbeitskopie und die Einstellungen dieses Geräts,
      darunter die persönlichen Daten (<code>profile.toml</code>).</li>
    <li><code>dienstwerk.sqlite</code> im Datenordner nie direkt bearbeiten: Dienstwerk arbeitet auf einer lokalen Kopie und
      ersetzt die Datei in einem Schritt.</li>
  </ul>
</article>

<article id="hilfe-ueber" data-testid="help-about">
  <header><strong>Über Dienstwerk und Lizenz</strong></header>
  <p>Dienstwerk – Copyright © 2026 Imanuel Leibovitz</p>
  <p>Dieses Programm ist freie Software: Sie können es unter den Bedingungen der GNU General Public License, wie von
    der Free Software Foundation veröffentlicht, weitergeben und/oder verändern, entweder gemäß Version 3 der Lizenz
    oder (nach Ihrer Wahl) jeder späteren Version.</p>
  <p>Dieses Programm wird in der Hoffnung verbreitet, dass es nützlich sein wird, aber <strong>ohne jede
    Gewährleistung</strong>; sogar ohne die implizite Gewährleistung der Marktreife oder der Verwendbarkeit für einen
    bestimmten Zweck. Einzelheiten stehen in der GNU General Public License.</p>
  <p class="muted"><small>Die eingebauten Schriften (Liberation) stehen unter der SIL Open Font License 1.1, die
    verwendeten Bibliotheken unter ihren eigenen, mit der GPL vereinbaren Lizenzen.</small></p>
  <details ontoggle={showLicense} data-testid="license">
    <summary>Lizenztext (GNU General Public License, Version 3 – englisch, verbindlich)</summary>
    {#if licenseText}<pre class="license">{licenseText}</pre>{:else}<p aria-busy="true">Wird geladen …</p>{/if}
  </details>
</article>

<style>
  .license { white-space: pre-wrap; font-size: .8rem; max-height: 30rem; overflow: auto; padding: .8rem; }
  .toc { display: flex; flex-wrap: wrap; gap: .4rem 1.2rem; margin-bottom: 1rem; }
  dt { margin-top: .8rem; }
  dd { margin-left: 0; }
  .swatch { display: inline-block; padding: .15rem .6rem; border-radius: var(--pico-border-radius); font-weight: 600; }
  .test-stripe { background: repeating-linear-gradient(-45deg, #f5a623 0 10px, #ffd27a 10px 20px); color: #3d2600; }
  pre { padding: .8rem; }
</style>
