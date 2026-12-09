<script lang="ts">
  // Requests (port of requests.html).
  import { onMount } from "svelte";
  import Ahead from "../components/Ahead.svelte";
  import Today from "../components/Today.svelte";
  import Count from "../components/Count.svelte";
  import { COUNT_HINT, runningCounts } from "../lib/counts";
  import { api, type RequestList } from "../lib/api";
  import { reportError } from "../lib/errors.svelte";
  import { navigate } from "../lib/router.svelte";

  let status = $state("");
  let list = $state<RequestList | null>(null);
  async function load(): Promise<void> {
    list = await api.listRequests(status);
  }
  onMount(() => { load().catch(reportError); });
  const tabs = [["", "Alle"], ["draft", "Entwürfe"], ["submitted", "Eingereicht"], ["void", "Verworfen"]] as const;
  const counts = $derived(list ? runningCounts(list.rows, (r) => [r.period, r.number]) : []);
</script>

<h2>Anforderungen</h2>
{#if list}
  <p>
    {#if list.open_count > 0}{list.open_count} offene Dienste warten auf eine Anforderung.{/if}
    <button class="inline-button" onclick={() => navigate("request-new")} data-testid="new-request">Neue Anforderung …</button>
  </p>
  <nav class="tabs" aria-label="Status">
    {#each tabs as [key, label] (key)}
      <button class="link" aria-current={status === key ? "page" : undefined}
        onclick={() => { status = key; void load(); }}>{label}</button>
    {/each}
  </nav>
  <table class="striped" data-testid="requests">
    <thead><tr><th class="num" title={COUNT_HINT}>#</th><th>Zahler</th><th>Zeitraum</th><th>Formular</th><th>Status</th><th>eingereicht</th>
      <th class="num">Dienste</th><th class="num">Summe</th><th>bezahlt</th></tr></thead>
    <tbody>
      {#each list.rows as r, i (r.id)}
        <tr class:ahead={r.ahead} class:today={r.today} class:was-ahead={r.today} data-testid={`request-${r.number}`}>
          <td class="num"><Count count={counts[i] ?? 0} number={r.number} onclick={() => navigate("request", r.id)} /></td>
          <td>{r.payer}</td><td>{r.label}</td>
          <td>{r.form_label}{#if r.manual} <small class="muted">(auf Papier)</small>{/if}</td>
          <td><span class={`badge req-${r.status}`}>{r.status_label}</span> {#if r.ahead}<Ahead title="Der Zeitraum ist noch nicht vorbei." />{/if}{#if r.today}<Today ahead what="erstellt" />{/if}</td>
          <td>{r.submitted_on}</td><td class="num">{r.count}</td><td class="num">{r.total}</td>
          <td>{r.paid_count === r.count ? "ja" : r.paid_count > 0 ? `${r.paid_count} von ${r.count}` : ""}</td>
        </tr>
      {:else}
        <tr><td colspan="9" class="muted">Keine Anforderungen.</td></tr>
      {/each}
    </tbody>
  </table>
{/if}

<style>
  .tabs { display: flex; gap: 1.2rem; margin-bottom: .8rem; }
  .tabs button[aria-current="page"] { font-weight: 700; text-decoration: none; }
  .inline-button { width: auto; margin-left: 1rem; }
</style>
