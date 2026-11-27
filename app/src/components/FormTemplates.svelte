<script lang="ts">
  // The diocese's form templates: not distributed with Dienstwerk, added once (into the data folder, so every
  // device has them). Each file is recognised by its checksum, whatever its name.
  import { onMount } from "svelte";
  import { open } from "@tauri-apps/plugin-dialog";
  import { api, type TemplateList } from "../lib/api";
  import { reportError } from "../lib/errors.svelte";
  import { addNotes } from "../lib/notes.svelte";

  let list = $state<TemplateList | null>(null);
  let typed = $state("");
  let busy = $state(false);

  const load = async (): Promise<void> => {
    try {
      list = await api.templateStatus();
    } catch (e) {
      reportError(e);
    }
  };
  onMount(load);

  async function add(paths: string[]): Promise<void> {
    if (!paths.length) return;
    busy = true;
    try {
      addNotes(await api.importTemplates(paths));
      typed = "";
      await load();
    } catch (e) {
      reportError(e);
    } finally {
      busy = false;
    }
  }

  async function pick(): Promise<void> {
    const chosen = await open({ multiple: true, title: "Formulare der Diözese wählen", filters: [{ name: "Excel", extensions: ["xlsx"] }] });
    if (Array.isArray(chosen)) await add(chosen);
  }
</script>

<article id="formularvorlagen" data-testid="templates">
  <header><strong>Formularvorlagen</strong></header>
  <p class="muted"><small>Die Anforderungsformulare stammen von der Diözese und werden nicht mit Dienstwerk mitgeliefert.
    Die Excel-Dateien der Formulare einmal hier hinzufügen – Dienstwerk erkennt sie am Inhalt (der Dateiname ist egal)
    und legt sie im Datenordner ab, damit alle Geräte sie haben.</small></p>
  {#if list}
    <ul class="templates" data-testid="template-list">
      {#each list.templates as t (t.id)}
        <li data-testid={`template-${t.id}`} class:missing={!t.found}>
          {#if t.found}<span class="badge st-paid">vorhanden</span>{:else}<span class="badge st-deleted">fehlt</span>{/if}
          {t.name}
        </li>
      {/each}
    </ul>
    <div role="group">
      <input bind:value={typed} placeholder="Pfad einer Formulardatei (oder „Dateien wählen …“)" aria-label="Pfad einer Formulardatei"
        data-testid="template-path" onkeydown={(e) => { if (e.key === "Enter") { e.preventDefault(); void add([typed.trim()]); } }} />
      {#if typed.trim()}<button type="button" class="secondary" onclick={() => add([typed.trim()])} disabled={busy} data-testid="template-add">Hinzufügen</button>{/if}
      <button type="button" class="secondary" onclick={pick} disabled={busy}>Dateien wählen …</button>
    </div>
    <small class="muted">Ablage: <code>{list.folder}</code></small>
  {/if}
</article>

<style>
  .templates { list-style: none; padding-left: 0; }
  .templates li { margin-bottom: .3rem; }
  .templates .badge { margin-right: .5rem; }
</style>
