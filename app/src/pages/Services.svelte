<script lang="ts">
  // Services: quick entry at the top, filters, list with sums (port of services.html).
  import { onMount, tick } from "svelte";
  import Ahead from "../components/Ahead.svelte";
  import Today from "../components/Today.svelte";
  import Count from "../components/Count.svelte";
  import { COUNT_HINT, runningCounts, serviceKey } from "../lib/counts";
  import { api, apiError, type EntryContext, type LimitDialog as Limit, type ServiceFilter, type ServiceFormDto, type ServiceList } from "../lib/api";
  import { reportError } from "../lib/errors.svelte";
  import { addNote, addNotes, clearNotes } from "../lib/notes.svelte";
  import { navigate, takeCopiedService, takeFocusEntry, takeServicesPreset, withServices } from "../lib/router.svelte";
  import { save as saveDialog } from "@tauri-apps/plugin-dialog";
  import MonthCalendar from "../components/MonthCalendar.svelte";
  import MonthChart from "../components/MonthChart.svelte";
  import { monthsOf } from "../lib/months";
  import { euro } from "../lib/format";
  import LimitDialog from "../components/LimitDialog.svelte";
  import ServiceFields from "../components/ServiceFields.svelte";

  interface Props {
    onchanged: () => void;
  }
  let { onchanged }: Props = $props();

  const MONTHS = ["Jänner", "Februar", "März", "April", "Mai", "Juni", "Juli", "August", "September", "Oktober", "November", "Dezember"];
  const emptyFilter = (): ServiceFilter => ({ year: "", month: "", venue_id: "", payer_id: "", status: "", when: "", settlement: "", date: "", search: "", sort: "neu" });

  let ctx = $state<EntryContext | null>(null);
  let form = $state<ServiceFormDto | null>(null);
  let errors = $state<Record<string, string>>({});
  let limit = $state<Limit | null>(null);
  let pendingThen = $state<"next" | "list">("list");
  let busy = $state(false);
  let list = $state<ServiceList | null>(null);
  let filter = $state<ServiceFilter>({ ...emptyFilter(), ...takeServicesPreset() });
  let highlight = $state<string | null>(null);
  let formKey = $state(0); // remounts the fields (resets "changed by hand") after saving

  const counts = $derived(list ? runningCounts(list.rows, serviceKey) : []);
  const filterActive = $derived(Object.entries(filter).some(([k, v]) => k !== "sort" && v !== ""));

  async function loadEntry(venueId: string | null = null, date: string | null = null): Promise<void> {
    ctx = await api.entryContext(venueId, date);
    form = { ...ctx.defaults };
    errors = {};
    formKey += 1;
  }

  async function loadList(): Promise<void> {
    if (view === "calendar") calendarMonth();
    list = await api.listServices($state.snapshot(filter));
    // the selection keeps only services still shown
    const shown = new Set(list.rows.map((r) => r.id));
    selected = new Set([...selected].filter((id) => shown.has(id)));
  }

  // ---------------------------------------------------------------- several services at once
  let selected = $state<Set<string>>(new Set());
  const selectedRows = $derived(list ? list.rows.filter((r) => selected.has(r.id)) : []);
  const allSelected = $derived(!!list && list.rows.length > 0 && list.rows.every((r) => selected.has(r.id)));
  function toggle(id: string): void {
    const next = new Set(selected);
    if (next.has(id)) next.delete(id);
    else next.add(id);
    selected = next;
  }
  function toggleAll(on: boolean): void {
    selected = on && list ? new Set(list.rows.map((r) => r.id)) : new Set();
  }
  async function deleteSelected(): Promise<void> {
    const ids = [...selected];
    try {
      const note = await api.deleteServices(ids);
      clearNotes();
      addNote("info", note.text, {
        label: "Rückgängig",
        run: async () => { addNotes([await api.restoreServices(ids)]); await loadList(); onchanged(); },
      });
      selected = new Set();
      await loadList();
      onchanged();
    } catch (e) {
      addNote("error", apiError(e).message);
    }
  }

  // ---------------------------------------------------------------- series, CSV, calendar
  let seriesWeeks = $state(1);
  let seriesUntil = $state("");
  async function saveSeries(): Promise<void> {
    if (!form) return;
    busy = true;
    try {
      const notes = await api.saveSeries($state.snapshot(form), seriesUntil, seriesWeeks);
      clearNotes();
      addNotes(notes);
      seriesUntil = "";
      await loadEntry();
      await loadList();
      onchanged();
    } catch (e) {
      const err = apiError(e);
      errors = err.fields;
      if (Object.keys(err.fields).length === 0) reportError(e);
    } finally {
      busy = false;
    }
  }
  async function exportCsv(): Promise<void> {
    try {
      const path = await saveDialog({ defaultPath: "Dienste.csv", filters: [{ name: "CSV", extensions: ["csv"] }] });
      if (!path) return;
      const note = await api.exportServicesCsv($state.snapshot(filter), path);
      clearNotes();
      addNotes([note]);
    } catch (e) {
      reportError(e);
    }
  }
  // the chart above the list counts the services shown; folded away or not is remembered
  const months = $derived(monthsOf(list?.rows ?? []));
  const CHART_KEY = "dienstwerk.services.chart";
  let chartOpen = $state(localStorage.getItem(CHART_KEY) !== "closed");
  $effect(() => localStorage.setItem(CHART_KEY, chartOpen ? "open" : "closed"));
  const VIEW_KEY = "dienstwerk.services.view";
  let view = $state<"list" | "calendar">(localStorage.getItem(VIEW_KEY) === "calendar" ? "calendar" : "list");
  const now = new Date();
  const todayIso = `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, "0")}-${String(now.getDate()).padStart(2, "0")}`;
  /** The calendar shows one month: the filtered one, or the running one. */
  function calendarMonth(): void {
    if (filter.year && filter.month) return;
    filter.year = filter.year || String(now.getFullYear());
    filter.month = filter.month || String(now.getMonth() + 1);
  }
  async function showView(next: "list" | "calendar"): Promise<void> {
    view = next;
    localStorage.setItem(VIEW_KEY, next);
    if (next === "calendar") {
      calendarMonth();
      await loadList();
    }
  }
  async function moveMonth(delta: number): Promise<void> {
    const index = Number(filter.year) * 12 + Number(filter.month) - 1 + delta;
    filter.year = String(Math.floor(index / 12));
    filter.month = String((index % 12) + 1);
    await loadList();
  }

  onMount(() => {
    if (view === "calendar") calendarMonth();
    Promise.all([loadEntry(), loadList()])
      .then(async () => {
        const copy = takeCopiedService();
        if (copy && ctx) {
          form = { ...copy, date: ctx.defaults.date };
          formKey += 1;
          addNote("info", "Kopie: alle Angaben übernommen – bitte das Datum des neuen Dienstes eintragen.");
        }
        if (!takeFocusEntry()) return;
        await tick();
        document.querySelector<HTMLInputElement>("[data-testid=entry] [data-testid=field-date]")?.focus();
      })
      .catch(reportError);
  });

  async function save(then: "next" | "list", action: string | null = null): Promise<void> {
    if (!form) return;
    busy = true;
    pendingThen = then;
    try {
      const result = await api.saveService($state.snapshot(form), null, action);
      if (result.limit) {
        limit = result.limit;
        return;
      }
      limit = null;
      const saved = result.saved;
      if (!saved) return;
      clearNotes();
      addNotes(saved.notes);
      highlight = saved.id;
      if (then === "next") await loadEntry(saved.venue_id, saved.date);
      else await loadEntry();
      await loadList();
      onchanged();
    } catch (e) {
      const err = apiError(e);
      errors = err.fields;
      limit = null;
      if (Object.keys(err.fields).length === 0) reportError(e);
    } finally {
      busy = false;
    }
  }

  async function paidToday(id: string): Promise<void> {
    try {
      const done = await api.markPaidToday(id);
      clearNotes();
      addNote("info", done.note.text, {
        label: "Rückgängig",
        run: async () => { addNotes([await api.deletePayment(done.payment_id)]); await loadList(); onchanged(); },
      });
      await loadList();
      onchanged();
    } catch (e) {
      addNote("error", apiError(e).message);
    }
  }

  function resetFilter(): void {
    filter = emptyFilter();
    void loadList();
  }
</script>

{#if limit}
  <LimitDialog advice={limit} editing={false} ondecide={(a) => save(pendingThen, a)} onback={() => (limit = null)} />
{:else}
  {#if list?.no_venues}
    <article data-testid="no-venues">
      <h2>Willkommen</h2>
      <p>Es sind noch keine Orte angelegt. Lege zuerst unter „Orte &amp; Zahler“ einen Ort an, oder importiere deine
        Papieraufzeichnungen aus einer CSV-Datei.</p>
    </article>
  {:else if ctx && form}
    <article class="entry" data-testid="entry">
      <header><strong>Neuer Dienst</strong> <span class="muted">Nr. {ctx.next_number}</span></header>
      <form onsubmit={(e) => { e.preventDefault(); void save("list"); }}>
        {#key formKey}
          <ServiceFields bind:form venues={ctx.venues} payers={ctx.payers} {errors} />
        {/key}
        <div class="actions">
          <button type="button" disabled={busy} data-testid="save-next" onclick={() => save("next")}>Speichern &amp; nächster</button>
          <button type="submit" class="secondary" disabled={busy} data-testid="save">Speichern</button>
          <small class="muted">„Speichern &amp; nächster“ behält Datum und Ort – praktisch beim Nachtragen.</small>
        </div>
        <details class="series" data-testid="series">
          <summary>Als Serie speichern (z. B. jeden Sonntag)</summary>
          <div class="series-row">
            <span>Ab dem Datum oben alle</span>
            <select bind:value={seriesWeeks} aria-label="Abstand in Wochen" data-testid="series-weeks">
              {#each [1, 2, 3, 4] as w (w)}<option value={w}>{w === 1 ? "1 Woche" : `${w} Wochen`}</option>{/each}
            </select>
            <span>bis</span>
            <input type="text" bind:value={seriesUntil} placeholder="TT.MM.JJJJ" aria-label="Letzter Tag der Serie"
              aria-invalid={errors.series_until ? true : undefined} data-testid="series-until" />
            <button type="button" class="secondary" disabled={busy || !seriesUntil.trim()} onclick={saveSeries}
              data-testid="save-series">Serie speichern</button>
          </div>
          {#if errors.series_until || errors.series_weeks}<small class="error-text">{errors.series_until ?? errors.series_weeks}</small>{/if}
          <small class="muted">Alle Dienste bekommen Ort, Beginn, Betrag und Notiz von oben – in einem Schritt, also auch mit
            einem Klick rückgängig. Das Tageslimit wird danach gemeldet, nicht vorher gefragt.</small>
        </details>
      </form>
    </article>
  {/if}

  {#if list}
    <form class="filters" onsubmit={(e) => { e.preventDefault(); void loadList(); }} data-testid="filters">
      <select bind:value={filter.year} aria-label="Jahr" onchange={loadList}>
        <option value="">Alle Jahre</option>
        {#each list.years as y (y)}<option value={y}>{y}</option>{/each}
      </select>
      <select bind:value={filter.month} aria-label="Monat" onchange={loadList}>
        <option value="">Alle Monate</option>
        {#each MONTHS as m, i (m)}<option value={String(i + 1)}>{m}</option>{/each}
      </select>
      <select bind:value={filter.venue_id} aria-label="Ort" onchange={loadList}>
        <option value="">Alle Orte</option>
        {#each list.venues as o (o.id)}<option value={o.id}>{o.label}</option>{/each}
      </select>
      <select bind:value={filter.payer_id} aria-label="Zahler" onchange={loadList}>
        <option value="">Alle Zahler</option>
        {#each list.payers as p (p.id)}<option value={p.id}>{p.label}</option>{/each}
      </select>
      <select bind:value={filter.status} aria-label="Status" onchange={loadList} data-testid="filter-status">
        <option value="">Jeder Status</option>
        <option value="unbezahlt">noch nicht bezahlt</option>
        <option value="offen">offen</option>
        <option value="entwurf">Entwurf</option>
        <option value="angefordert">angefordert</option>
        <option value="bezahlt">bezahlt</option>
        <option value="erledigt">erledigt (0 €)</option>
      </select>
      <select bind:value={filter.when} aria-label="Zeitpunkt" onchange={loadList} data-testid="filter-when">
        <option value="">Jeder Zeitpunkt</option>
        <option value="voraus">im Voraus</option>
        <option value="heute">heute</option>
        <option value="eingetreten" title="im Voraus erfasst, und der Tag ist inzwischen gekommen">inzwischen eingetreten</option>
      </select>
      <select bind:value={filter.settlement} aria-label="Abrechnung" onchange={loadList}>
        <option value="">Jede Abrechnung</option>
        <option value="form">über Formular</option>
        <option value="cash">bar, ohne Formular</option>
      </select>
      <input type="search" bind:value={filter.search} placeholder="Suche in Notiz/Ort" aria-label="Suche"
        data-testid="filter-search" />
      <select bind:value={filter.sort} aria-label="Sortierung" onchange={loadList}>
        <option value="neu">Zuletzt erfasst zuerst</option>
        <option value="alt">Zuerst erfasst zuerst</option>
        <option value="datum">Datum absteigend</option>
        <option value="datum_auf">Datum aufsteigend</option>
      </select>
      <button type="submit" class="secondary">Filtern</button>
      {#if filterActive}<button type="button" class="outline secondary" onclick={resetFilter}>Zurücksetzen</button>{/if}
    </form>

    <div class="view-switch">
      <button class:outline={view !== "list"} class="secondary" aria-pressed={view === "list"} onclick={() => showView("list")}
        data-testid="view-list">Liste</button>
      <button class:outline={view !== "calendar"} class="secondary" aria-pressed={view === "calendar"} onclick={() => showView("calendar")}
        data-testid="view-calendar">Kalender</button>
    </div>
    {#if view === "calendar"}
      <MonthCalendar rows={list.rows} year={Number(filter.year)} month={Number(filter.month)} {todayIso}
        onmove={moveMonth} onopen={(id) => navigate("service", id)} />
    {:else if months.length}
      <details class="list-chart" bind:open={chartOpen} data-testid="list-chart">
        <summary>Auswertung nach Monaten</summary>
        <MonthChart {months} note={`${list.count} Dienst${list.count === 1 ? "" : "e"}${filterActive ? " nach aktuellem Filter" : ""}`} />
      </details>
    {/if}
    <div class="overflow-auto" hidden={view === "calendar"}>
      <table class="striped services" data-testid="services">
        <thead>
          <tr><th class="pick"><input type="checkbox" checked={allSelected} aria-label="Alle angezeigten Dienste auswählen"
              data-testid="select-all" onchange={(e) => toggleAll(e.currentTarget.checked)} /></th>
            <th class="num" title={COUNT_HINT}>#</th><th>Datum</th><th>Beginn</th><th>Ort</th><th class="num">Betrag</th><th>Status</th>
            <th>angefordert</th><th>bezahlt</th><th>Notiz</th><th></th></tr>
        </thead>
        <tbody>
          {#each list.rows as r, i (r.id)}
            <tr class:highlight={r.id === highlight} class:ahead={r.ahead} class:today={r.today} class:was-ahead={r.today && r.entered_ahead} class:selected={selected.has(r.id)} data-testid={`service-${r.number}`}>
              <td class="pick"><input type="checkbox" checked={selected.has(r.id)} aria-label={`Nr. ${r.number} auswählen`}
                data-testid="pick" onchange={() => toggle(r.id)} /></td>
              <td class="num"><Count count={counts[i] ?? 0} number={r.number} onclick={() => navigate("service", r.id)} /></td>
              <td class="nowrap">{r.date_label}</td>
              <td>{r.start_time}</td>
              <td>{r.venue}{#if r.payer !== r.venue} <small class="muted">({r.payer})</small>{/if}</td>
              <td class="num nowrap">{r.fee}</td>
              <td><span class={`badge st-${r.status}`}>{r.status_label}</span>{#if r.cash} <span class="badge st-cash" title="bar, ohne Formular – zählt nicht zum Limit">bar</span>{/if} {#if r.ahead}<Ahead title="Der Dienst liegt noch in der Zukunft." />{/if}{#if r.today}<Today ahead={r.entered_ahead} />{/if}</td>
              <td class="nowrap">{#if r.request_id}{r.request_draft ? "Entwurf" : r.requested_on || "ja"}{/if}</td>
              <td class="nowrap">
                {#if r.status === "paid"}{r.paid_on || "ja"} {#if r.payment_ahead}<Ahead title="Die Zahlung kommt erst an diesem Tag." />{/if}
                {:else if r.status === "open" || r.status === "draft" || r.status === "requested"}
                  <button class="outline quick-btn" title="Heute als bezahlt erfassen (eine eigene Zahlung)"
                    data-testid="paid-today" onclick={() => paidToday(r.id)}>Als bezahlt markieren</button>
                {/if}
              </td>
              <td class="note">{r.note}</td>
              <td><button class="link" onclick={() => navigate("service", r.id)} aria-label={`Nr. ${r.number} bearbeiten`}>Bearbeiten</button></td>
            </tr>
          {:else}
            <tr><td colspan="11" class="muted">{filterActive ? "Keine Dienste für diese Filter." : "Noch keine Dienste erfasst."}</td></tr>
          {/each}
        </tbody>
        <tfoot>
          <tr><td colspan="11" data-testid="totals">
            <strong>{list.count} Dienst{list.count === 1 ? "" : "e"}</strong> · Summe {list.sum} · offen {list.open} · angefordert {list.requested}
            · bezahlt {list.paid}
          </td></tr>
        </tfoot>
      </table>
    </div>
    {#if selectedRows.length > 0}
      {@const ids = selectedRows.map((r) => r.id)}
      <div class="selection-bar" role="region" aria-label="Ausgewählte Dienste" data-testid="selection-bar">
        <strong>{selectedRows.length} ausgewählt</strong>
        <span class="muted">· {euro(selectedRows.reduce((sum, r) => sum + r.fee_cents, 0))}</span>
        <button onclick={() => withServices("request-new", ids)} data-testid="selection-request">Anforderung erstellen …</button>
        <button class="secondary" onclick={() => withServices("payment-new", ids)} data-testid="selection-payment">Zahlung erfassen …</button>
        <button class="outline contrast" onclick={deleteSelected} data-testid="selection-delete">Löschen</button>
        <button class="outline secondary" data-shortcut="cancel" onclick={() => toggleAll(false)}>Auswahl aufheben</button>
      </div>
    {/if}
    <p class="list-links"><button class="link" onclick={() => navigate("trash")} data-testid="nav-trash">Papierkorb</button>
      <button class="link" onclick={exportCsv} data-testid="export-csv">Angezeigte Dienste als CSV exportieren …</button></p>
  {/if}
{/if}
