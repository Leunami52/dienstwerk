<script lang="ts">
  // Check-outs: printouts for the archive with all data as QR codes (port of checkouts.html).
  import { onMount } from "svelte";
  import Count from "../components/Count.svelte";
  import { COUNT_HINT, runningCounts } from "../lib/counts";
  import { api, apiError, type CheckoutList } from "../lib/api";
  import { reportError } from "../lib/errors.svelte";
  import { openFile, showInFolder } from "../lib/files";
  import { localTime } from "../lib/format";
  import { addNote } from "../lib/notes.svelte";
  import { navigate } from "../lib/router.svelte";

  interface Props { onchanged: () => void }
  let { onchanged }: Props = $props();
  let list = $state<CheckoutList | null>(null);
  let selected = $state<string[]>([]);
  let busy = $state(false);
  let created = $state<string | null>(null);

  const load = async (): Promise<void> => {
    try {
      list = await api.listCheckouts();
    } catch (e) {
      reportError(e);
    }
  };
  onMount(load);

  async function create(kind: string): Promise<void> {
    busy = true;
    try {
      const result = await api.createCheckout(kind, kind === "combined" ? selected : []);
      addNote("success", result.note.text);
      created = result.pdf_path;
      selected = [];
      onchanged();
      await load();
    } catch (e) {
      const err = apiError(e);
      addNote(err.code === "nothing_new" ? "info" : "error", err.message);
    } finally {
      busy = false;
    }
  }
  const counts = $derived(list ? runningCounts(list.rows, (r) => [r.created_at, r.number]) : []);
</script>

<h2>Check-outs</h2>
<p class="muted">Ein Check-out ist ein Ausdruck für dein Archiv. Er enthält Dienste, Anforderungen, Zahlungen, Orte und Zahler –
  und dieselben Daten als QR-Codes, damit sich alles auch vom Papier wiederherstellen lässt
  (<button class="link" onclick={() => navigate("import")}>Import → Aus Check-out wiederherstellen</button>).
  Die PDFs liegen im Datenordner unter <code>checkouts/</code>.</p>
{#if created}
  <div class="banner banner-success" data-testid="checkout-created">
    PDF erstellt. <button class="link" onclick={() => created && openFile(created)}>Öffnen</button> ·
    <button class="link" onclick={() => created && showInFolder(created)}>Im Ordner zeigen</button>
  </div>
{/if}
{#if list}
  <div class="grid">
    <article>
      <header><strong>Neues und Geändertes</strong></header>
      {#if list.pending}
        <p><strong>{list.pending}</strong> Dienst{list.pending === 1 ? " ist" : "e sind"} seit dem letzten Check-out neu,
          geändert (z. B. inzwischen bezahlt) oder gelöscht.</p>
      {:else}
        <p class="muted">Seit dem letzten Check-out hat sich nichts geändert.</p>
      {/if}
      <button disabled={!list.pending || busy} aria-busy={busy} onclick={() => create("delta")} data-testid="checkout-delta">Check-out erstellen</button>
    </article>
    <article>
      <header><strong>Vollständig</strong></header>
      <p>Alle {list.total} Dienste mit ihrem aktuellen Stand – z. B. einmal im Jahr als Gesamtarchiv.</p>
      <button class="secondary" disabled={!list.total || busy} onclick={() => create("full")} data-testid="checkout-full">Vollständigen Check-out erstellen</button>
    </article>
  </div>
  {#if list.rows.length}
    <div class="overflow-auto">
      <table class="striped" data-testid="checkouts">
        <thead><tr><th></th><th class="num" title={COUNT_HINT}>#</th><th>erstellt</th><th>Art</th><th class="num">Dienste</th><th>davon</th><th>Datei</th></tr></thead>
        <tbody>
          {#each list.rows as r, i (r.id)}
            <tr>
              <td><input type="checkbox" bind:group={selected} value={r.id} aria-label={`Check-out Nr. ${r.number} für Rekonstruktion`} /></td>
              <td class="num"><Count count={counts[i] ?? 0} number={r.number} onclick={() => navigate("checkout", r.id)} testid="open-checkout" /></td>
              <td class="nowrap">{localTime(r.created_at)}</td>
              <td>{r.kind_label}{#if r.sources.length} <small class="muted">aus Nr. {r.sources.join(", ")}</small>{/if}</td>
              <td class="num">{r.count}</td>
              <td class="muted">{#if r.kind === "delta"}neu {r.new_count}, geändert {r.changed_count}{#if r.removed_count}, gelöscht {r.removed_count}{/if}{/if}</td>
              <td>{#if r.pdf_path}{@const pdf = r.pdf_path}<button class="link" onclick={() => openFile(pdf)}>PDF</button> ·
                <button class="link" onclick={() => showInFolder(pdf)}>Ordner</button>{:else}<span class="muted">nicht auf diesem Gerät</span>{/if}</td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
    <details>
      <summary>Rekonstruktion: verlorene Ausdrucke neu erstellen …</summary>
      <p class="muted">Oben die gewünschten Check-outs ankreuzen. Es entsteht ein neuer Check-out mit genau dem damals gedruckten
        Stand (bei mehreren gilt jeweils der neueste Stand eines Dienstes).</p>
      <button class="secondary outline" disabled={!selected.length || busy} onclick={() => create("combined")}>Aus ausgewählten Check-outs neu erstellen</button>
    </details>
  {/if}
{/if}
