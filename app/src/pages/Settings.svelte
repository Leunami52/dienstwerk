<script lang="ts">
  // Settings shared by all devices (port of settings.html).
  import { onMount } from "svelte";
  import { api, apiError, type SettingsForm, type SettingsView } from "../lib/api";
  import { reportError } from "../lib/errors.svelte";
  import { addNote, clearNotes } from "../lib/notes.svelte";
  import { navigate } from "../lib/router.svelte";
  import Field from "../components/Field.svelte";
  import FormTemplates from "../components/FormTemplates.svelte";
  import { fill } from "../lib/placeholders";
  import { chooseTheme, currentTheme, type Theme } from "../lib/theme";
  import { newerRelease } from "../lib/update";

  let theme = $state<Theme>(currentTheme());
  async function pickTheme(next: Theme): Promise<void> {
    try {
      await chooseTheme(next);
      theme = next;
    } catch (e) {
      reportError(e);
    }
  }

  // optional notice of a new version (this device only, off by default)
  let updateCheck = $state(false);
  let updateFound = $state<string | null>(null);
  void api.getUpdateCheck().then((on) => (updateCheck = on), () => undefined);
  async function setUpdateCheck(on: boolean): Promise<void> {
    try {
      updateCheck = await api.setUpdateCheck(on);
    } catch (e) {
      reportError(e);
    }
  }
  async function checkNow(): Promise<void> {
    try {
      const info = await newerRelease((await api.appInfo()).version);
      updateFound = info ? `Dienstwerk ${info.version} ist erschienen.` : "Diese Version ist aktuell.";
    } catch (e) {
      updateFound = `Keine Verbindung zu GitHub (${e instanceof Error ? e.message : String(e)}).`;
    }
  }

  let view = $state<SettingsView | null>(null);
  let form = $state<SettingsForm>({
    default_fee: "", limit_day: "", limit_year: "", activity: "", limit_scope: "payer",
    filename_month: "", filename_quarter: "", filename_twoday: "",
    mail_subjects: [], mail_subject: "", mail_body: "",
  });
  let newSubject = $state("");
  let errors = $state<Record<string, string>>({});

  async function load(): Promise<void> {
    try {
      const v = await api.getSettings();
      view = v;
      const pattern = (t: string) => v.file_names.find((f) => f.form_type === t)?.pattern ?? "";
      form = {
        default_fee: v.default_fee, limit_day: v.limit_day, limit_year: v.limit_year, activity: v.activity, limit_scope: v.limit_scope,
        filename_month: pattern("month"), filename_quarter: pattern("quarter"), filename_twoday: pattern("twoday"),
        mail_subjects: v.mail.subjects.map((p) => p.pattern), mail_subject: v.mail.subject, mail_body: v.mail.body,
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
  function addSubject(): void {
    const pattern = newSubject.trim();
    if (pattern && !form.mail_subjects.includes(pattern)) form.mail_subjects = [...form.mail_subjects, pattern];
    newSubject = "";
  }
  function removeSubject(pattern: string): void {
    form.mail_subjects = form.mail_subjects.filter((p) => p !== pattern);
    if (form.mail_subject === pattern) form.mail_subject = form.mail_subjects[0] ?? "";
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
<article data-testid="update-check">
  <header><strong>Neue Versionen</strong> <small class="muted">– nur auf diesem Gerät</small></header>
  <label><input type="checkbox" role="switch" checked={updateCheck} onchange={(e) => setUpdateCheck(e.currentTarget.checked)}
    data-testid="update-check-toggle" /> Beim Start nachsehen, ob es eine neue Version gibt</label>
  <small class="muted">Fragt dazu GitHub nach der neuesten Version – ohne Angaben über dich oder deine Daten. Ausgeschaltet
    nimmt Dienstwerk keine Verbindung ins Internet auf.</small>
  <p><button class="outline secondary" onclick={checkNow} data-testid="update-check-now">Jetzt nachsehen</button>
    {#if updateFound}<span data-testid="update-result">{updateFound}</span>{/if}</p>
</article>
<FormTemplates />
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
    <article data-testid="mail-settings">
      <header><strong>E-Mail an Zahler</strong></header>
      <p class="muted"><small>Bei einer Anforderung öffnet <em>E-Mail an Zahler</em> eine Nachricht mit Empfänger, Betreff
        und Text – alles noch änderbar, bevor das E-Mail-Programm übernimmt.</small></p>
      <fieldset>
        <legend>Betreff-Vorlagen <small class="muted">(die gewählte ist der Vorschlag)</small></legend>
        {#each form.mail_subjects as pattern, i (pattern)}
          <div class="subject-row" data-testid="subject-preset" data-pattern={pattern}>
            <label>
              <input type="radio" name="mail_subject" value={pattern} bind:group={form.mail_subject} />
              <code>{pattern}</code>
              <small class="muted">→ {fill(pattern, v.mail.sample)}</small>
            </label>
            {#if form.mail_subjects.length > 1}
              <button type="button" class="link" onclick={() => removeSubject(pattern)}>entfernen</button>
            {/if}
            {#if errors[`mail_subjects.${i}`]}<small class="error">{errors[`mail_subjects.${i}`]}</small>{/if}
          </div>
        {/each}
        {#if errors["mail_subjects"]}<small class="error">{errors["mail_subjects"]}</small>{/if}
        <div role="group">
          <input bind:value={newSubject} placeholder="eigene Vorlage, z. B. {'{'}payer_short{'}'} – {'{'}period{'}'}"
            aria-label="Eigene Betreff-Vorlage" data-testid="new-subject"
            onkeydown={(e) => { if (e.key === "Enter") { e.preventDefault(); addSubject(); } }} />
          <button type="button" class="secondary" onclick={addSubject} disabled={!newSubject.trim()} data-testid="add-subject">Hinzufügen</button>
        </div>
        {#if newSubject.trim()}<small class="muted">Beispiel: {fill(newSubject, v.mail.sample)}</small>{/if}
        <small><button type="button" class="link" onclick={() => { form.mail_subjects = [...v.mail.default_subjects]; form.mail_subject = v.mail.default_subjects[0] ?? ""; }}>
          Mitgelieferte Vorlagen wiederherstellen</button></small>
      </fieldset>
      <label>Text
        <textarea bind:value={form.mail_body} rows="6" data-testid="field-mail_body"
          aria-invalid={errors["mail_body"] ? "true" : undefined}></textarea>
        {#if errors["mail_body"]}<small class="error">{errors["mail_body"]}</small>{/if}
        <small><button type="button" class="link" onclick={() => (form.mail_body = v.mail.default_body)}>Mitgelieferten Text wiederherstellen</button></small>
      </label>
      <details>
        <summary>Beispiel des Texts</summary>
        <pre class="mail-example">{fill(form.mail_body, v.mail.sample)}</pre>
      </details>
      <small class="muted">Platzhalter: {#each v.mail.placeholders as [name, what], i (name)}{i ? ", " : ""}<code>{`{${name}}`}</code> {what}{/each}.</small>
    </article>
    <button type="submit" data-testid="save-settings">Speichern</button>
  </form>
{/if}

<style>
  .subject-row { display: flex; flex-wrap: wrap; align-items: baseline; gap: .2rem 1rem; }
  .subject-row label { flex: 1; margin-bottom: .4rem; }
  .subject-row code { margin-right: .4rem; }
  .mail-example { white-space: pre-wrap; padding: .8rem; }
  .theme-choice { display: flex; gap: 1.5rem; flex-wrap: wrap; margin-bottom: 0; }
</style>
