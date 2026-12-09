<script lang="ts">
  // Payments (port of payments.html).
  import { onMount } from "svelte";
  import Ahead from "../components/Ahead.svelte";
  import Today from "../components/Today.svelte";
  import Count from "../components/Count.svelte";
  import { COUNT_HINT, runningCounts } from "../lib/counts";
  import { api, type PaymentList } from "../lib/api";
  import { reportError } from "../lib/errors.svelte";
  import { navigate } from "../lib/router.svelte";

  let list = $state<PaymentList | null>(null);
  onMount(() => {
    api.listPayments().then((l) => (list = l), reportError);
  });
  // (no fixed number; unknown dates first – they come from old paper records)
  const counts = $derived(list ? runningCounts(list.rows, (p) => [p.received_iso]) : []);
</script>

<h2>Zahlungen</h2>
{#if list}
  <p>
    {#if list.unpaid_count > 0}Angefordert, aber noch nicht bezahlt: {list.unpaid_count} Dienste ({list.unpaid_sum}).{/if}
    <button class="inline-button" onclick={() => navigate("payment-new")} data-testid="new-payment">Zahlung erfassen …</button>
  </p>
  <table class="striped" data-testid="payments">
    <thead><tr><th class="num" title={COUNT_HINT}>#</th><th>erhalten</th><th class="num">Betrag</th><th>Art</th><th>Zahler</th><th>Referenz</th><th class="num">Dienste</th><th></th></tr></thead>
    <tbody>
      {#each list.rows as p, i (p.id)}
        <tr class:ahead={p.ahead} class:today={p.today} class:was-ahead={p.today_entered_ahead} data-testid="payment-row">
          <td class="num"><Count count={counts[i] ?? 0} /></td>
          <td><button class="link" onclick={() => navigate("payment", p.id)} data-testid="open-payment">{p.received_on || "unbekannt"}</button></td>
          <td class="num">{p.amount}</td><td>{p.method}</td><td>{p.payer}</td><td>{p.reference}</td><td class="num">{p.count}</td>
          <td>{#if p.today}<Today ahead={p.today_entered_ahead} /> {/if}{#if p.ahead}<Ahead title="Die Zahlung oder einer ihrer Dienste liegt noch in der Zukunft." /> {/if}{#if p.mismatch}<span class="badge st-draft" title={`Summe der Dienste: ${p.expected}`}>weicht ab</span>{/if}</td>
        </tr>
      {:else}
        <tr><td colspan="8" class="muted">Noch keine Zahlungen.</td></tr>
      {/each}
    </tbody>
  </table>
{/if}

<style>
  .inline-button { width: auto; margin-left: 1rem; }
</style>
