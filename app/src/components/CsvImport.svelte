<script lang="ts">
  // Paper records from CSV: check first, import only if everything fits (used by the wizard and the import page).
  import { open } from "@tauri-apps/plugin-dialog";
  import { api, apiError, type ImportReport } from "../lib/api";
  import type { Snippet } from "svelte";

  interface Props {
    onimported: () => void;
    /** Buttons shown while nothing was imported (e.g. "Überspringen"). */
    extra?: Snippet;
    /** Shown after a successful import (e.g. "Fertig"). */
    done?: Snippet;
  }
  let { onimported, extra, done }: Props = $props();
  let servicesCsv = $state("");
  let venuesCsv = $state("");
  let autoVenues = $state(false);
  let report = $state<ImportReport | null>(null);
  let error = $state("");
  let busy = $state(false);

  async function pick(target: "services" | "venues"): Promise<void> {
    const chosen = await open({ filters: [{ name: "CSV", extensions: ["csv"] }], title: "CSV-Datei wählen" });
    if (typeof chosen !== "string") return;
    if (target === "services") servicesCsv = chosen;
    else venuesCsv = chosen;
    report = null;
  }

  async function run(execute: boolean): Promise<void> {
    error = "";
    busy = true;
    try {
      report = await api.importCsv({ services: servicesCsv, venues: venuesCsv || null, autoVenues, run: execute });
      if (execute && report.imported) onimported();
    } catch (e) {
      error = apiError(e).message;
    } finally {
      busy = false;
    }
  }
</script>

<label for="services">Dienste (services.csv)</label>
<div role="group">
  <input id="services" bind:value={servicesCsv} data-testid="field-services" oninput={() => (report = null)} />
  <button type="button" class="secondary" onclick={() => pick("services")}>Auswählen …</button>
</div>
<label for="venues">Orte und Zahler (venues.csv, optional)</label>
<div role="group">
  <input id="venues" bind:value={venuesCsv} data-testid="field-venues" oninput={() => (report = null)} />
  <button type="button" class="secondary" onclick={() => pick("venues")}>Auswählen …</button>
</div>
<label>
  <input type="checkbox" bind:checked={autoVenues} onchange={() => (report = null)} />
  Unbekannte Orte und Zahler automatisch anlegen
</label>
{#if error}<div class="banner banner-error" role="alert">{error}</div>{/if}
{#if report}
  <div data-testid="import-report">
    {#each report.errors as e (e)}<div class="flash flash-error">{e}</div>{/each}
    {#each report.warnings as w (w)}<div class="flash flash-warning">{w}</div>{/each}
    {#each report.infos as i (i)}<div class="flash flash-info">{i}</div>{/each}
    {#if report.imported}
      <div class="flash flash-success" data-testid="import-done">Importiert: {report.summary}.</div>
    {:else if report.ok}
      <div class="flash flash-success">Geprüft, keine Fehler: {report.summary}. Noch nichts gespeichert.</div>
    {:else}
      <div class="flash flash-error">{report.errors.length} Fehler – es wurde nichts importiert.</div>
    {/if}
  </div>
{/if}
<div class="actions">
  {#if report?.imported}
    {@render done?.()}
  {:else}
    {@render extra?.()}
    {#if report?.ok}
      <button data-testid="run-import" disabled={busy} aria-busy={busy} onclick={() => run(true)}>Importieren</button>
    {:else}
      <button data-testid="check-import" disabled={busy || !servicesCsv} aria-busy={busy} onclick={() => run(false)}>Prüfen</button>
    {/if}
  {/if}
</div>
