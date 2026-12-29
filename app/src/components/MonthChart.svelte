<script lang="ts">
  // Bars per month: the amount or the number of services (one at a time – they have different scales).
  import { axisLabels, yearSpan, type Month } from "../lib/months";

  interface Props {
    months: Month[];
    /** Small text after the title, e.g. which services are counted. */
    note?: string;
  }
  let { months, note = "" }: Props = $props();

  // the last choice is kept, for both places with this chart
  const KEY = "dienstwerk.chart";
  let measure = $state<"amount" | "count">(localStorage.getItem(KEY) === "count" ? "count" : "amount");
  function show(next: "amount" | "count"): void {
    measure = next;
    localStorage.setItem(KEY, next);
  }

  const value = (m: Month): number => (measure === "amount" ? m.cents : m.count);
  const services = (n: number): string => `${n} Dienst${n === 1 ? "" : "e"}`;
  const max = $derived(Math.max(1, ...months.map(value)));
  /** The highest bar carries its value, as the scale of the chart. */
  const top = $derived(months.findIndex((m) => value(m) === max));
  const title = $derived(`${measure === "amount" ? "Betrag" : "Dienste"} pro Monat ${yearSpan(months)}`);
  const labels = $derived(axisLabels(months));
  const twoLines = $derived(labels.some((l) => l.sub));
  /** Tips of the outer months stay inside the page. */
  const side = (i: number): string => (i < months.length * 0.15 ? "start" : i >= months.length * 0.85 ? "end" : "");
</script>

<div class="chart-head">
  <strong data-testid="chart-title">{title}</strong>{#if note}<small class="muted">{note}</small>{/if}
  <span class="chart-switch">
    <button type="button" class="secondary" class:outline={measure !== "amount"} aria-pressed={measure === "amount"}
      onclick={() => show("amount")} data-testid="chart-amount">Betrag</button>
    <button type="button" class="secondary" class:outline={measure !== "count"} aria-pressed={measure === "count"}
      onclick={() => show("count")} data-testid="chart-count">Dienste</button>
  </span>
</div>
<div class="chart" role="img" aria-label={`Säulendiagramm: ${title}`} data-testid="chart">
  {#each months as m, i (m.key)}
    <!-- focusable so the tooltip can be read with the keyboard (as in 1.x) -->
    <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
    <div class="chart-col" tabindex="0" data-testid={`month-${m.key}`}>
      <div class="chart-plot">
        {#if value(m)}<div class="chart-bar" style:height={`${(100 * value(m)) / max}%`}>
          {#if i === top}<span class="chart-value">{measure === "amount" ? m.total : m.count}</span>{/if}</div>{/if}
      </div>
      <span class="chart-label">{labels[i]?.label || "\u00a0"}{#if twoLines}<br />{labels[i]?.sub || "\u00a0"}{/if}</span>
      <span class={`chart-tip ${side(i)}`} role="tooltip">{m.label} {m.year}: {services(m.count)}, {m.total}</span>
    </div>
  {/each}
</div>
<details class="chart-table">
  <summary>Als Tabelle</summary>
  <table>
    <thead><tr><th>Monat</th><th class="num">Dienste</th><th class="num">Summe</th><th class="num">bezahlt</th><th class="num">angefordert</th><th class="num">offen</th></tr></thead>
    <tbody>
      {#each months as m (m.key)}
        <tr><td>{m.label}{twoLines || months.length > 24 ? ` ${m.year}` : ""}</td><td class="num">{m.count}</td><td class="num">{m.total}</td><td class="num">{m.paid}</td>
          <td class="num">{m.requested}</td><td class="num">{m.open}</td></tr>
      {/each}
    </tbody>
  </table>
</details>

<style>
  .chart-head { display: flex; flex-wrap: wrap; align-items: center; gap: .3rem .8rem; }
  .chart-switch { display: flex; gap: .3rem; margin-left: auto; }
  .chart-switch button { width: auto; margin: 0; padding: .2rem .8rem; font-size: .9em; }
  .chart-table { margin: 1rem 0 0; }
</style>
