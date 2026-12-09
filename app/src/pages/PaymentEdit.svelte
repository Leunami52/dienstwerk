<script lang="ts">
  // Edit a payment (port of payment_edit.html): fields, its services, add or move services, delete.
  import { onMount } from "svelte";
  import Ahead from "../components/Ahead.svelte";
  import Today from "../components/Today.svelte";
  import Count from "../components/Count.svelte";
  import { runningCounts, serviceKey } from "../lib/counts";
  import { api, apiError, type AddFilter, type PaymentDetail, type PaymentForm } from "../lib/api";
  import { reportError } from "../lib/errors.svelte";
  import { addNote, addNotes, clearNotes } from "../lib/notes.svelte";
  import { navigate } from "../lib/router.svelte";
  import CandidateGroups from "../components/CandidateGroups.svelte";
  import DateInput from "../components/DateInput.svelte";
  import Field from "../components/Field.svelte";

  interface Props {
    id: string;
    onchanged: () => void;
  }
  let { id, onchanged }: Props = $props();
  let d = $state<PaymentDetail | null>(null);
  let form = $state<PaymentForm>({ received_on: "", amount: "", method: "transfer", reference: "", note: "" });
  let errors = $state<Record<string, string>>({});
  let filter = $state<AddFilter>({ others: false, payer_id: null, year: "" });
  let checked = $state<Set<string>>(new Set());
  let confirmDelete = $state(false);

  async function load(resetForm = true): Promise<void> {
    d = await api.paymentDetail(id, $state.snapshot(filter));
    if (resetForm) form = { received_on: d.received_on, amount: d.amount, method: d.method, reference: d.reference, note: d.note };
    checked = new Set();
  }
  onMount(() => { load().catch(reportError); });

  async function run(task: () => Promise<{ kind: string; text: string }[]>, resetForm = true): Promise<void> {
    errors = {};
    try {
      const notes = await task();
      clearNotes();
      addNotes(notes);
      await load(resetForm);
      onchanged();
    } catch (e) {
      const err = apiError(e);
      errors = err.fields;
      if (Object.keys(err.fields).length === 0) addNote("error", err.message);
    }
  }

  async function remove(): Promise<void> {
    try {
      const note = await api.deletePayment(id);
      navigate("payments");
      addNotes([note]);
      onchanged();
    } catch (e) {
      addNote("error", apiError(e).message);
    }
  }
  const serviceCounts = $derived(d ? runningCounts(d.services, serviceKey) : []);
</script>

<p><button class="link" onclick={() => navigate("payments")}>← Zahlungen</button></p>
{#if d}
  <h2 data-testid="payment-title">Zahlung {d.received_on ? `vom ${d.received_on}` : "(Datum unbekannt)"} über {d.amount_display}
    {#if d.ahead}<Ahead title="Die Zahlung oder einer ihrer Dienste liegt noch in der Zukunft." />{/if}
    {#if d.today}<Today ahead={d.today_entered_ahead} />{/if}</h2>
  <p class="muted">Zahler: {d.payer}</p>
  <form onsubmit={(e) => { e.preventDefault(); void run(async () => api.updatePayment(id, $state.snapshot(form))); }}>
    <div class="grid">
      <label>Erhalten am
        <DateInput name="received_on" bind:value={form.received_on} invalid={!!errors["received_on"]} />
        {#if errors["received_on"]}<small class="error">{errors["received_on"]}</small>{/if}
      </label>
      <Field label="Betrag (€)" name="amount" bind:value={form.amount} inputmode="decimal" error={errors["amount"]} />
      <label>Art
        <select bind:value={form.method}>
          <option value="transfer">Überweisung</option>
          <option value="cash">bar</option>
          <option value="unknown">unbekannt</option>
        </select>
      </label>
    </div>
    <div class="grid">
      <Field label="Referenz" name="reference" bind:value={form.reference} />
      <Field label="Notiz" name="note" bind:value={form.note} />
    </div>
    <div class="actions">
      <button type="submit" data-testid="save-payment">Speichern</button>
      {#if confirmDelete}
        <span>Zahlung löschen? Ihre Dienste gelten dann wieder als unbezahlt.</span>
        <button type="button" class="outline contrast" onclick={remove} data-testid="confirm-delete-payment">Ja, löschen</button>
        <button type="button" class="outline secondary" data-shortcut="cancel" onclick={() => (confirmDelete = false)}>Nein</button>
      {:else}
        <button type="button" class="outline contrast" onclick={() => (confirmDelete = true)} data-testid="delete-payment">Löschen …</button>
      {/if}
    </div>
  </form>

  <h3>Bezahlte Dienste</h3>
  {#if d.mismatch}
    <div class="banner banner-warning" data-testid="mismatch">Erhalten {d.amount_display}, die Dienste ergeben {d.expected}.
      <button class="link" onclick={() => run(async () => [await api.matchPaymentAmount(id)])} data-testid="match-amount">Betrag auf Summe setzen</button></div>
  {/if}
  <table data-testid="payment-services">
    <tbody>
      {#each d.services as r, i (r.id)}
        <tr class:ahead={r.ahead} class:today={r.today} class:was-ahead={r.today && r.entered_ahead}>
          <td class="num"><Count count={serviceCounts[i] ?? 0} number={r.number} /></td><td>{r.date_label} {#if r.ahead}<Ahead title="Der Dienst liegt noch in der Zukunft." />{/if}</td><td>{r.venue}</td><td>{r.note}</td><td class="num">{r.fee}</td>
          <td><button class="link" onclick={() => run(async () => [await api.unlinkFromPayment(id, r.id)], false)}
            data-testid={`unlink-${r.number}`}>entfernen</button></td>
        </tr>
      {:else}
        <tr><td class="muted">Keine Dienste.</td></tr>
      {/each}
    </tbody>
    <tfoot><tr><td colspan="4"><strong>Summe</strong></td><td class="num"><strong>{d.expected}</strong></td><td></td></tr></tfoot>
  </table>

  <details>
    <summary data-testid="add-services">Dienste hinzufügen …</summary>
    <div class="filters">
      <select value={filter.payer_id ?? ""} aria-label="Zahler"
        onchange={(e) => { filter.payer_id = e.currentTarget.value; void load(false); }}>
        <option value="">Alle Zahler</option>
        {#each d.payers as p (p.id)}<option value={p.id}>{p.label}</option>{/each}
      </select>
      <select bind:value={filter.year} aria-label="Jahr" onchange={() => load(false)}>
        <option value="">Alle Jahre</option>
        {#each d.years as y (y)}<option value={y}>{y}</option>{/each}
      </select>
      <label class="inline-check"><input type="checkbox" bind:checked={filter.others} onchange={() => load(false)} />
        auch Dienste anderer Zahlungen (werden verschoben)</label>
    </div>
    <CandidateGroups groups={d.add_groups} {checked} onchange={(n) => (checked = n)} />
    <button disabled={checked.size === 0} data-testid="add-selected"
      onclick={() => run(async () => api.addToPayment(id, [...checked], filter.others), false)}>
      {checked.size} Dienst(e) hinzufügen</button>
  </details>
{/if}
