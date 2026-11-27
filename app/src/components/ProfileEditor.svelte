<script lang="ts">
  // Personal data for the request form (port of profile.html), used by the wizard and the settings.
  import { onMount } from "svelte";
  import { api, apiError, type ProfileForm, type ProfileSaved } from "../lib/api";
  import Field from "./Field.svelte";

  interface Props {
    /** Called after saving (with warnings, e.g. an implausible social security number). */
    onsaved: (saved: ProfileSaved) => void;
    /** Extra buttons next to "Speichern". */
    children?: import("svelte").Snippet;
  }
  let { onsaved, children }: Props = $props();
  let profile = $state<ProfileForm>({
    surname: "", given_name: "", svnr: "", birth_date: "", address: "", iban: "", bic: "", payment_method: "transfer", signature_name: "",
  });
  let errors = $state<Record<string, string>>({});
  let warnings = $state<string[]>([]);

  onMount(async () => {
    try {
      profile = await api.getProfile();
    } catch {
      // an unreadable profile file: start empty
    }
  });

  async function save(): Promise<void> {
    errors = {};
    try {
      const saved = await api.saveProfile($state.snapshot(profile));
      profile = saved.profile;
      warnings = saved.warnings;
      onsaved(saved);
    } catch (e) {
      errors = apiError(e).fields;
    }
  }
</script>

<form onsubmit={(e) => { e.preventDefault(); void save(); }} autocomplete="off" data-testid="profile-form">
  <div class="grid">
    <Field label="Familienname" name="surname" bind:value={profile.surname} error={errors["surname"]} />
    <Field label="Vorname" name="given_name" bind:value={profile.given_name} error={errors["given_name"]} />
  </div>
  <div class="grid">
    <Field label="Sozialversicherungsnummer" name="svnr" bind:value={profile.svnr} hint="10 Ziffern" inputmode="numeric" error={errors["svnr"]} />
    <Field label="Geburtsdatum" name="birth_date" bind:value={profile.birth_date} hint="TT.MM.JJJJ" error={errors["birth_date"]} />
  </div>
  <Field label="Wohnanschrift" name="address" bind:value={profile.address} hint="z. B. Straße 1, 4000 Ort" error={errors["address"]} />
  <label>Bevorzugte Zahlungsart
    <select bind:value={profile.payment_method} name="payment_method">
      <option value="transfer">Überweisung</option>
      <option value="cash">bar</option>
    </select>
  </label>
  <div class="grid">
    <Field label="IBAN" name="iban" bind:value={profile.iban} hint="wird auf Gültigkeit geprüft" error={errors["iban"]} />
    <Field label="BIC" name="bic" bind:value={profile.bic} hint="innerhalb des EWR nicht nötig" error={errors["bic"]} />
  </div>
  <Field label="Name für das Unterschriftsfeld" name="signature_name" bind:value={profile.signature_name}
    hint="leer = „Vorname Familienname“" />
  {#each warnings as w (w)}<div class="banner banner-warning" role="status">{w}</div>{/each}
  <div class="actions">
    {@render children?.()}
    <button type="submit" data-testid="save-profile">Speichern</button>
  </div>
</form>
