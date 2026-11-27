<script lang="ts">
  // Reminders about finished quarters whose forms aren't submitted yet (the banners of the 1.x base page).
  import type { QuarterInfo, QuarterReminder } from "../lib/api";
  import { navigate } from "../lib/router.svelte";

  interface Props { quarter: QuarterInfo }
  let { quarter }: Props = $props();
  const due = $derived(quarter.reminders.filter((r) => !r.overdue));
  const overdue = $derived(quarter.reminders.filter((r) => r.overdue));
  const services = (n: number): string => `${n} Dienst${n === 1 ? "" : "e"}`;
  function open(r: QuarterReminder): void {
    if (r.count > r.drafts) navigate("request-new", r.key);
    else navigate("requests");
  }
</script>

{#each due as r (r.key)}
  <div class="banner banner-info quarter-banner" role="status" data-testid="quarter-due">
    <span><strong>Quartal {r.label} ist vorbei</strong> – {r.count} offiziell bezahlte{r.count === 1 ? "r" : ""} Dienst{r.count === 1 ? "" : "e"}
      ({r.total}) {r.count === 1 ? "ist" : "sind"} noch nicht eingereicht. Bitte bis <strong>{r.deadline}</strong> die Formulare
      erstellen und einreichen.
      {#if r.drafts}({r.drafts} davon schon als Entwurf – nach dem Abgeben
        <button class="link" onclick={() => navigate("requests")}>als „eingereicht“ markieren</button>.){/if}</span>
    {#if r.count > r.drafts}<button class="link" onclick={() => navigate("request-new", r.key)}>Jetzt erstellen</button>{/if}
  </div>
{/each}
{#if overdue.length}
  <div class="banner banner-error quarter-banner" role="alert" data-testid="quarter-overdue">
    <span><strong>Überfällig:</strong> Für
      {#each overdue as r, i (r.key)}{i ? ", " : ""}<button class="link" onclick={() => open(r)}>{r.label}</button>
        ({services(r.count)}, {r.total}{#if r.drafts}, davon {r.drafts} im Entwurf{/if}){/each}
      wurde die 2-Wochen-Frist nach Quartalsende überschritten – die Formulare sind noch nicht eingereicht.</span>
  </div>
{/if}
