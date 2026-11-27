<script lang="ts">
  // Sync status and merge log (port of sync.html).
  import { onMount } from "svelte";
  import { api, type Status, type SyncInfo } from "../lib/api";
  import { reportError } from "../lib/errors.svelte";
  import { localTime } from "../lib/format";
  import { addNote } from "../lib/notes.svelte";

  interface Props { status: Status; onstatus: (s: Status) => void }
  let { status, onstatus }: Props = $props();
  let info = $state<SyncInfo | null>(null);

  const load = async (): Promise<void> => {
    try {
      info = await api.syncInfo();
    } catch (e) {
      reportError(e);
    }
  };
  onMount(load);

  async function syncNow(): Promise<void> {
    try {
      const next = await api.syncNow();
      onstatus(next);
      addNote(next.dirty ? "warning" : "success", next.dirty ? "Änderungen konnten noch nicht übertragen werden." : "Synchronisiert.");
      await load();
    } catch (e) {
      reportError(e);
    }
  }

  async function acknowledge(): Promise<void> {
    try {
      addNote("success", (await api.acknowledgeMerges()).text);
      onstatus(await api.status());
      await load();
    } catch (e) {
      reportError(e);
    }
  }
  const unread = $derived(info?.logs.filter((l) => !l.acknowledged).length ?? 0);
</script>

<h2>Synchronisation</h2>
{#if info}
  <article>
    <table data-testid="sync-info">
      <tbody>
        <tr><th>Datenordner</th><td>{status.data_dir}
          {#if status.data_dir_available}<span class="badge st-paid">erreichbar</span>{:else}<span class="badge st-deleted">nicht erreichbar</span>{/if}</td></tr>
        <tr><th>Dieses Gerät</th><td>{status.device}</td></tr>
        <tr><th>Letzter Stand</th><td>{localTime(info.written_at)} von {info.written_by || "–"}</td></tr>
        <tr><th>Nicht übertragene Änderungen</th><td>{status.dirty ? "ja" : "nein"}</td></tr>
        <tr><th>Geräte bisher</th><td>{info.devices.join(", ")}</td></tr>
        <tr><th>Versionen / Sicherungen</th><td>{info.generations} Versionen, {info.snapshots} Sicherungen im Verlauf</td></tr>
        <tr><th>Datenbestand</th><td><code>{info.dataset_id}</code></td></tr>
      </tbody>
    </table>
    <button onclick={syncNow} data-testid="sync-now">Jetzt synchronisieren</button>
  </article>
  <article>
    <header><strong>Zusammenführungen</strong></header>
    <p class="muted">Wurde auf zwei Geräten gleichzeitig etwas geändert, führt Dienstwerk die Änderungen zusammen. Nur wenn
      dabei etwas entschieden werden musste, steht es hier.</p>
    {#if unread}<button class="secondary" onclick={acknowledge} data-testid="acknowledge">Alle {unread} als gelesen markieren</button>{/if}
    {#each info.logs as log (log.happened_at + log.device)}
      <section class="merge-log" class:unread={!log.acknowledged}>
        <strong>{localTime(log.happened_at)}</strong> auf {log.device}{#if !log.acknowledged} <span class="pill">neu</span>{/if}
        <ul>{#each log.summary as line (line)}<li>{line}</li>{/each}</ul>
      </section>
    {:else}
      <p class="muted">Bisher keine.</p>
    {/each}
  </article>
{/if}
