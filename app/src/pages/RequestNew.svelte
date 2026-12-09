<script lang="ts">
  // New requests (port of requests_new.html and requests_preview.html): select services → preview → generate
  // the forms (or record a request filled out by hand).
  import { onMount } from "svelte";
  import Ahead from "../components/Ahead.svelte";
  import MailDialog from "../components/MailDialog.svelte";
  import Count from "../components/Count.svelte";
  import { runningCounts, serviceKey } from "../lib/counts";
  import {
    api, apiError, type CreatedForm, type FormOptionsDto, type NewRequests, type Preview, type Selection, type SelectionQuery,
  } from "../lib/api";
  import { reportError } from "../lib/errors.svelte";
  import { openFile, showInFolder } from "../lib/files";
  import { addNote, addNotes, clearNotes } from "../lib/notes.svelte";
  import { navigate, takeServiceIds } from "../lib/router.svelte";
  import DateInput from "../components/DateInput.svelte";

  interface Props {
    /** A quarter to preselect: `2026-Q1` (quarter reminder) or `2026-Q4:advance` (overview, before it is over). */
    quarter: string | null;
    onchanged: () => void;
  }
  let { quarter, onchanged }: Props = $props();

  const MODES = [["auto", "automatisch"], ["month", "Monatsformular"], ["quarter", "Quartalsformular"], ["twoday", "2-Tage-Formular"]] as const;
  // svelte-ignore state_referenced_locally
  const [quarterKey = "", option] = (quarter ?? "").split(":");
  let query = $state<SelectionQuery>({
    emergency: false, advance: option === "advance", payer_id: "", year: "", quarter: quarterKey, mode: "auto",
    service_ids: takeServiceIds(),
  });
  let sel = $state<Selection | null>(null);
  // request ids of the mail being written (one payer)
  let mailing = $state<string[] | null>(null);
  let checked = $state<Set<string>>(new Set());
  let options = $state<FormOptionsDto>({ activity: "", sign_date: "", payment_method: "transfer" });
  let optionErrors = $state<Record<string, string>>({});
  let step = $state<"select" | "preview" | "done">("select");
  let preview = $state<Preview | null>(null);
  let created = $state<CreatedForm[]>([]);
  let busy = $state(false);

  async function load(): Promise<void> {
    sel = await api.requestSelection($state.snapshot(query));
    options = { ...sel.options };
    checked = new Set(sel.groups.filter((g) => g.preselect || query.service_ids.length > 0).flatMap((g) => g.rows.map((r) => r.id)));
  }
  onMount(() => { load().catch(reportError); });

  function toggle(id: string): void {
    const next = new Set(checked);
    if (next.has(id)) next.delete(id);
    else next.add(id);
    checked = next;
  }

  function toggleGroup(ids: string[], on: boolean): void {
    const next = new Set(checked);
    for (const id of ids) {
      if (on) next.add(id);
      else next.delete(id);
    }
    checked = next;
  }

  function request(): NewRequests {
    return { service_ids: [...checked], emergency: query.emergency, advance: query.advance, mode: query.mode, options: $state.snapshot(options) };
  }

  async function showPreview(): Promise<void> {
    busy = true;
    optionErrors = {};
    try {
      preview = await api.requestPreview(request());
      step = "preview";
      clearNotes();
    } catch (e) {
      const err = apiError(e);
      optionErrors = err.fields;
      if (Object.keys(err.fields).length === 0) addNote("error", err.message);
    } finally {
      busy = false;
    }
  }

  async function fix(date: string, payerId: string | null, action: string): Promise<void> {
    try {
      addNotes([await api.resolveDayLimit(date, payerId, action)]);
      preview = await api.requestPreview(request());
      onchanged();
    } catch (e) {
      addNote("error", apiError(e).message);
    }
  }

  async function generate(): Promise<void> {
    busy = true;
    try {
      created = await api.generateRequests(request());
      step = "done";
      clearNotes();
      addNote("info", "Nach dem Abgeben bitte jede Anforderung als „eingereicht“ markieren – erst dann gelten die Dienste als angefordert.");
      onchanged();
    } catch (e) {
      addNote("error", apiError(e).message);
    } finally {
      busy = false;
    }
  }

  async function manual(): Promise<void> {
    try {
      const note = await api.markManual(request());
      navigate("requests");
      addNotes([note]);
      onchanged();
    } catch (e) {
      addNote("error", apiError(e).message);
    }
  }
  const blockedCounts = $derived(sel ? runningCounts(sel.blocked.map((b) => b.row), serviceKey) : []);
</script>

<p><button class="link" onclick={() => navigate("requests")}>← Anforderungen</button></p>
<h2>Neue Anforderung</h2>

{#if step === "select" && sel}
  <p class="muted">Hier erscheinen nur Dienste, die über das Formular abgerechnet werden. Bar bezahlte Dienste ohne
    Formular erfasst du direkt unter „Zahlungen“.</p>
  {#if sel.missing.length > 0}
    <div class="banner banner-warning" data-testid="profile-missing">Für das Formular fehlen noch persönliche Daten:
      {sel.missing.join(", ")}. Unter „Einstellungen“ eintragen (werden nur auf diesem Gerät gespeichert).</div>
  {/if}
  {#if query.service_ids.length > 0}
    <div class="banner banner-info" data-testid="chosen-services">Ausgewählt in der Dienstliste: {query.service_ids.length}
      Dienst{query.service_ids.length === 1 ? "" : "e"}.
      <button class="link" onclick={() => { query.service_ids = []; void load(); }}>Alle offenen Dienste anzeigen</button></div>
  {/if}
  {#if sel.excluded.length > 0}
    <article class="select-group blocked-group" data-testid="excluded">
      <header><strong>Kommt auf kein Formular</strong> <span class="muted">{sel.excluded.length} Dienst{sel.excluded.length === 1 ? "" : "e"}</span></header>
      <table><tbody>
        {#each sel.excluded as b (b.row.id)}
          <tr><td class="num">{b.row.number}</td><td class="nowrap">{b.row.date_label}</td><td>{b.row.venue}</td>
            <td class="num">{b.row.fee}</td><td class="muted">{b.reason}</td></tr>
        {/each}
      </tbody></table>
    </article>
  {/if}
  {#if sel.quarter_label}
    <div class="banner banner-info">Vorausgewählt: alle noch nicht angeforderten Dienste aus {sel.quarter_label}.
      <button class="link" onclick={() => { query.quarter = ""; void load(); }}>Alle Quartale anzeigen</button></div>
  {/if}
  <div class="filters">
    <select bind:value={query.payer_id} aria-label="Zahler" onchange={load}>
      <option value="">Alle Zahler</option>
      {#each sel.payers as p (p.id)}<option value={p.id}>{p.label}</option>{/each}
    </select>
    <select bind:value={query.year} aria-label="Jahr" onchange={load}>
      <option value="">Alle Jahre</option>
      {#each sel.years as y (y)}<option value={y}>{y}</option>{/each}
    </select>
    <select bind:value={query.mode} aria-label="Formular" onchange={load} data-testid="form-mode">
      {#each MODES as [key, label] (key)}<option value={key}>Formular: {label}</option>{/each}
    </select>
    <label class="inline-check"><input type="checkbox" bind:checked={query.emergency} onchange={load} />
      Notfall: auch bereits angeforderte Dienste anzeigen</label>
    <label class="inline-check"><input type="checkbox" bind:checked={query.advance} onchange={load} data-testid="advance" />
      Im Voraus: auch Zeiträume, die noch nicht vorbei sind</label>
  </div>

  {#each sel.groups as g (g.payer + g.label + g.form_type)}
    {@const ids = g.rows.map((r) => r.id)}
    {@const groupCounts = runningCounts(g.rows, serviceKey)}
    <article class="select-group" data-testid="select-group">
      <header>
        <label><input type="checkbox" checked={ids.every((i) => checked.has(i))}
          onchange={(e) => toggleGroup(ids, e.currentTarget.checked)} />
          <strong>{g.payer}</strong> – {g.label} <span class={`badge ${g.form_type === "quarter" ? "st-requested" : g.form_type === "twoday" ? "st-draft" : ""}`}>{g.form_label}</span>
          {#if g.available_on}<Ahead title={`Regulär erst ab ${g.available_on}`} />{/if}</label>
        <span class="muted">{g.rows.length} Dienst{g.rows.length === 1 ? "" : "e"}</span>
      </header>
      {#each g.warnings as w (w)}<p class="banner banner-warning">Notfall – {w}</p>{/each}
      <table>
        <tbody>
          {#each g.rows as r, i (r.id)}
            <tr class:ahead={r.ahead} class:today={r.today} class:was-ahead={r.today && r.entered_ahead}>
              <td><input type="checkbox" checked={checked.has(r.id)} onchange={() => toggle(r.id)} aria-label={`Nr. ${r.number}`} /></td>
              <td class="num"><Count count={groupCounts[i] ?? 0} number={r.number} /></td><td class="nowrap">{r.date_label}</td><td>{r.start_time}</td><td>{r.venue}</td>
              <td>{r.note}</td><td class="num">{r.fee}</td>
              <td>{#if r.status !== "open"}<span class={`badge st-${r.status}`}>{r.status_label}</span>{/if}</td>
            </tr>
          {/each}
        </tbody>
      </table>
    </article>
  {:else}
    {#if sel.blocked.length === 0 && sel.excluded.length === 0}<p class="muted" data-testid="nothing-open">Keine offenen Dienste – alles ist bereits angefordert.</p>{/if}
  {/each}

  {#if sel.blocked.length > 0}
    <article class="select-group blocked-group" data-testid="blocked">
      <header><strong>Noch nicht anforderbar</strong> <span class="muted">{sel.blocked.length} Dienst{sel.blocked.length === 1 ? "" : "e"}</span></header>
      <table><tbody>
        {#each sel.blocked as b, i (b.row.id)}
          <tr class:ahead={b.row.ahead}><td class="num"><Count count={blockedCounts[i] ?? 0} number={b.row.number} /></td><td class="nowrap">{b.row.date_label}</td>
            <td>{b.row.venue}{#if b.row.note} <span class="muted">– {b.row.note}</span>{/if}</td>
            <td class="num">{b.row.fee}</td><td class="muted">{b.reason}</td></tr>
        {/each}
      </tbody></table>
      {#if sel.blocked.some((b) => b.early)}
        <p class="early-hint">Wird ein Formular ausnahmsweise früher verlangt:
          <button class="link" onclick={() => { query.advance = true; void load(); }} data-testid="advance-hint">im Voraus anfordern</button></p>
      {/if}
    </article>
  {/if}

  {#if sel.groups.length > 0}
    <article>
      <header><strong>Angaben auf dem Formular</strong></header>
      <div class="grid">
        <label>Tätigkeit
          <input bind:value={options.activity} data-testid="field-activity" placeholder="z. B. Organist:in" />
        </label>
        <label>Unterschrieben am
          <DateInput name="sign_date" bind:value={options.sign_date} invalid={!!optionErrors["sign_date"]} />
          {#if optionErrors["sign_date"]}<small class="error">{optionErrors["sign_date"]}</small>{/if}
        </label>
        <label>Zahlungsart
          <select bind:value={options.payment_method}>
            <option value="transfer">Überweisung</option>
            <option value="cash">bar</option>
          </select>
        </label>
      </div>
      <div class="actions">
        <button disabled={busy || checked.size === 0} onclick={showPreview} data-testid="preview">Vorschau ({checked.size} Dienst{checked.size === 1 ? "" : "e"})</button>
        <button class="secondary outline" disabled={checked.size === 0} onclick={manual} data-testid="manual">
          Auf Papier ausgefüllt – nur als angefordert markieren</button>
      </div>
    </article>
  {/if}
{:else if step === "preview" && preview}
  <p>Diese Formulare werden erzeugt (als Entwurf):</p>
  {#if preview.missing.length > 0}
    <div class="banner banner-warning">Für das Formular fehlen noch persönliche Daten: {preview.missing.join(", ")}.</div>
  {/if}
  {#if preview.missing_templates.length > 0}
    <div class="banner banner-warning" data-testid="missing-templates">
      Es fehlen Formularvorlagen: {preview.missing_templates.join("; ")}. Die Formulare der Diözese werden nicht
      mitgeliefert – bitte einmal hinzufügen.
      <button class="link" onclick={() => navigate("settings")}>Zu den Formularvorlagen</button>
    </div>
  {/if}
  {#each preview.forms as f (f.file_name)}
    {@const formCounts = runningCounts(f.rows, serviceKey)}
    <article data-testid="preview-form">
      <header><strong>{f.payer}</strong> – {f.label} · {f.form_label} <span class="muted">· {f.total}</span><br />
        <small><code>{f.file_name}</code></small></header>
      {#if f.available_on}<p class="banner banner-ahead" data-testid="preview-ahead">Im Voraus – der Zeitraum ist noch nicht
        vorbei, regulär ginge dieses Formular erst ab {f.available_on}. Bitte prüfen, ob schon alle Dienste eingetragen sind.</p>{/if}
      {#each f.warnings as w (w)}<p class="banner banner-warning">{w}</p>{/each}
      {#each f.problems as p (p.date)}
        <div class="banner banner-error" data-testid="preview-problem">
          Tageslimit am {p.date_label}: zusammen {p.total} – höchstens {p.limit} erlaubt ({p.shortfall} zu viel).
          <div class="limit-actions">
            {#each p.options as o (o.key)}
              <button onclick={() => fix(p.date, p.payer_id, `shift:${o.key}`)} data-testid="fix-shift">„{o.label}“ auf {p.previous_label} verschieben</button>
            {/each}
            {#each p.services as s (s.key)}
              <button class="secondary" onclick={() => fix(p.date, p.payer_id, `reduce:${s.key}`)}>„{s.label}“: Betrag kürzen</button>
            {/each}
          </div>
        </div>
      {/each}
      <table><tbody>
        {#each f.rows as r, i (r.id)}
          <tr class:ahead={r.ahead}><td class="num"><Count count={formCounts[i] ?? 0} number={r.number} /></td><td>{r.date_label}</td><td>{r.start_time}</td><td>{r.venue}</td><td>{r.note}</td><td class="num">{r.fee}</td></tr>
        {/each}
      </tbody></table>
    </article>
  {/each}
  <div class="actions">
    <button class="secondary outline" data-shortcut="cancel" onclick={() => (step = "select")}>Zurück zur Auswahl</button>
    <button disabled={busy || preview.has_problems || preview.missing.length > 0 || preview.missing_templates.length > 0}
      aria-busy={busy} onclick={generate}
      data-testid="generate">Formulare erzeugen</button>
  </div>
  {#if preview.has_problems}<p class="muted">Zuerst das Tageslimit klären.</p>{/if}
{:else if step === "done"}
  <h3>Erzeugt</h3>
  <ul data-testid="created">
    {#each created as c (c.request_id)}
      <li>{c.file_name} (Anforderung Nr. {c.number}, Entwurf)
        <button class="link" onclick={() => openFile(c.path)}>Öffnen</button>
        <button class="link" onclick={() => showInFolder(c.path)}>Im Ordner zeigen</button>
        <button class="link" onclick={() => navigate("request", c.request_id, true)}>Details</button></li>
    {/each}
  </ul>
  {@const payers = [...new Map(created.map((c) => [c.payer_id, c.payer_short])).entries()]}
  <div class="actions">
    {#each payers as [payerId, payerShort] (payerId)}
      <button class="secondary" data-testid="mail-created"
        onclick={() => (mailing = created.filter((c) => c.payer_id === payerId).map((c) => c.request_id))}>
        E-Mail an {payerShort} …</button>
    {/each}
    <button onclick={() => navigate("requests", null, true)}>Zu den Anforderungen</button>
  </div>
  {#if mailing}<MailDialog requestIds={mailing} onclose={() => (mailing = null)} />{/if}
{/if}

<style>
  .early-hint { margin: .5rem 0 0; }
  .early-hint button { margin-left: 0; }
</style>
