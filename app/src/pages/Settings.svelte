<script lang="ts">
  // Settings shared by all devices (port of settings.html).
  import { onMount } from "svelte";
  import { api, apiError, type SettingsForm, type SettingsView } from "../lib/api";
  import { reportError } from "../lib/errors.svelte";
  import { addNote, clearNotes } from "../lib/notes.svelte";
  import { navigate } from "../lib/router.svelte";
  import Field from "../components/Field.svelte";
  import { chooseTheme, currentTheme, type Theme } from "../lib/theme";

  let theme = $state<Theme>(currentTheme());
  async function pickTheme(next: Theme): Promise<void> {
    try {
      await chooseTheme(next);
      theme = next;
    } catch (e) {
      reportError(e);
    }
  }

  let view = $state<SettingsView | null>(null);
  let form = $state<SettingsForm>({
    default_fee: "", limit_day: "", limit_year: "", activity: "", limit_scope: "payer",
    filename_month: "", filename_quarter: "", filename_twoday: "",
  });
  let errors = $state<Record<string, string>>({});

  async function load(): Promise<void> {
    try {
      const v = await api.getSettings();
      view = v;
      const pattern = (t: string) => v.file_names.find((f) => f.form_type === t)?.pattern ?? "";
      form = {
        default_fee: v.default_fee, limit_day: v.limit_day, limit_year: v.limit_year, activity: v.activity, limit_scope: v.limit_scope,
        filename_month: pattern("month"), filename_quarter: pattern("quarter"), filename_twoday: pattern("twoday"),
      };
    } catch (e) {
      reportError(e);
    }
  }
  onMount(load);

  async function submit(): Promise<void> {
    errors = {};
    try {
      const note = await api.saveSettings($state.snapshot(form));
      clearNotes();
      addNote(note.kind === "success" ? "success" : "info", note.text);
      await load();
    } catch (e) {
      const err = apiError(e);
      errors = err.fields;
      if (!Object.keys(err.fields).length) reportError(e);
    }
  }
  const key = (t: string) => `filename_${t}` as "filename_month" | "filename_quarter" | "filename_twoday";
</script>

<h2>Einstellungen</h2>
<p class="muted">Diese Einstellungen werden mit allen Geräten synchronisiert. Die persönlichen Daten für das Formular
  (Name, Sozialversicherungsnummer, IBAN …) liegen getrennt davon nur auf diesem Gerät:
  <button class="link" onclick={() => navigate("profile")}>Persönliche Daten bearbeiten</button>.</p>
<article data-testid="theme">
  <header><strong>Darstellung</strong> <small class="muted">– nur auf diesem Gerät</small></header>
  <fieldset class="theme-choice">
    {#each [["auto", "Automatisch (wie das System)"], ["light", "Hell"], ["dark", "Dunkel"]] as const as [value, label] (value)}
      <label><input type="radio" name="theme" {value} checked={theme === value} onchange={() => pickTheme(value)}
        data-testid={`theme-${value}`} /> {label}</label>
    {/each}
  </fieldset>
</article>
{#if view}
  {@const v = view}
  <form onsubmit={(e) => { e.preventDefault(); void submit(); }} data-testid="settings-form">
    <article>
      <header><strong>Beträge und Grenzen</strong></header>
      <div class="grid">
        <Field label="Standardbetrag pro Dienst (€)" name="default_fee" bind:value={form.default_fee} inputmode="decimal"
          hint={`Standard: ${v.defaults["default_fee"] ?? ""} – Orte und Zahler können eigene Beträge haben`} error={errors["default_fee"]} />
        <Field label="Tageslimit (€)" name="limit_day" bind:value={form.limit_day} inputmode="decimal"
          hint={`laut Formular: ${v.defaults["limit_day"] ?? ""}`} error={errors["limit_day"]} />
        <Field label="Jahresgrenze (€)" name="limit_year" bind:value={form.limit_year} inputmode="decimal"
          hint={`laut Formular: ${v.defaults["limit_year"] ?? ""}`} error={errors["limit_year"]} />
      </div>
      <fieldset>
        <legend>Tageslimit und Jahresgrenze gelten …</legend>
        <label><input type="radio" bind:group={form.limit_scope} value="payer" />
          <strong>pro Zahler</strong> – jede Pfarre bzw. Pfarrteilgemeinde wird getrennt gezählt (Standard)</label>
        <label><input type="radio" bind:group={form.limit_scope} value="total" data-testid="scope-total" />
          <strong>für alle Zahler zusammen</strong></label>
        <small class="muted">Bar bezahlte Dienste ohne Formular zählen in beiden Fällen nicht.</small>
      </fieldset>
    </article>
    <article>
      <header><strong>Anforderungsformular</strong></header>
      <label>Tätigkeit (Feld „ehrenamtliche Tätigkeit“)
        <input type="text" bind:value={form.activity} placeholder="leer lassen = Feld bleibt leer" data-testid="field-activity" />
        <small>Wird in jedes neue Formular eingetragen (dort noch änderbar).
          <button type="button" class="link" onclick={() => (form.activity = "Organist:in")}>„Organist:in“ einsetzen</button> ·
          <button type="button" class="link" onclick={() => (form.activity = "")}>leeren</button></small>
      </label>
      {#each v.file_names as f (f.form_type)}
        {@const field = key(f.form_type)}
        <label>{f.label}
          <input type="text" bind:value={form[field]} data-testid={`field-${field}`}
            aria-invalid={errors[field] ? "true" : undefined} />
          {#if errors[field]}<small class="error">{errors[field]}</small>
          {:else if f.example}<small>Beispiel: <code>{f.example}</code></small>{/if}
          <small class="muted">Platzhalter: {#each f.placeholders as [name, what], i (name)}{i ? ", " : ""}<code>{`{${name}}`}</code> {what}{/each}.
            Standard: <code>{f.default}</code> (leer lassen = Standard).</small>
        </label>
      {/each}
    </article>
    <button type="submit" data-testid="save-settings">Speichern</button>
  </form>
{/if}

<style>
  .theme-choice { display: flex; gap: 1.5rem; flex-wrap: wrap; margin-bottom: 0; }
</style>
