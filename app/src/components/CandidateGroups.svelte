<script lang="ts">
  // Services to choose for a payment, grouped (by request, cash, not requested, other payment).
  import type { CandidateGroup } from "../lib/api";
  import Ahead from "./Ahead.svelte";
  import Today from "./Today.svelte";
  import Count from "./Count.svelte";
  import { runningCounts, serviceKey } from "../lib/counts";
  interface Props {
    groups: CandidateGroup[];
    checked: Set<string>;
    onchange: (next: Set<string>) => void;
  }
  let { groups, checked, onchange }: Props = $props();

  function set(ids: string[], on: boolean): void {
    const next = new Set(checked);
    for (const id of ids) {
      if (on) next.add(id);
      else next.delete(id);
    }
    onchange(next);
  }
</script>

{#each groups as g (g.key)}
  {@const ids = g.rows.map((r) => r.id)}
  {@const counts = runningCounts(g.rows, serviceKey)}
  <article class="select-group" class:moving={g.moving} data-testid="candidate-group">
    <header>
      <label><input type="checkbox" checked={ids.every((i) => checked.has(i))} onchange={(e) => set(ids, e.currentTarget.checked)} />
        {g.label}</label>
    </header>
    <table><tbody>
      {#each g.rows as r, i (r.id)}
        <tr class:ahead={r.ahead} class:today={r.today} class:was-ahead={r.today && r.entered_ahead}>
          <td><input type="checkbox" checked={checked.has(r.id)} onchange={(e) => set([r.id], e.currentTarget.checked)}
            aria-label={`Nr. ${r.number}`} data-testid={`pick-${r.number}`} /></td>
          <td class="num"><Count count={counts[i] ?? 0} number={r.number} /></td><td class="nowrap">{r.date_label}</td><td>{r.venue}</td><td>{r.note}</td>
          <td class="num">{r.fee}</td>
          <td>{#if r.ahead}<Ahead title="Der Dienst liegt noch in der Zukunft." />{/if}{#if r.today}<Today ahead={r.entered_ahead} />{/if}</td>
        </tr>
      {/each}
    </tbody></table>
  </article>
{:else}
  <p class="muted">Keine passenden Dienste.</p>
{/each}
