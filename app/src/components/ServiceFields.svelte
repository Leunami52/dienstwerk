<script lang="ts">
  // The fields of the entry and edit form (port of the 1.x quick entry): choosing a venue pre-fills fee, time,
  // payer and settlement unless they were changed by hand; warnings appear while typing.
  import { api, type Choice, type ServiceFormDto, type VenueOption } from "../lib/api";
  import { normTime } from "../lib/input";
  import DateInput from "./DateInput.svelte";

  interface Props {
    form: ServiceFormDto;
    venues: VenueOption[];
    payers: Choice[];
    errors: Record<string, string>;
    serviceId?: string | null;
    /** Editing: the number can be changed. */
    editing?: boolean;
  }
  let { form = $bindable(), venues, payers, errors, serviceId = null, editing = false }: Props = $props();

  const touched = new Set<string>();
  let warnings = $state<string[]>([]);
  let timer: ReturnType<typeof setTimeout> | undefined;

  function check(): void {
    clearTimeout(timer);
    timer = setTimeout(() => {
      api.checkService($state.snapshot(form), serviceId).then((w) => (warnings = w), () => undefined);
    }, 200);
  }

  function venueChanged(): void {
    const v = venues.find((x) => x.id === form.venue_id);
    if (v) {
      if (!touched.has("fee")) form.fee = v.fee;
      if (!touched.has("start_time")) form.start_time = v.time;
      if (!touched.has("payer_id")) form.payer_id = v.payer_id;
      if (!touched.has("settlement")) form.settlement = v.settlement;
    }
    check();
  }

  function touch(name: string): void {
    touched.add(name);
    check();
  }
</script>

<div class="grid entry-grid">
  <label>Datum
    <DateInput name="date" bind:value={form.date} invalid={!!errors["date"]} onchange={check} />
    {#if errors["date"]}<small class="error" data-testid="error-date">{errors["date"]}</small>{/if}
  </label>
  <label>Beginn
    <input type="text" name="start_time" bind:value={form.start_time} inputmode="numeric" placeholder="HH:MM"
      autocomplete="off" data-testid="field-start_time" aria-invalid={errors["start_time"] ? "true" : undefined}
      oninput={() => touched.add("start_time")}
      onchange={() => { form.start_time = normTime(form.start_time); touch("start_time"); }} />
    {#if errors["start_time"]}<small class="error">{errors["start_time"]}</small>{/if}
  </label>
  <label>Ort
    <select name="venue_id" bind:value={form.venue_id} onchange={venueChanged} data-testid="field-venue_id"
      aria-invalid={errors["venue_id"] ? "true" : undefined}>
      {#each venues as v (v.id)}
        <option value={v.id}>{v.name}{v.active ? "" : " (inaktiv)"}</option>
      {/each}
    </select>
    {#if errors["venue_id"]}<small class="error">{errors["venue_id"]}</small>{/if}
  </label>
  <label>Betrag (€)
    <input type="text" name="fee" bind:value={form.fee} inputmode="decimal" placeholder="20,00" data-testid="field-fee"
      aria-invalid={errors["fee"] ? "true" : undefined} oninput={() => touched.add("fee")} onchange={() => touch("fee")} />
    {#if errors["fee"]}<small class="error" data-testid="error-fee">{errors["fee"]}</small>{/if}
  </label>
</div>
<div class="grid note-grid">
  <label>Notiz
    <input type="text" name="note" bind:value={form.note} placeholder="z. B. Osternacht, Hochzeit, Begräbnis …"
      data-testid="field-note" onchange={check} />
  </label>
  <label>Abrechnung
    <select name="settlement" bind:value={form.settlement} data-testid="field-settlement" onchange={() => touch("settlement")}>
      <option value="form">über Formular (Freiwilligenpauschale)</option>
      <option value="cash">bar, ohne Formular – kein Limit</option>
    </select>
  </label>
</div>
<details class="advanced" open={!!errors["payer_id"] || editing}>
  <summary>Zahler (Standard: laut Ort)</summary>
  <select name="payer_id" bind:value={form.payer_id} data-testid="field-payer_id" onchange={() => touch("payer_id")}>
    {#each payers as p (p.id)}<option value={p.id}>{p.label}</option>{/each}
  </select>
  {#if errors["payer_id"]}<small class="error">{errors["payer_id"]}</small>{/if}
</details>
{#if editing}
  <label>
    <input type="checkbox" bind:checked={form.change_number} data-testid="change-number" />
    Nummer ändern
  </label>
  {#if form.change_number}
    <label>Neue Nummer
      <input type="text" inputmode="numeric" bind:value={form.number} data-testid="field-number"
        aria-invalid={errors["number"] ? "true" : undefined} />
      {#if errors["number"]}<small class="error" data-testid="error-number">{errors["number"]}</small>{/if}
    </label>
  {/if}
{/if}
{#if warnings.length > 0}
  <ul class="live-warnings" data-testid="live-warnings">
    {#each warnings as w (w)}<li>{w}</li>{/each}
  </ul>
{/if}
