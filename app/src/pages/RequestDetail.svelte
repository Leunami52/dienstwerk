<script lang="ts">
  // One request (port of request_detail.html).
  import { onMount } from "svelte";
  import Ahead from "../components/Ahead.svelte";
  import Today from "../components/Today.svelte";
  import Count from "../components/Count.svelte";
  import { COUNT_HINT, runningCounts } from "../lib/counts";
  import { api, apiError, type Note, type RequestDetail } from "../lib/api";
  import { reportError } from "../lib/errors.svelte";
  import { openFile, showInFolder } from "../lib/files";
  import { addNote, addNotes, clearNotes } from "../lib/notes.svelte";
  import { navigate } from "../lib/router.svelte";
  import DateInput from "../components/DateInput.svelte";
  import MailDialog from "../components/MailDialog.svelte";
  import PayRequest from "../components/PayRequest.svelte";

  interface Props {
    id: string;
    onchanged: () => void;
  }
  let { id, onchanged }: Props = $props();
  let d = $state<RequestDetail | null>(null);
  let submitDate = $state("");
  let confirmVoid = $state(false);
  let mailing = $state(false);
  let paying = $state(false);

  async function load(): Promise<void> {
    d = await api.requestDetail(id);
  }
  onMount(() => {
    load().catch(reportError);
  });

  async function act(run: () => Promise<Note>): Promise<void> {
    try {
      const note = await run();
      clearNotes();
      addNotes([note]);
      confirmVoid = false;
      await load();
      onchanged();
    } catch (e) {
      const err = apiError(e);
      addNote("error", err.message);
      if (err.code === "profile_incomplete") addNote("info", "Die persönlichen Daten unter „Einstellungen“ ergänzen.");
    }
  }
  const itemCounts = $derived(d ? runningCounts(d.items, (i) => [i.iso, i.start_time, i.number]) : []);
</script>

<p><button class="link" onclick={() => navigate("requests")}>← Anforderungen</button></p>
{#if d && mailing}<MailDialog requestIds={[id]} onclose={() => (mailing = false)} />{/if}
{#if d}
  <h2 data-testid="request-title">Anforderung Nr. {d.number} <span class={`badge req-${d.status}`}>{d.status_label}</span>
    {#if d.ahead}<Ahead title="Der Zeitraum ist noch nicht vorbei." />{/if}
    {#if d.today}<Today ahead what="erstellt" />{/if}</h2>
  <p>{d.payer_name} ({d.payer}) · {d.label} · {d.form_label}
    {#if d.submitted_on}· eingereicht am {d.submitted_on}{/if}</p>
  {#if d.ahead}
    <div class="banner banner-ahead" data-testid="request-ahead">Im Voraus erstellt – der Zeitraum ist noch nicht vorbei.
      Fällt ein Dienst aus oder kommt einer dazu: diese Anforderung verwerfen und neu erstellen.</div>
  {/if}
  {#each d.overlaps as o (o)}<div class="banner banner-warning">Überschneidung: {o}</div>{/each}

  <article>
    {#if d.manual}
      <p class="muted">Auf Papier ausgefüllt – keine Datei.</p>
    {:else if d.file_path}
      <p>Datei: <code>{d.file_name}</code></p>
      <div class="actions">
        <button onclick={() => d?.file_path && openFile(d.file_path)} data-testid="open-file">Öffnen</button>
        <button class="secondary" onclick={() => d?.file_path && showInFolder(d.file_path)}>Im Ordner zeigen</button>
        <button class="secondary outline" onclick={() => act(() => api.regenerateRequest(id))} data-testid="regenerate">Neu erzeugen</button>
        {#if d.status !== "void"}
          <button class="secondary" onclick={() => (mailing = true)} data-testid="mail-payer">E-Mail an Zahler …</button>
        {/if}
      </div>
    {:else}
      <div class="banner banner-warning">Die Datei {d.file_name ?? ""} fehlt in diesem Datenordner.
        <button class="link" onclick={() => act(() => api.regenerateRequest(id))} data-testid="regenerate">Neu erzeugen</button></div>
    {/if}
    {#if d.activity || d.sign_date}<p class="muted">Tätigkeit: {d.activity || "–"} · unterschrieben am {d.sign_date} · {d.payment_method}</p>{/if}
  </article>

  <div class="actions">
    {#if d.status === "draft"}
      <label class="inline">Eingereicht am <DateInput name="submit_date" bind:value={submitDate} /></label>
      <button onclick={() => act(() => api.submitRequest(id, submitDate))} data-testid="submit-request">Als eingereicht markieren</button>
    {:else if d.status === "submitted"}
      <button class="secondary" onclick={() => act(() => api.unsubmitRequest(id))} data-testid="unsubmit-request">Zurück zum Entwurf</button>
    {/if}
    {#if d.status !== "void" && d.unpaid_count > 0 && !paying}
      <button class={d.status === "submitted" ? "" : "secondary"} onclick={() => (paying = true)} data-testid="mark-paid">Als bezahlt markieren …</button>
    {/if}
    {#if d.status !== "void"}
      {#if confirmVoid}
        <span>Verwerfen? Die Dienste werden wieder offen; die Datei bleibt.</span>
        <button class="outline contrast" onclick={() => act(() => api.voidRequest(id))} data-testid="confirm-void">Ja, verwerfen</button>
        <button class="outline secondary" data-shortcut="cancel" onclick={() => (confirmVoid = false)}>Nein</button>
      {:else}
        <button class="outline contrast" onclick={() => (confirmVoid = true)} data-testid="void-request">Verwerfen …</button>
      {/if}
    {/if}
  </div>

  {#if paying}
    <article><PayRequest {id} number={d.number} count={d.unpaid_count} sum={d.unpaid_sum}
      oncancel={() => (paying = false)} onpaid={async () => { paying = false; await load(); onchanged(); }} /></article>
  {/if}

  <h3>Dienste</h3>
  <table data-testid="request-items">
    <thead><tr><th class="num" title={COUNT_HINT}>#</th><th>Datum</th><th>Beginn</th><th>Ort</th><th>Notiz</th><th class="num">Betrag</th><th>bezahlt</th></tr></thead>
    <tbody>
      {#each d.items as i, k (i.service_id)}
        <tr class:muted={i.deleted} class:ahead={i.ahead} class:today={i.today}>
          <td class="num"><Count count={itemCounts[k] ?? 0} number={i.number} onclick={() => navigate("service", i.service_id)} /></td>
          <td>{i.date} {#if i.ahead}<Ahead title="Der Dienst liegt noch in der Zukunft." />{/if}{#if i.today}<Today />{/if}</td><td>{i.start_time}</td><td>{i.venue}</td>
          <td>{i.note}{#if i.deleted} <small>(gelöscht)</small>{/if}</td>
          <td class="num">{i.amount}</td><td>{i.paid ? i.paid_on || "ja" : ""}</td>
        </tr>
      {/each}
    </tbody>
    <tfoot><tr><td colspan="5"><strong>Summe</strong></td><td class="num"><strong>{d.total}</strong></td>
      <td>{d.paid_count} von {d.items.length} bezahlt</td></tr></tfoot>
  </table>
{/if}

<style>
  label.inline { display: inline-flex; gap: .5rem; align-items: center; margin: 0; }
</style>
