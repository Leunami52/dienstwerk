<script lang="ts">
  // New or edited payer (port of payer_edit.html and the new-payer form of catalog.html).
  import { onMount } from "svelte";
  import { api, apiError, type PayerFormDto, type PayerItem } from "../lib/api";
  import { reportError } from "../lib/errors.svelte";
  import { addNote, addNotes } from "../lib/notes.svelte";
  import { navigate } from "../lib/router.svelte";
  import EmailLinks from "../components/EmailLinks.svelte";
  import Field from "../components/Field.svelte";

  interface Props {
    id: string;
  }
  let { id }: Props = $props();
  const isNew = $derived(id === "new");

  let form = $state<PayerFormDto>({
    short_name: "", name: "", parent_id: "", default_fee: "", note: "", active: true,
    contact_person: "", email: "", phone: "", address: "",
  });
  let others = $state<PayerItem[]>([]);
  let errors = $state<Record<string, string>>({});
  let loaded = $state(false);

  onMount(async () => {
    try {
      const c = await api.getCatalog();
      others = c.payers.filter((p) => p.id !== id);
      const p = c.payers.find((x) => x.id === id);
      if (p) {
        form = {
          short_name: p.short_name, name: p.name, parent_id: p.parent_id, default_fee: p.fee, note: p.note, active: p.active,
          contact_person: p.contact_person, email: p.email, phone: p.phone, address: p.address,
        };
      }
      loaded = true;
    } catch (e) {
      reportError(e);
    }
  });

  async function save(): Promise<void> {
    errors = {};
    try {
      const note = await api.savePayer($state.snapshot(form), isNew ? null : id);
      navigate("catalog");
      addNotes([note]);
    } catch (e) {
      const err = apiError(e);
      errors = err.fields;
      if (Object.keys(err.fields).length === 0) addNote("error", err.message);
    }
  }

  async function remove(): Promise<void> {
    try {
      const note = await api.deletePayer(id);
      navigate("catalog");
      addNotes([note]);
    } catch (e) {
      addNote("error", apiError(e).message);
    }
  }
</script>

<p><button class="link" onclick={() => navigate("catalog")}>← Orte &amp; Zahler</button></p>
<h2>{isNew ? "Neuer Zahler" : `Zahler „${form.short_name}“`}</h2>
{#if loaded}
  <form onsubmit={(e) => { e.preventDefault(); void save(); }}>
    <div class="grid">
      <Field label="Kurzname" name="short_name" bind:value={form.short_name} error={errors["short_name"]}
        hint="erscheint in Dateinamen, z. B. „Eidenberg“" />
      <Field label="Name" name="name" bind:value={form.name} hint="z. B. „Pfarrteilgemeinde Eidenberg“" />
    </div>
    <label>Gehört zur Pfarre
      <select bind:value={form.parent_id} data-testid="field-parent_id" aria-invalid={errors["parent_id"] ? "true" : undefined}>
        <option value="">– keine –</option>
        {#each others as p (p.id)}<option value={p.id}>{p.short_name}</option>{/each}
      </select>
      {#if errors["parent_id"]}<small class="error" data-testid="error-parent_id">{errors["parent_id"]}</small>{/if}
    </label>
    <Field label="Betrag (€)" name="default_fee" bind:value={form.default_fee} inputmode="decimal" error={errors["default_fee"]}
      hint="Vorgabe für Orte dieses Zahlers ohne eigenen Betrag" />
    <fieldset class="contact" data-testid="contact">
      <legend>Kontakt <small class="muted">– wohin Anforderungen gehen</small></legend>
      <div class="grid">
        <Field label="Ansprechperson" name="contact_person" bind:value={form.contact_person} hint="z. B. Pfarrsekretärin" />
        <Field label="Telefon" name="phone" bind:value={form.phone} />
      </div>
      <Field label="E-Mail" name="email" bind:value={form.email} error={errors["email"]}
        hint="mehrere Adressen mit Komma trennen" />
      {#if form.email && !errors["email"]}<p class="email-links"><EmailLinks addresses={form.email} /></p>{/if}
      <label>Anschrift
        <textarea bind:value={form.address} rows="3" data-testid="field-address"></textarea>
      </label>
    </fieldset>
    <Field label="Notiz" name="note" bind:value={form.note} hint="z. B. Öffnungszeiten der Pfarrkanzlei" />
    {#if !isNew}
      <label><input type="checkbox" bind:checked={form.active} /> aktiv</label>
    {/if}
    <div class="actions">
      <button type="submit" data-testid="save-payer">Speichern</button>
      <button type="button" class="secondary outline" onclick={() => navigate("catalog")}>Abbrechen</button>
      {#if !isNew}
        <button type="button" class="outline contrast" onclick={remove} data-testid="delete-payer">Löschen</button>
      {/if}
    </div>
  </form>
{/if}

<style>
  .contact { margin-bottom: var(--pico-spacing); }
  .email-links { margin-top: -.5rem; }
</style>
