<script lang="ts">
  // Paper records from CSV and restoring from check-outs (port of import.html and import_restore.html).
  import { open, save } from "@tauri-apps/plugin-dialog";
  import { api, apiError, type RestoreCheck } from "../lib/api";
  import { SERVICE_COLUMNS, VENUE_COLUMNS } from "../lib/csvColumns";
  import { reportError } from "../lib/errors.svelte";
  import { addNote } from "../lib/notes.svelte";
  import { navigate } from "../lib/router.svelte";
  import CsvImport from "../components/CsvImport.svelte";

  interface Props { onchanged: () => void }
  let { onchanged }: Props = $props();

  let files = $state<string[]>([]);
  let pasted = $state("");
  let typed = $state("");
  let check = $state<RestoreCheck | null>(null);
  let overwrite = $state(false);
  let busy = $state(false);

  async function pickFiles(): Promise<void> {
    const chosen = await open({
      multiple: true,
      title: "Check-out-Dateien wählen",
      filters: [{ name: "Check-outs (PDF, JSON, Bilder)", extensions: ["pdf", "json", "png", "jpg", "jpeg", "tif", "tiff", "webp"] }],
    });
    if (Array.isArray(chosen)) files = [...new Set([...files, ...chosen])];
    check = null;
  }

  function addTyped(): void {
    const path = typed.trim();
    if (path && !files.includes(path)) files = [...files, path];
    typed = "";
    check = null;
  }

  const input = () => ({ paths: $state.snapshot(files), pasted });

  async function runCheck(): Promise<void> {
    busy = true;
    try {
      check = await api.restoreCheck(input());
      overwrite = false;
    } catch (e) {
      reportError(e);
    } finally {
      busy = false;
    }
  }

  async function apply(): Promise<void> {
    busy = true;
    try {
      addNote("success", (await api.restoreApply(input(), overwrite)).text);
      onchanged();
      navigate("services", null, true);
    } catch (e) {
      addNote("error", apiError(e).message);
    } finally {
      busy = false;
    }
  }

  async function template(kind: "services" | "venues"): Promise<void> {
    const path = await save({ defaultPath: `${kind}.csv`, filters: [{ name: "CSV", extensions: ["csv"] }] });
    if (!path) return;
    try {
      addNote("success", (await api.saveCsvTemplate(kind, path)).text);
    } catch (e) {
      reportError(e);
    }
  }
</script>

<h2>Papieraufzeichnungen importieren</h2>
<p class="muted">Zuerst wird nur <strong>geprüft</strong> – du siehst alle Fehler und Hinweise mit Zeilennummer, gespeichert wird
  nichts. Erst nach deiner Bestätigung wird importiert, und zwar ganz oder gar nicht (vorher wird eine Sicherung angelegt).</p>
<article>
  <CsvImport onimported={onchanged}>
    {#snippet done()}
      <button onclick={() => navigate("services", null, true)}>Zu den Diensten</button>
    {/snippet}
  </CsvImport>
</article>

<article id="wiederherstellen" data-testid="restore-section">
  <header><strong>Aus Check-out wiederherstellen</strong></header>
  <p>Falls Daten verloren gegangen sind: Check-out-PDFs (oder ihre JSON-Dateien) wählen – oder vom Papier: die Seiten mit den
    QR-Codes scannen bzw. fotografieren und die Bilder (oder das gescannte PDF) wählen. Mehrere Check-outs auf einmal sind möglich;
    pro Dienst gilt der neueste Stand. Auch hier wird zuerst nur geprüft.</p>
  {#if files.length}
    <ul data-testid="restore-files">
      {#each files as f (f)}<li><code>{f}</code> <button class="link" onclick={() => { files = files.filter((x) => x !== f); check = null; }}>entfernen</button></li>{/each}
    </ul>
  {/if}
  <div role="group">
    <input bind:value={typed} placeholder="Pfad einer Datei (oder „Dateien wählen …“)" aria-label="Pfad einer Check-out-Datei"
      data-testid="restore-path" onkeydown={(e) => { if (e.key === "Enter") addTyped(); }} />
    {#if typed.trim()}<button class="secondary" onclick={addTyped} data-testid="restore-add">Hinzufügen</button>{/if}
    <button class="secondary" onclick={pickFiles}>Dateien wählen …</button>
  </div>
  <details>
    <summary>… oder QR-Texte einfügen (mit dem Handy gescannt)</summary>
    <textarea bind:value={pasted} rows="5" placeholder="DB1:7:1/2:…  – ein Text pro Zeile, Reihenfolge egal" data-testid="qr-text"
      oninput={() => (check = null)}></textarea>
  </details>
  {#if !check}
    <button disabled={busy || (!files.length && !pasted.trim())} aria-busy={busy} onclick={runCheck} data-testid="restore-check">Prüfen</button>
  {:else}
    <div data-testid="restore-result">
      {#if check.sources.length}<p class="muted">Gelesen: {check.sources.join("; ")}</p>{/if}
      {#each check.problems as p (p)}<div class="banner banner-warning">{p}</div>{/each}
      {#if check.empty}
        <div class="banner banner-error">Es konnten keine Check-out-Daten gelesen werden. Es wurde nichts geändert.</div>
      {:else}
        <div class="banner banner-info">Check-out Nr. {check.checkouts.join(", ")} · {check.summary}. Noch wurde nichts gespeichert.</div>
        {#if check.additions.length}
          <h4>Fehlt im aktuellen Bestand und wird ergänzt</h4>
          <ul>{#each check.additions as a (a)}<li>{a}</li>{/each}</ul>
        {/if}
        {#if check.differences.length}
          <h4>Abweichungen ({check.differences.length}) <small class="muted">– aktueller Stand → Stand im Check-out</small></h4>
          <ul class="issues issues-warning">{#each check.differences as d (d)}<li>{d}</li>{/each}</ul>
        {/if}
        {#if check.additions.length || check.differences.length}
          <fieldset>
            <label><input type="radio" bind:group={overwrite} value={false} /> <strong>Nur Fehlendes ergänzen</strong> – am aktuellen
              Bestand wird nichts verändert (empfohlen)</label>
            {#if check.differences.length}
              <label><input type="radio" bind:group={overwrite} value={true} /> <strong>Auch Abweichungen übernehmen</strong> – der
                Stand des Check-outs ersetzt den aktuellen (neuere Änderungen gehen dabei verloren)</label>
            {/if}
          </fieldset>
          <button disabled={busy} aria-busy={busy} onclick={apply} data-testid="restore-apply">Wiederherstellen</button>
          <small class="muted">Vorher wird automatisch eine Sicherung angelegt.</small>
        {:else}
          <p>Der aktuelle Bestand enthält bereits alles aus diesen Check-outs – es gibt nichts wiederherzustellen.</p>
        {/if}
      {/if}
    </div>
  {/if}
</article>

<article>
  <header><strong>Vorlagen und Format</strong></header>
  <p>Leere Vorlagen: <button class="link" onclick={() => template("services")}>services.csv</button> ·
    <button class="link" onclick={() => template("venues")}>venues.csv</button>.
    Ausführliche Anleitung mit Beispiel: <button class="link" onclick={() => navigate("help", "csv")} data-testid="help-csv-link">Hilfe → CSV-Import</button>.</p>
  <ul>
    <li><strong>Zeichensatz</strong> UTF-8, <strong>Trennzeichen</strong> Strichpunkt <code>;</code> (Komma geht auch), erste Zeile = Spaltennamen.</li>
    <li><strong>Datum</strong> <code>06.01.2025</code> · <strong>Uhrzeit</strong> <code>9:30</code> · <strong>Betrag</strong> <code>20</code>,
      <code>20,00</code> oder <code>20,-</code> · <strong>Ja</strong> <code>x</code>/<code>ja</code>, <strong>Nein</strong> leer.</li>
    <li>Text mit <code>;</code> oder Zeilenumbruch in Anführungszeichen: <code>"Hochzeit; Vertretung"</code>.</li>
    <li>Höchstens 30 € pro Tag: zwei Dienste an einem Tag (z. B. Osternacht und Ostersonntag) ergeben eine Warnung mit Vorschlag,
      die Nachtfeier auf Samstag zu datieren.</li>
    <li>LibreOffice: Datums-/Zeitspalten vor dem Tippen als <em>Text</em> formatieren; beim Speichern „Text CSV“, UTF-8,
      Feldtrenner <code>;</code>, „Zelleninhalt wie angezeigt speichern“.</li>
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
</article>
