<script lang="ts">
  // New or edited venue (port of venue_edit.html and the new-venue form of catalog.html).
  import { onMount } from "svelte";
  import { api, apiError, type PayerItem, type VenueFormDto } from "../lib/api";
  import { reportError } from "../lib/errors.svelte";
  import { addNote, addNotes } from "../lib/notes.svelte";
  import { navigate } from "../lib/router.svelte";
  import Field from "../components/Field.svelte";

  interface Props {
    id: string;
    onchanged: () => void;
  }
  let { id, onchanged }: Props = $props();
  const NEW_PAYER = "__neu__";
  const isNew = $derived(id === "new");

  let form = $state<VenueFormDto>({
    name: "", full_name: "", municipality: "", default_payer_id: NEW_PAYER, new_payer_short: "", new_payer_name: "",
    default_fee: "", default_time: "", default_settlement: "form", note: "", active: true, apply_to_open: false,
  });
  let originalPayer = $state("");
  let uses = $state(0);
  let payers = $state<PayerItem[]>([]);
  let errors = $state<Record<string, string>>({});
  let loaded = $state(false);

  onMount(async () => {
    try {
      const c = await api.getCatalog();
      payers = c.payers;
      const v = c.venues.find((x) => x.id === id);
      if (v) {
        form = { ...form, name: v.name, full_name: v.full_name, municipality: v.municipality, default_payer_id: v.payer_id,
          default_fee: v.fee, default_time: v.time, default_settlement: v.settlement, note: v.note, active: v.active };
        originalPayer = v.payer_id;
        uses = v.uses;
      }
      loaded = true;
    } catch (e) {
      reportError(e);
    }
  });

  async function save(): Promise<void> {
    errors = {};
    try {
      const notes = await api.saveVenue($state.snapshot(form), isNew ? null : id);
      navigate("catalog");
      addNotes(notes);
      onchanged();
    } catch (e) {
      const err = apiError(e);
      errors = err.fields;
      if (Object.keys(err.fields).length === 0) addNote("error", err.message);
    }
  }

  async function remove(): Promise<void> {
    try {
      const note = await api.deleteVenue(id);
      navigate("catalog");
      addNotes([note]);
    } catch (e) {
      addNote("error", apiError(e).message);
    }
  }
</script>

<p><button class="link" onclick={() => navigate("catalog")}>← Orte &amp; Zahler</button></p>
<h2>{isNew ? "Neuer Ort" : `Ort „${form.name}“`}</h2>
{#if loaded}
  <form onsubmit={(e) => { e.preventDefault(); void save(); }}>
    <div class="grid">
      <Field label="Name (kurz)" name="name" bind:value={form.name} error={errors["name"]} hint="z. B. „Eidenberg“" />
      <Field label="Bezeichnung" name="full_name" bind:value={form.full_name} hint="z. B. „Pfarrkirche Eidenberg“" />
      <Field label="Gemeinde" name="municipality" bind:value={form.municipality} />
    </div>
    <label>Zahler
      <select bind:value={form.default_payer_id} data-testid="field-default_payer_id"
        aria-invalid={errors["default_payer_id"] ? "true" : undefined}>
        {#each payers as p (p.id)}<option value={p.id}>{p.short_name}</option>{/each}
        <option value={NEW_PAYER}>+ neuer Zahler …</option>
      </select>
      {#if errors["default_payer_id"]}<small class="error">{errors["default_payer_id"]}</small>{/if}
    </label>
    {#if form.default_payer_id === NEW_PAYER}
      <div class="grid">
        <Field label="Kurzname des neuen Zahlers" name="new_payer_short" bind:value={form.new_payer_short}
          error={errors["new_payer_short"]} hint="leer = Name des Orts; erscheint in Dateinamen" />
        <Field label="Name des neuen Zahlers" name="new_payer_name" bind:value={form.new_payer_name}
          hint="z. B. „Pfarrteilgemeinde Eidenberg“" />
      </div>
    {/if}
    {#if !isNew && form.default_payer_id !== originalPayer && uses > 0}
      <label>
        <input type="checkbox" bind:checked={form.apply_to_open} data-testid="apply-to-open" />
        Auch die offenen Dienste dieses Orts dem neuen Zahler zuordnen (angeforderte und bezahlte behalten ihren Zahler)
      </label>
    {/if}
    <div class="grid">
      <Field label="Betrag (€)" name="default_fee" bind:value={form.default_fee} inputmode="decimal"
        error={errors["default_fee"]} hint="leer = Vorgabe des Zahlers bzw. allgemein" />
      <Field label="Übliche Beginnzeit" name="default_time" bind:value={form.default_time} error={errors["default_time"]}
        hint="leer = Zeit des letzten Dienstes" />
      <label>Abrechnung
        <select bind:value={form.default_settlement}>
          <option value="form">über Formular</option>
          <option value="cash">bar, ohne Formular</option>
        </select>
      </label>
    </div>
    <Field label="Notiz" name="note" bind:value={form.note} />
    {#if !isNew}
      <label><input type="checkbox" bind:checked={form.active} /> aktiv (wird bei der Erfassung angeboten)</label>
    {/if}
    <div class="actions">
      <button type="submit" data-testid="save-venue">Speichern</button>
      <button type="button" class="secondary outline" onclick={() => navigate("catalog")}>Abbrechen</button>
      {#if !isNew}
        <button type="button" class="outline contrast" onclick={remove} data-testid="delete-venue">Löschen</button>
      {/if}
    </div>
  </form>
{/if}
