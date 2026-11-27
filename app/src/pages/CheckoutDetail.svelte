<script lang="ts">
  // One check-out with its services as printed (port of checkout_detail.html).
  import { onMount } from "svelte";
  import Count from "../components/Count.svelte";
  import { COUNT_HINT, runningCounts } from "../lib/counts";
  import { api, type CheckoutDetail } from "../lib/api";
  import { reportError } from "../lib/errors.svelte";
  import { openFile, showInFolder } from "../lib/files";
  import { localTime } from "../lib/format";
  import { navigate } from "../lib/router.svelte";

  interface Props { id: string }
  let { id }: Props = $props();
  let detail = $state<CheckoutDetail | null>(null);
  onMount(() => {
    api.checkoutDetail(id).then((d) => (detail = d), reportError);
  });
  const counts = $derived(detail ? runningCounts(detail.items, (s) => [s.iso, s.time, s.number]) : []);
</script>

<p><button class="link" onclick={() => navigate("checkouts")}>← Check-outs</button></p>
{#if detail}
  {@const pdf = detail.pdf_path}
  <h2>Check-out Nr. {detail.number}</h2>
  <p class="muted">{detail.kind_label} · erstellt {localTime(detail.created_at)} · {detail.items.length} Dienste</p>
  {#if pdf}
    <p class="actions"><button onclick={() => openFile(pdf)}>PDF öffnen</button>
      <button class="secondary" onclick={() => showInFolder(pdf)}>Im Ordner zeigen</button></p>
  {:else}
    <p class="muted">Die PDF-Datei liegt nicht auf diesem Gerät.</p>
  {/if}
  <div class="overflow-auto">
    <table class="striped" data-testid="checkout-items">
      <thead><tr><th class="num" title={COUNT_HINT}>#</th><th>Datum</th><th>Beginn</th><th>Ort</th><th>Zahler</th><th class="num">Betrag</th><th>Notiz</th><th></th></tr></thead>
      <tbody>
        {#each detail.items as s, i (s.service_id)}
          <tr class:muted={s.deleted}>
            <td class="num"><Count count={counts[i] ?? 0} number={s.number} /></td><td>{s.date}</td><td>{s.time}</td><td>{s.venue}</td><td>{s.payer}</td>
            <td class="num">{s.fee}</td><td>{s.note}</td><td><small>{s.change}</small></td>
          </tr>
        {/each}
      </tbody>
    </table>
  </div>
{/if}
