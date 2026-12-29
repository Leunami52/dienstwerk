<script lang="ts">
  // Record a (bulk) payment (port of payment_new.html).
  import { onMount } from "svelte";
  import { api, apiError, type NewPaymentContext, type PaymentForm } from "../lib/api";
  import { reportError } from "../lib/errors.svelte";
  import { addNote, addNotes } from "../lib/notes.svelte";
  import { navigate, takeServiceIds } from "../lib/router.svelte";
  import CandidateGroups from "../components/CandidateGroups.svelte";
  import DateInput from "../components/DateInput.svelte";
  import Field from "../components/Field.svelte";

  interface Props {
    /** Preselect the services of this request. */
    requestId: string | null;
    onchanged: () => void;
  }
  let { requestId, onchanged }: Props = $props();
  // services ticked in the services list: offer all unpaid ones, those ticked
  const preset = takeServiceIds();
  let includeOpen = $state(preset.length > 0);
  let payerId = $state("");
  let ctx = $state<NewPaymentContext | null>(null);
  let checked = $state<Set<string>>(new Set());
  let form = $state<PaymentForm>({ received_on: "", amount: "", method: "transfer", reference: "", note: "" });
  let errors = $state<Record<string, string>>({});

  async function load(first = false): Promise<void> {
    ctx = await api.paymentCandidates(includeOpen, payerId);
    if (first) {
      form.received_on = ctx.received_on;
      form.method = ctx.method;
      // a request still on draft is only offered together with the services not requested yet
      if (requestId && !includeOpen && !ctx.groups.some((g) => g.key === `req:${requestId}`)) {
        includeOpen = true;
        ctx = await api.paymentCandidates(true, payerId);
      }
      const group = ctx.groups.find((g) => g.key === `req:${requestId}`);
      if (group) checked = new Set(group.rows.map((r) => r.id));
      if (preset.length > 0) {
        const offered = new Set(ctx.groups.flatMap((g) => g.rows.map((r) => r.id)));
        checked = new Set(preset.filter((id) => offered.has(id)));
        const missing = preset.length - checked.size;
        if (missing > 0) addNote("warning", `${missing} der ausgewählten Dienste ${missing === 1 ? "ist" : "sind"} bereits bezahlt oder kostenlos und fehl${missing === 1 ? "t" : "en"} hier.`);
      }
    }
  }
  onMount(() => { load(true).catch(reportError); });

  async function save(): Promise<void> {
    errors = {};
    try {
      const notes = await api.createPayment([...checked], $state.snapshot(form));
      navigate("payments");
      addNotes(notes);
      onchanged();
    } catch (e) {
      const err = apiError(e);
      errors = err.fields;
      if (Object.keys(err.fields).length === 0) addNote("error", err.message);
    }
  }
</script>

<p><button class="link" onclick={() => navigate("payments")}>← Zahlungen</button></p>
<h2>Zahlung erfassen</h2>
{#if ctx}
  <div class="filters">
    <select bind:value={payerId} aria-label="Zahler" onchange={() => load()}>
      <option value="">Alle Zahler</option>
      {#each ctx.payers as p (p.id)}<option value={p.id}>{p.label}</option>{/each}
    </select>
    <label class="inline-check"><input type="checkbox" bind:checked={includeOpen} onchange={() => load()} data-testid="include-open" />
      auch noch nicht angeforderte Dienste</label>
  </div>
  <p class="muted">Welche Dienste wurden bezahlt? Angeforderte Dienste und bar bezahlte ohne Formular stehen hier.</p>
  {#if errors["services"]}<div class="banner banner-error" data-testid="error-services">{errors["services"]}</div>{/if}
  <CandidateGroups groups={ctx.groups} {checked} onchange={(n) => (checked = n)} />
  <form onsubmit={(e) => { e.preventDefault(); void save(); }}>
    <div class="grid">
      <label>Erhalten am
        <DateInput name="received_on" bind:value={form.received_on} invalid={!!errors["received_on"]} />
        {#if errors["received_on"]}<small class="error">{errors["received_on"]}</small>{/if}
      </label>
      <Field label="Betrag (€)" name="amount" bind:value={form.amount} inputmode="decimal" error={errors["amount"]}
        hint="leer = Summe der gewählten Dienste" />
      <label>Art
        <select bind:value={form.method} data-testid="field-method">
          <option value="transfer">Überweisung</option>
          <option value="cash">bar</option>
        </select>
      </label>
    </div>
    <div class="grid">
      <Field label="Referenz" name="reference" bind:value={form.reference} hint="z. B. Buchungstext" />
      <Field label="Notiz" name="note" bind:value={form.note} />
    </div>
    <button type="submit" data-testid="save-payment">Zahlung speichern ({checked.size} Dienst{checked.size === 1 ? "" : "e"})</button>
  </form>
{/if}
