<script lang="ts">
  // Overview with statistics, quarter countdown and things to fix (port of overview.html).
  import { onMount } from "svelte";
  import { api, type LimitIssue, type Overview } from "../lib/api";
  import { reportError } from "../lib/errors.svelte";
  import { addNote, addNotes, clearNotes } from "../lib/notes.svelte";
  import type { ArrivedDto } from "../lib/generated/ArrivedDto";
  import { navigate, newRequests, showServices } from "../lib/router.svelte";

  interface Props { onchanged: () => void }
  let { onchanged }: Props = $props();
  let data = $state<Overview | null>(null);
  let year = $state("");

  async function load(): Promise<void> {
    try {
      data = await api.overview(year);
      year = data.year;
    } catch (e) {
      reportError(e);
    }
  }
  onMount(load);

  const monthMax = $derived(Math.max(1, ...(data?.months ?? []).map((m) => m.sums.total_cents)));
  const days = (n: number): string => (n === 1 ? "Tag" : "Tage");
  const ends = (n: number): string => (n === 0 ? "heute" : n === 1 ? "morgen" : `in ${n} Tagen`);

  async function resolve(issue: LimitIssue, action: string): Promise<void> {
    try {
      addNote("success", (await api.resolveDayLimit(issue.dialog.date, issue.dialog.payer_id, action)).text);
      onchanged();
      await load();
    } catch (e) {
      reportError(e);
    }
  }
  // ---------------------------------------------------------------- entered in advance, now arrived
  const PAGE = { service: "service", request: "request", payment: "payment" } as const;
  async function cancelled(a: ArrivedDto): Promise<void> {
    try {
      const note = await api.deleteService(a.id);
      clearNotes();
      addNote("info", `${note.text} (fiel aus)`, {
        label: "Rückgängig",
        run: async () => { addNotes([await api.restoreService(a.id)]); onchanged(); await load(); },
      });
      onchanged();
      await load();
    } catch (e) {
      reportError(e);
    }
  }
  async function checked(): Promise<void> {
    try {
      await api.acknowledgeArrived();
      await load();
    } catch (e) {
      reportError(e);
    }
  }
  const yearOf = (): string => (data && data.year !== "alle" ? data.year : "");
  const lastPaid = (issue: LimitIssue) => issue.dialog.services.filter((s) => s.fee !== "0,00 €").at(-1);
</script>

<div class="page-head">
  <h2>Übersicht</h2>
  {#if data}
    <select aria-label="Jahr" bind:value={year} onchange={load} data-testid="overview-year">
      <option value="alle">Alle Jahre</option>
      {#each data.years as y (y)}<option value={y}>{y}</option>{/each}
    </select>
  {/if}
</div>

{#if data}
  {@const q = data.quarter}
  <article class="countdown" data-testid="countdown">
    <div class="countdown-days"><strong>{q.days_left}</strong><small>{days(q.days_left)}</small></div>
    <div>
      <strong>Das laufende Quartal {q.label} endet {ends(q.days_left)}</strong> ({q.end}).<br />
      Danach die Quartalsformulare erstellen und bis <strong>{q.deadline}</strong> einreichen{#if q.current_count}
        – derzeit {q.current_count} offiziell bezahlte{q.current_count === 1 ? "r" : ""} Dienst{q.current_count === 1 ? "" : "e"}
        ({q.current_total}) in diesem Quartal{/if}.
      {#if q.current_count}<button class="link ahead-link" onclick={() => newRequests(q.key, true)} data-testid="create-ahead">Schon jetzt im Voraus erstellen</button>{/if}
      {#if q.reminders.some((r) => r.overdue)}
        <br /><span class="error-text">Noch offen aus früheren Quartalen:
          {q.reminders.filter((r) => r.overdue).map((r) => r.label).join(", ")} (überfällig).</span>
      {:else if q.reminders.length}
        <br />Jetzt fällig:
        {#each q.reminders as r, i (r.key)}{i ? ", " : ""}<button class="link" onclick={() => navigate("request-new", r.key)}>{r.label}</button>{/each}.
      {/if}
    </div>
  </article>

  {#if data.arrived.length}
    <article class="banner-today arrived" data-testid="arrived">
      <header><strong>Im Voraus Erfasstes ist eingetreten – stimmt alles?</strong>
        <small>(seit {data.reviewed_until})</small></header>
      <ul>
        {#each data.arrived as a (a.kind + a.id)}
          <li data-testid={`arrived-${a.kind}`}><span class="nowrap">{a.day}</span>: {a.text}
            <button class="link" onclick={() => navigate(PAGE[a.kind as keyof typeof PAGE], a.id)}>Öffnen</button>
            {#if a.kind === "service"}<button class="link" onclick={() => cancelled(a)} data-testid="arrived-cancelled">Fiel aus – löschen</button>{/if}
          </li>
        {/each}
      </ul>
      <button class="outline" onclick={checked} data-testid="arrived-ok">Alles geprüft</button>
    </article>
  {/if}

  <div class="tiles" data-testid="tiles">
    <article class="tile"><small>Dienste</small><strong>{data.totals.count}</strong>
      {#if data.totals.unpaid_count}<small class="muted">davon {data.totals.unpaid_count} ohne Bezahlung</small>{/if}
      {#if data.ahead.count}<small class="ahead-text" data-testid="ahead-count">davon {data.ahead.count} im Voraus</small>{/if}</article>
    <article class="tile"><small>Summe</small><strong>{data.totals.total}</strong>
      {#if data.totals.cash !== "0,00 €"}<small class="muted">davon {data.totals.cash} bar ohne Formular</small>{/if}</article>
    <article class="tile"><small>bezahlt</small><strong>{data.totals.paid}</strong>
      {#if data.ahead.paid}<small class="ahead-text">davon {data.ahead.paid} im Voraus</small>{/if}</article>
    <article class="tile"><small>angefordert, noch nicht bezahlt</small><strong>{data.totals.requested}</strong>
      {#if data.ahead.requested}<small class="ahead-text">davon {data.ahead.requested} im Voraus</small>{/if}</article>
    <article class="tile"><small>noch nicht angefordert</small><strong>{data.totals.open}</strong>
      {#if data.totals.open !== "0,00 €"}<button class="link" onclick={() => showServices({ status: "offen", year: yearOf() })}><small>anzeigen</small></button>{/if}</article>
  </div>

  {#if data.overlaps.length}
    <article class="banner-warning">
      <header><strong>Überschneidende Anforderungen</strong></header>
      <p>Für denselben Ort gibt es Formulare mit überlappendem Zeitraum. Ist eines davon ein verlorenes oder ersetztes
        Formular, bitte dieses verwerfen.</p>
      <ul>{#each data.overlaps as o (o.a_id + o.b_id)}
        <li>{o.text} <button class="link" onclick={() => navigate("request", o.a_id)}>Nr. {o.a_number}</button> ·
          <button class="link" onclick={() => navigate("request", o.b_id)}>Nr. {o.b_number}</button></li>
      {/each}</ul>
    </article>
  {/if}

  {#if data.limit_issues.length}
    <article class="banner-warning" data-testid="limit-issues">
      <header><strong>Tageslimit überschritten</strong></header>
      <ul>
        {#each data.limit_issues as issue (issue.dialog.date + issue.dialog.payer_id)}
          {@const first = issue.dialog.options[0]}
          {@const last = lastPaid(issue)}
          <li>{issue.text} <button class="link" onclick={() => showServices({ date: issue.dialog.date })}>Dienste dieses Tages</button>
            <div class="limit-actions">
              {#if first}<button onclick={() => resolve(issue, `shift:${first.key}`)}>„{first.label}“ auf den Vortag</button>{/if}
              {#if last}<button class="outline contrast" onclick={() => resolve(issue, `reduce:${(first ?? last).key}`)}>
                Betrag kürzen – {issue.dialog.shortfall} weniger</button>{/if}
            </div>
          </li>
        {/each}
      </ul>
    </article>
  {/if}

  {#if data.months.length}
    <article>
      <header><strong>Betrag pro Monat {data.year}</strong></header>
      <div class="chart" role="img" aria-label={`Säulendiagramm: Betrag pro Monat ${data.year}`}>
        {#each data.months as m (m.label)}
          <!-- focusable so the tooltip can be read with the keyboard (as in 1.x) -->
          <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
          <div class="chart-col" tabindex="0">
            <div class="chart-plot">
              {#if m.sums.total_cents}<div class="chart-bar" style:height={`${(100 * m.sums.total_cents) / monthMax}%`}></div>{/if}
            </div>
            <span class="chart-label">{m.label}</span>
            <span class="chart-tip" role="tooltip">{m.label} {data.year}: {m.sums.count} Dienste, {m.sums.total}</span>
          </div>
        {/each}
      </div>
      <details>
        <summary>Als Tabelle</summary>
        <table>
          <thead><tr><th>Monat</th><th class="num">Dienste</th><th class="num">Summe</th><th class="num">bezahlt</th><th class="num">angefordert</th><th class="num">offen</th></tr></thead>
          <tbody>
            {#each data.months as m (m.label)}
              <tr><td>{m.label}</td><td class="num">{m.sums.count}</td><td class="num">{m.sums.total}</td><td class="num">{m.sums.paid}</td>
                <td class="num">{m.sums.requested}</td><td class="num">{m.sums.open}</td></tr>
            {/each}
          </tbody>
        </table>
      </details>
    </article>
  {/if}

  <article>
    <header><strong>Jahre und Jahresgrenze ({data.limit_year} {data.limit_per_payer ? "pro Zahler" : "für alle Zahler zusammen"})</strong></header>
    <div class="overflow-auto">
      <table data-testid="per-year">
        <thead><tr><th>Jahr</th><th class="num">Dienste</th><th class="num">Summe</th><th class="num">bezahlt</th><th class="num">angefordert</th>
          <th class="num">offen</th><th class="num">bar o. Formular</th><th class="num">erhalten im Jahr</th><th>Jahresgrenze</th></tr></thead>
        <tbody>
          {#each data.per_year as y (y.year)}
            <tr>
              <td><button class="link" onclick={() => { year = y.year; void load(); }}>{y.year}</button></td>
              <td class="num">{y.sums.count}</td><td class="num">{y.sums.total}</td><td class="num">{y.sums.paid}</td>
              <td class="num">{y.sums.requested}</td><td class="num">{y.sums.open}</td><td class="num">{y.sums.cash}</td><td class="num">{y.received}</td>
              <td class="meter-cell">
                <div class="meter" title={`${y.limit_percent} % der Jahresgrenze`}>
                  <div class="meter-fill" class:over={y.limit_percent > 100} style:width={`${Math.min(y.limit_percent, 100)}%`}></div>
                </div>
                <small>{y.limit_percent} %{#if y.limit_payer} ({y.limit_payer}){/if}{#if y.limit_percent > 100} – überschritten!{/if}</small>
              </td>
            </tr>
          {:else}
            <tr><td colspan="9" class="muted">Noch keine Daten.</td></tr>
          {/each}
        </tbody>
      </table>
    </div>
    <small class="muted">Gemessen wird der größere Wert aus „Summe der Dienste des Jahres“ und „im Jahr erhalten“ –
      jeweils <strong>ohne</strong> bar bezahlte Dienste ohne Formular (für die gilt kein Limit).
      {#if data.limit_per_payer}Die Grenze gilt pro Zahler; angezeigt wird der Zahler mit dem höchsten Anteil.{/if}
      Umstellen unter <button class="link" onclick={() => navigate("settings")}>Einstellungen</button>.</small>
  </article>

  <div class="grid">
    <article>
      <header><strong>Nach Ort{data.year !== "alle" ? ` (${data.year})` : ""}</strong></header>
      <table data-testid="per-venue">
        <thead><tr><th>Ort</th><th class="num">Dienste</th><th class="num">Summe</th><th>zuletzt</th></tr></thead>
        <tbody>
          {#each data.per_venue as v (v.id)}
            <tr><td><button class="link" onclick={() => showServices({ venue_id: v.id, year: yearOf() })}>{v.name}</button></td><td class="num">{v.sums.count}</td><td class="num">{v.sums.total}</td><td>{v.extra}</td></tr>
          {:else}<tr><td colspan="4" class="muted">–</td></tr>{/each}
        </tbody>
      </table>
    </article>
    <article>
      <header><strong>Nach Zahler{data.year !== "alle" ? ` (${data.year})` : ""}</strong></header>
      <table>
        <thead><tr><th>Zahler</th><th class="num">Dienste</th><th class="num">Summe</th><th class="num">noch nicht bezahlt</th>
          {#if data.per_payer.some((p) => p.limit_percent !== null)}<th class="num">Jahresgrenze</th>{/if}</tr></thead>
        <tbody>
          {#each data.per_payer as p (p.id)}
            <tr><td><button class="link" title={p.extra} onclick={() => showServices({ payer_id: p.id, year: yearOf() })}>{p.name}</button></td><td class="num">{p.sums.count}</td><td class="num">{p.sums.total}</td><td class="num">{p.sums.outstanding}</td>
              {#if data.per_payer.some((x) => x.limit_percent !== null)}<td class="num">{p.limit_percent ?? 0} %</td>{/if}</tr>
          {:else}<tr><td colspan="4" class="muted">–</td></tr>{/each}
        </tbody>
      </table>
    </article>
  </div>

  {#if data.mismatches.length}
    <article>
      <header><strong>Zahlungen mit abweichendem Betrag</strong></header>
      <ul>{#each data.mismatches as m (m.payment_id)}
        <li><button class="link" onclick={() => navigate("payment", m.payment_id)}>Zahlung vom {m.received_on}</button>:
          {m.amount} erhalten, zugeordnete Dienste ergeben {m.expected}.</li>
      {/each}</ul>
    </article>
  {/if}
{:else}
  <p aria-busy="true">Wird geladen …</p>
{/if}

<style>
  .page-head { display: flex; justify-content: space-between; align-items: baseline; gap: 1rem; }
  .page-head select { width: auto; }
  .ahead-link { margin-left: 0; }
  .arrived header { background: transparent; }
  .arrived button.outline { width: auto; color: inherit; border-color: currentColor; }
  .ahead-text { color: var(--db-ahead-fg); }
  .limit-actions { display: flex; gap: .5rem; flex-wrap: wrap; margin: .4rem 0 .8rem; }
  .limit-actions button { width: auto; padding: .3rem .8rem; font-size: .9rem; }
</style>
