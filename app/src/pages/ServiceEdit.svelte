<script lang="ts">
  // Edit one service (port of service_edit.html): fields, its requests and payment, delete.
  import { onMount } from "svelte";
  import Ahead from "../components/Ahead.svelte";
  import Today from "../components/Today.svelte";
  import Count from "../components/Count.svelte";
  import { COUNT_HINT, runningCounts } from "../lib/counts";
  import { api, apiError, type LimitDialog as Limit, type ServiceDetail } from "../lib/api";
  import { reportError } from "../lib/errors.svelte";
  import { addNote, addNotes, clearNotes } from "../lib/notes.svelte";
  import { copyService, navigate } from "../lib/router.svelte";
  import LimitDialog from "../components/LimitDialog.svelte";
  import ServiceFields from "../components/ServiceFields.svelte";

  interface Props {
    id: string;
    onchanged: () => void;
  }
  let { id, onchanged }: Props = $props();

  let detail = $state<ServiceDetail | null>(null);
  let errors = $state<Record<string, string>>({});
  let limit = $state<Limit | null>(null);
  let busy = $state(false);

  onMount(() => {
    api.getService(id).then((d) => (detail = d), reportError);
  });

  async function save(action: string | null = null): Promise<void> {
    if (!detail) return;
    busy = true;
    try {
      const result = await api.saveService($state.snapshot(detail.form), id, action);
      if (result.limit) {
        limit = result.limit;
        return;
      }
      if (result.saved) {
        navigate("services");
        addNotes(result.saved.notes);
        onchanged();
      }
    } catch (e) {
      const err = apiError(e);
      errors = err.fields;
      limit = null;
      if (Object.keys(err.fields).length === 0) reportError(e);
    } finally {
      busy = false;
    }
  }

  async function remove(): Promise<void> {
    // keep the id: after leaving this page its property no longer points to this service
    const serviceId = id;
    try {
      const done = await api.deleteService(serviceId);
      navigate("services");
      clearNotes();
      addNote("info", done.text, {
        label: "Rückgängig",
        run: async () => { addNotes([await api.restoreService(serviceId)]); onchanged(); navigate("services", null, true); },
      });
      onchanged();
    } catch (e) {
      reportError(e);
    }
  }
  const requestCounts = $derived(detail ? runningCounts(detail.requests, (r) => [r.number]) : []);
</script>

<p><button class="link" onclick={() => navigate("services")}>← Dienste</button></p>
{#if limit}
  <LimitDialog advice={limit} editing={true} ondecide={(a) => save(a)} onback={() => (limit = null)} />
{:else if detail}
  <h2 data-testid="service-title">Dienst Nr. {detail.number} <small class="muted">{detail.date_label}</small>
    <span class={`badge st-${detail.status}`}>{detail.status_label}</span>
    {#if detail.ahead}<Ahead title="Der Dienst liegt noch in der Zukunft." />{/if}
    {#if detail.today}<Today ahead={detail.entered_ahead} />{/if}</h2>
  {#if detail.deleted}
    <div class="banner banner-warning">Dieser Dienst ist im Papierkorb. Zum Ändern zuerst wiederherstellen.</div>
  {:else}
    <form onsubmit={(e) => { e.preventDefault(); void save(); }}>
      <ServiceFields bind:form={detail.form} venues={detail.venues} payers={detail.payers} {errors} serviceId={id} editing={true} />
      <div class="actions">
        <button type="submit" disabled={busy} data-testid="save-edit">Speichern</button>
        <button type="button" class="secondary outline" onclick={() => navigate("services")}>Abbrechen</button>
        <button type="button" class="secondary outline" title="Neuen Dienst mit denselben Angaben erfassen" data-testid="copy-service"
          onclick={() => detail && copyService($state.snapshot(detail.form))}>Kopieren</button>
        <button type="button" class="outline contrast" data-testid="delete-service" onclick={remove}>Löschen</button>
      </div>
    </form>
  {/if}
  {#if detail.requests.length > 0}
    <h3>Anforderungen</h3>
    <table>
      <thead><tr><th class="num" title={COUNT_HINT}>#</th><th>Zeitraum</th><th>Status</th><th>eingereicht</th><th class="num">Betrag</th></tr></thead>
      <tbody>
        {#each detail.requests as r, i (r.id)}
          <tr class:ahead={r.ahead} class:today={r.today} class:was-ahead={r.today}><td class="num"><Count count={requestCounts[i] ?? 0} number={r.number} /></td><td>{r.label}</td><td>{r.status} {#if r.ahead}<Ahead title="Der Zeitraum der Anforderung ist noch nicht vorbei." />{/if}{#if r.today}<Today ahead what="erstellt" />{/if}</td><td>{r.submitted_on}</td><td class="num">{r.amount}</td></tr>
        {/each}
      </tbody>
    </table>
  {/if}
  {#if detail.payment}
    <h3>Zahlung</h3>
    <p>{detail.payment.received_on || "Datum unbekannt"} · {detail.payment.amount} · {detail.payment.method}
      {#if detail.payment.reference}· {detail.payment.reference}{/if}
      {#if detail.payment.ahead}<Ahead title="Die Zahlung oder einer ihrer Dienste liegt noch in der Zukunft." />{/if}
      {#if detail.payment.today}<Today />{/if}</p>
  {/if}
{/if}
