<script lang="ts">
  // The services of one month as a calendar (Monday first); a click opens the service.
  import type { ServiceRow } from "../lib/generated/ServiceRow";

  interface Props {
    rows: ServiceRow[];
    year: number;
    /** 1–12 */
    month: number;
    todayIso: string;
    onmove: (delta: number) => void;
    onopen: (id: string) => void;
  }
  let { rows, year, month, todayIso, onmove, onopen }: Props = $props();

  const MONTHS = ["Jänner", "Februar", "März", "April", "Mai", "Juni", "Juli", "August", "September", "Oktober", "November", "Dezember"];
  const pad = (n: number) => String(n).padStart(2, "0");
  // the weeks of the month: null = a day of the neighbouring month
  const weeks = $derived.by(() => {
    const first = new Date(year, month - 1, 1);
    const lead = (first.getDay() + 6) % 7; // Monday = 0
    const days = new Date(year, month, 0).getDate();
    const cells: (number | null)[] = [...Array<null>(lead).fill(null), ...Array.from({ length: days }, (_, i) => i + 1)];
    while (cells.length % 7) cells.push(null);
    return Array.from({ length: cells.length / 7 }, (_, w) => cells.slice(w * 7, w * 7 + 7));
  });
  const byDay = $derived.by(() => {
    const map = new Map<string, ServiceRow[]>();
    for (const r of [...rows].sort((a, b) => (a.start_time || "99").localeCompare(b.start_time || "99"))) {
      map.set(r.date, [...(map.get(r.date) ?? []), r]);
    }
    return map;
  });
  const iso = (day: number) => `${year}-${pad(month)}-${pad(day)}`;
</script>

<article class="calendar" data-testid="calendar">
  <header>
    <button class="outline secondary" onclick={() => onmove(-1)} aria-label="Voriger Monat" data-testid="cal-prev">‹</button>
    <strong data-testid="cal-title">{MONTHS[month - 1]} {year}</strong>
    <button class="outline secondary" onclick={() => onmove(1)} aria-label="Nächster Monat" data-testid="cal-next">›</button>
  </header>
  <table>
    <thead><tr>{#each ["Mo", "Di", "Mi", "Do", "Fr", "Sa", "So"] as d (d)}<th>{d}</th>{/each}</tr></thead>
    <tbody>
      {#each weeks as week, w (w)}
        <tr>
          {#each week as day, i (i)}
            {#if day === null}
              <td class="outside"></td>
            {:else}
              <td class:is-today={iso(day) === todayIso} class:sunday={i === 6} data-testid={`cal-${iso(day)}`}>
                <span class="day-number">{day}</span>
                {#each byDay.get(iso(day)) ?? [] as r (r.id)}
                  <button class={`chip st-${r.status}`} class:ahead={r.ahead} class:today={r.today} class:was-ahead={r.today && r.entered_ahead}
                    title={`Nr. ${r.number} · ${r.status_label} · ${r.fee}${r.note ? ` · ${r.note}` : ""}`} onclick={() => onopen(r.id)}>
                    {r.start_time ? `${r.start_time} ` : ""}{r.venue}
                  </button>
                {/each}
              </td>
            {/if}
          {/each}
        </tr>
      {/each}
    </tbody>
  </table>
</article>

<style>
  .calendar header { display: flex; align-items: center; justify-content: center; gap: 1rem; }
  .calendar header button { width: auto; margin: 0; padding: .2rem .8rem; }
  table { table-layout: fixed; margin: 0; }
  th { text-align: center; }
  td { vertical-align: top; height: 6.5rem; padding: .25rem; border: 1px solid var(--pico-muted-border-color); }
  td.outside { background: transparent; opacity: .3; }
  td.sunday .day-number { color: var(--pico-del-color); }
  td.is-today { outline: 2px solid var(--db-today-fg); outline-offset: -2px; background: var(--db-today-bg); }
  .day-number { display: block; font-size: .8em; font-weight: 600; margin-bottom: .15rem; }
  .chip {
    display: block; width: 100%; margin: 0 0 .15rem; padding: .05rem .3rem; font-size: .72em; text-align: left;
    white-space: nowrap; overflow: hidden; text-overflow: ellipsis; border-radius: .3rem;
    border: 1px solid var(--pico-muted-border-color); color: var(--pico-color); background: var(--pico-form-element-background-color);
  }
  .chip.st-requested { background: var(--db-info-bg); color: var(--db-info-fg); }
  .chip.st-paid { background: var(--db-ok-bg); color: var(--db-ok-fg); }
  .chip.st-settled { color: var(--pico-muted-color); }
  .chip.ahead { border-style: dotted; border-color: currentColor; }
  .chip.today { border-color: var(--db-today-fg); }
  .chip.was-ahead { border-style: dashed; }
</style>
