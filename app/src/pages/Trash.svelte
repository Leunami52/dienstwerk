<script lang="ts">
  // Deleted services (port of trash.html): restore.
  import { onMount } from "svelte";
  import Count from "../components/Count.svelte";
  import { COUNT_HINT, runningCounts } from "../lib/counts";
  import { api, apiError, type TrashRow } from "../lib/api";
  import { localTime } from "../lib/format";
  import { addNote, addNotes } from "../lib/notes.svelte";
  import { reportError } from "../lib/errors.svelte";

  interface Props {
    onchanged: () => void;
  }
  let { onchanged }: Props = $props();
  let rows = $state<TrashRow[]>([]);

  async function load(): Promise<void> {
    rows = await api.listTrash();
  }
  onMount(() => { load().catch(reportError); });

  async function restore(id: string): Promise<void> {
    try {
      addNotes([await api.restoreService(id)]);
      await load();
      onchanged();
    } catch (e) {
      addNote("error", apiError(e).message);
    }
  }
  const counts = $derived(runningCounts(rows, (r) => [r.iso, r.start_time, r.number]));
</script>

<h2>Papierkorb</h2>
<p class="muted">Gelöschte Dienste. Ihre Nummern werden nicht wiederverwendet.</p>
<table data-testid="trash">
  <thead><tr><th class="num" title={COUNT_HINT}>#</th><th>Datum</th><th>Beginn</th><th>Ort</th><th class="num">Betrag</th><th>Notiz</th><th>gelöscht</th><th></th></tr></thead>
  <tbody>
    {#each rows as r, i (r.id)}
      <tr>
        <td class="num"><Count count={counts[i] ?? 0} number={r.number} /></td><td>{r.date}</td><td>{r.start_time}</td><td>{r.venue}</td><td class="num">{r.fee}</td>
        <td>{r.note}</td><td class="nowrap">{localTime(r.deleted_at)}</td>
        <td><button class="link" data-testid="restore" onclick={() => restore(r.id)}>Wiederherstellen</button></td>
      </tr>
    {:else}
      <tr><td colspan="8" class="muted">Der Papierkorb ist leer.</td></tr>
    {/each}
  </tbody>
</table>
