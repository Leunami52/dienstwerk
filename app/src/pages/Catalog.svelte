<script lang="ts">
  // Venues and payers (port of catalog.html).
  import { onMount } from "svelte";
  import EmailLinks from "../components/EmailLinks.svelte";
  import { api, type Catalog } from "../lib/api";
  import { reportError } from "../lib/errors.svelte";
  import { navigate } from "../lib/router.svelte";

  let data = $state<Catalog | null>(null);
  onMount(() => {
    api.getCatalog().then((c) => (data = c), reportError);
  });
</script>

<h2>Orte</h2>
<p class="muted">Kirchen bzw. Orte der Dienste – mit dem Zahler, an den Dienste dort gehen, und Vorgaben für die Erfassung.</p>
{#if data}
  <table data-testid="venues">
    <thead><tr><th>Ort</th><th>Zahler</th><th class="num">Betrag</th><th>Beginn</th><th>Abrechnung</th><th class="num">Dienste</th><th></th></tr></thead>
    <tbody>
      {#each data.venues as v (v.id)}
        <tr class:muted={!v.active} data-testid={`venue-${v.name}`}>
          <td><strong>{v.name}</strong>{#if v.full_name}<br /><small class="muted">{v.full_name}</small>{/if}
            {#if !v.active}<span class="badge">inaktiv</span>{/if}</td>
          <td>{v.payer_short}</td><td class="num">{v.fee}</td><td>{v.time}</td><td>{v.settlement_label}</td>
          <td class="num">{v.uses}</td>
          <td><button class="link" onclick={() => navigate("venue", v.id)} data-testid="edit-venue">Bearbeiten</button></td>
        </tr>
      {:else}
        <tr><td colspan="7" class="muted">Noch keine Orte.</td></tr>
      {/each}
    </tbody>
  </table>
  <button onclick={() => navigate("venue", "new")} data-testid="new-venue">Neuer Ort …</button>

  <h2>Zahler</h2>
  <p class="muted">Wer bezahlt (z. B. eine Pfarrteilgemeinde). Der Kurzname erscheint in Dateinamen und auf Formularen.</p>
  <table data-testid="payers">
    <thead><tr><th>Kurzname</th><th>Name</th><th>Kontakt</th><th>Pfarre</th><th class="num">Betrag</th><th class="num">Orte</th><th class="num">Dienste</th><th></th></tr></thead>
    <tbody>
      {#each data.payers as p (p.id)}
        <tr class:muted={!p.active} data-testid={`payer-${p.short_name}`}>
          <td><strong>{p.short_name}</strong>{#if !p.active} <span class="badge">inaktiv</span>{/if}</td>
          <td>{p.name}</td>
          <td class="contact-cell">{#if p.contact_person}{p.contact_person}<br />{/if}{#if p.email}<EmailLinks addresses={p.email} /><br />{/if}{#if p.phone}<small>{p.phone}</small>{/if}</td>
          <td>{p.parent_short}</td><td class="num">{p.fee}</td><td class="num">{p.venue_count}</td>
          <td class="num">{p.uses}</td>
          <td><button class="link" onclick={() => navigate("payer", p.id)} data-testid="edit-payer">Bearbeiten</button></td>
        </tr>
      {/each}
    </tbody>
  </table>
  <button class="secondary" onclick={() => navigate("payer", "new")} data-testid="new-payer">Neuer Zahler …</button>
{/if}

<style>
  .contact-cell { font-size: .9rem; }
</style>
