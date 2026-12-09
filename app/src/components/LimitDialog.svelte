<script lang="ts">
  // The daily-limit decision before saving (port of day_limit.html): move a service to the previous day,
  // settle this one in cash, or keep it on this day for less money.
  import type { LimitDialog } from "../lib/api";
  import Count from "./Count.svelte";
  import { COUNT_HINT, runningCounts } from "../lib/counts";
  interface Props {
    advice: LimitDialog;
    editing: boolean;
    ondecide: (action: string) => void;
    onback: () => void;
  }
  let { advice, editing, ondecide, onback }: Props = $props();
  const first = $derived(advice.options[0]);
  // all on one day: by start time, then the fixed number (a new service last)
  const counts = $derived(runningCounts(advice.services, (s) => [s.start_time, s.number ?? Number.MAX_SAFE_INTEGER]));
</script>

<article class="limit-dialog" data-testid="limit-dialog">
  <header><h2>Tageslimit überschritten</h2></header>
  <p>Am <strong>{advice.date_label}</strong> kämen <strong>{advice.total}</strong> zusammen – pro Tag sind höchstens
    <strong>{advice.limit}</strong> erlaubt (kleines Freiwilligenpauschale).</p>
  <table>
    <thead><tr><th class="num" title={COUNT_HINT}>#</th><th>Beginn</th><th>Ort</th><th>Notiz</th><th class="num">Betrag</th></tr></thead>
    <tbody>
      {#each advice.services as s, i (s.key)}
        <tr class:highlight={s.pending}>
          <td class="num"><Count count={counts[i] ?? 0} number={s.number} /></td><td>{s.start_time}</td><td>{s.venue}</td>
          <td>{s.note}{#if s.pending} <small class="muted">({editing ? "wird geändert" : "wird gespeichert"})</small>{/if}</td>
          <td class="num">{s.fee}</td>
        </tr>
      {/each}
    </tbody>
  </table>

  {#if first}
    <h3>Vorschlag: auf den Vortag verschieben</h3>
    <p>Wird ein Dienst auf <strong>{advice.previous_label}</strong> verschoben, bleiben beide Tage im Limit und es wird
      der volle Betrag bezahlt.</p>
    <p><button data-testid="limit-shift" onclick={() => ondecide(`shift:${first.key}`)}>
      „{first.label}“ auf {advice.previous_label} verschieben</button></p>
    {#if advice.options.length > 1}
      <details>
        <summary>Anderen Dienst verschieben …</summary>
        {#each advice.options.slice(1) as o (o.key)}
          <p><button class="secondary outline" onclick={() => ondecide(`shift:${o.key}`)}>
            „{o.label}“ auf {advice.previous_label} verschieben</button></p>
        {/each}
      </details>
    {/if}
  {:else}
    <p class="muted">Verschieben auf den Vortag ({advice.previous_label}) ist nicht möglich – dort ist das Limit schon
      ausgeschöpft, oder die Dienste sind bereits angefordert/bezahlt.</p>
  {/if}

  {#if advice.cash_possible}
    <h3>Wird dieser Dienst bar bezahlt?</h3>
    <p>Bar bezahlte Dienste <strong>ohne Formular</strong> zählen weder zum Tages- noch zum Jahreslimit.</p>
    <p><button class="secondary" data-testid="limit-cash" onclick={() => ondecide("cash")}>
      Bar, ohne Formular – voller Betrag, kein Limit</button></p>
  {/if}

  <h3>Am selben Tag lassen</h3>
  <div class="banner banner-warning">Dann gibt es für diesen Tag insgesamt nur <strong>{advice.limit}</strong> statt
    {advice.total} – also <strong>{advice.shortfall} weniger</strong>. Der Betrag dieses Dienstes wird auf
    <strong>{advice.reduced_fee}</strong> gesetzt.</div>
  <p class="limit-buttons">
    <button class="outline contrast" data-testid="limit-reduce" onclick={() => ondecide("reduce")}>
      Trotzdem an diesem Tag lassen – weniger Geld</button>
    <button class="outline secondary" data-shortcut="cancel" data-testid="limit-back" onclick={onback}>Zurück zur Eingabe</button>
  </p>
</article>

<style>
  .limit-buttons { display: flex; gap: 1rem; flex-wrap: wrap; }
  .limit-buttons button { width: auto; }
</style>
