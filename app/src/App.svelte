<script lang="ts">
  import { onMount } from "svelte";
  import { api, type AppInfo, type Status } from "./lib/api";
  import { dismissErrors, errors, reportError } from "./lib/errors.svelte";
  import { navigate, newService, route, type Page } from "./lib/router.svelte";
  import { actionFor, applyZoom, helpSection, nextZoom, savedZoom, type Action } from "./lib/shortcuts";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import Wizard from "./components/Wizard.svelte";
  import Datasets from "./pages/Datasets.svelte";
  import ServiceEdit from "./pages/ServiceEdit.svelte";
  import Services from "./pages/Services.svelte";
  import Trash from "./pages/Trash.svelte";
  import Catalog from "./pages/Catalog.svelte";
  import PayerEdit from "./pages/PayerEdit.svelte";
  import VenueEdit from "./pages/VenueEdit.svelte";
  import Requests from "./pages/Requests.svelte";
  import RequestDetail from "./pages/RequestDetail.svelte";
  import RequestNew from "./pages/RequestNew.svelte";
  import Payments from "./pages/Payments.svelte";
  import PaymentNew from "./pages/PaymentNew.svelte";
  import PaymentEdit from "./pages/PaymentEdit.svelte";
  import Overview from "./pages/Overview.svelte";
  import Settings from "./pages/Settings.svelte";
  import Profile from "./pages/Profile.svelte";
  import Sync from "./pages/Sync.svelte";
  import Checkouts from "./pages/Checkouts.svelte";
  import CheckoutDetail from "./pages/CheckoutDetail.svelte";
  import Import from "./pages/Import.svelte";
  import Help from "./pages/Help.svelte";
  import Notes from "./components/Notes.svelte";
  import QuarterBanners from "./components/QuarterBanners.svelte";
  import LegacyHint from "./components/LegacyHint.svelte";
  import { addNote, clearNotes, notes } from "./lib/notes.svelte";
  import { openLink } from "./lib/files";
  import { newerRelease } from "./lib/update";
  import type { UndoState } from "./lib/generated/UndoState";

  let info = $state<AppInfo | null>(null);
  let status = $state<Status | null>(null);
  // shown on the first start, and kept until its last step even after the data set exists
  let wizard = $state(false);

  const testData = $derived(status?.dataset?.test ?? false);
  // "Mehr" menu
  let moreOpen = $state(false);
  const MORE: [Page, string][] = [
    ["checkouts", "Check-outs"], ["import", "Import & Wiederherstellen"], ["settings", "Einstellungen"],
    ["profile", "Persönliche Daten"], ["sync", "Synchronisation"], ["help", "Hilfe"],
  ];
  // ---------------------------------------------------------------- keyboard (Help → Tastenkürzel)
  let zoom = savedZoom();
  function inTextField(el: Element | null): boolean {
    if (!(el instanceof HTMLElement)) return false;
    if (el.isContentEditable || el instanceof HTMLTextAreaElement) return true;
    return el instanceof HTMLInputElement && !["checkbox", "radio", "button", "submit"].includes(el.type);
  }
  async function toggleFullscreen(): Promise<void> {
    const win = getCurrentWindow();
    await win.setFullscreen(!(await win.isFullscreen()));
  }
  /** The form to save: the one with the cursor, else the page's first form. */
  function saveForm(): void {
    const active = document.activeElement;
    const form = (active instanceof HTMLElement ? active.closest("form") : null) ?? document.querySelector("main form");
    if (active instanceof HTMLElement) active.dispatchEvent(new Event("change", { bubbles: true }));
    form?.requestSubmit();
  }
  function run(action: Action): boolean {
    const ready = status?.state === "ready" && !wizard;
    switch (action.kind) {
      case "fullscreen": void toggleFullscreen().catch(reportError); return true;
      case "zoom": zoom = nextZoom(zoom, action.step); applyZoom(zoom); return true;
      case "help": navigate("help", helpSection(route.page)); return true;
      case "cancel": {
        if (moreOpen) { moreOpen = false; return true; }
        const buttons = [...document.querySelectorAll<HTMLElement>("[data-shortcut=cancel]")];
        buttons.at(-1)?.click();
        return buttons.length > 0;
      }
      case "go": if (ready) navigate(action.page); return ready;
      case "new-service": if (ready) newService(); return ready;
      case "save": saveForm(); return true;
      case "search": {
        const field = document.querySelector<HTMLInputElement>("main input[type=search]");
        field?.focus();
        field?.select();
        return true;
      }
      case "undo": if (ready) void undoRedo(false); return ready;
      case "redo": if (ready) void undoRedo(true); return ready;
    }
  }

  // ---------------------------------------------------------------- undo / redo (this session's changes)
  let history = $state<UndoState>({ undo: null, redo: null });
  async function refreshHistory(): Promise<void> {
    history = await api.undoState().catch(() => ({ undo: null, redo: null }));
  }
  // every change ends with a note (or a new page): then ask what could be undone now
  $effect(() => {
    void notes.list.length;
    void route.page;
    void route.version;
    if (status?.state === "ready") void refreshHistory();
  });
  let busy = false;
  async function undoRedo(redo: boolean): Promise<void> {
    if (busy) return;
    busy = true;
    try {
      const note = await (redo ? api.redo() : api.undo());
      clearNotes();
      reload();
      takeStatus(await api.status());
      const again = note.kind === "info" ? { label: redo ? "Rückgängig" : "Wiederholen", run: () => undoRedo(!redo) } : undefined;
      addNote(note.kind === "info" ? "info" : "warning", note.text, again);
    } catch (e) {
      reportError(e);
    } finally {
      busy = false;
      await refreshHistory();
    }
  }
  function onKey(e: KeyboardEvent): void {
    if (e.defaultPrevented || (e.repeat && e.key !== "F11")) return;
    const action = actionFor(e, inTextField(document.activeElement));
    if (action && run(action)) e.preventDefault();
  }

  /** Optional (Einstellungen → Neue Versionen, off by default): ask GitHub once per start. */
  async function announceUpdate(current: string): Promise<void> {
    try {
      if (!(await api.getUpdateCheck())) return;
      const found = await newerRelease(current);
      if (found) addNote("info", `Dienstwerk ${found.version} ist erschienen.`, { label: "Ansehen", run: () => openLink(found.url) });
    } catch {
      // offline: no notice
    }
  }

  function go(page: Page): void {
    moreOpen = false;
    navigate(page);
  }

  // Coming back to the window: take over changes from other devices (at most every 15 s).
  let changedElsewhere = $state(false);
  let lastAuto = 0;
  async function autoSync(): Promise<void> {
    if (status?.state !== "ready" || Date.now() - lastAuto < 15000) return;
    lastAuto = Date.now();
    try {
      if (await api.autoSync()) changedElsewhere = true;
      takeStatus(await api.status());
    } catch {
      // read-only or offline: the status banners say so
    }
  }
  function reload(): void {
    changedElsewhere = false;
    route.version += 1;
  }

  function takeStatus(next: Status): void {
    status = next;
    for (const m of next.messages) addNote("info", m);
  }

  async function refresh(): Promise<void> {
    try {
      takeStatus(await api.status());
      if (status?.state === "not_configured") wizard = true;
    } catch (e) {
      reportError(e);
    }
  }

  async function syncNow(): Promise<void> {
    try {
      takeStatus(await api.syncNow());
    } catch (e) {
      reportError(e);
    }
  }

  onMount(() => {
    api.appInfo().then((i) => {
      info = i;
      void announceUpdate(i.version);
    }, reportError);
    void refresh();
    lastAuto = Date.now();
    const onFocus = () => void autoSync();
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  });
</script>

<svelte:window onkeydown={onKey} />

<header class="container" class:test-data={testData}>
  <nav>
    <ul>
      <li><button class="link brand" onclick={() => navigate("services")}><strong>Dienstwerk</strong></button></li>
      {#if status?.dataset}<li class="muted dataset-name" data-testid="dataset-label">{status.dataset.label}</li>{/if}
      {#if testData}<li><span class="badge badge-test" data-testid="test-badge">Testdaten</span></li>{/if}
      {#if !wizard && status?.state === "ready"}
        <li class="undo-redo">
          <button class="nav-btn icon" disabled={!history.undo} onclick={() => undoRedo(false)} data-testid="undo-btn"
            aria-label="Rückgängig" title={history.undo ? `Rückgängig: ${history.undo} (Strg+Z)` : "Nichts rückgängig zu machen"}>↶</button>
          <button class="nav-btn icon" disabled={!history.redo} onclick={() => undoRedo(true)} data-testid="redo-btn"
            aria-label="Wiederherstellen" title={history.redo ? `Wiederherstellen: ${history.redo} (Strg+Y)` : "Nichts zu wiederholen"}>↷</button>
        </li>
      {/if}
    </ul>
    {#if !wizard && status && status.state !== "not_configured"}
      <ul>
        {#if status.state === "ready"}
          <li><button class="nav-btn" aria-current={route.page === "overview" ? "page" : undefined}
            onclick={() => navigate("overview")} data-testid="nav-overview">Übersicht</button></li>
          <li><button class="nav-btn" aria-current={route.page === "services" || route.page === "service" ? "page" : undefined}
            onclick={() => navigate("services")} data-testid="nav-services">Dienste</button></li>
          <li><button class="nav-btn" aria-current={route.page.startsWith("request") ? "page" : undefined}
            onclick={() => navigate("requests")} data-testid="nav-requests">Anforderungen</button></li>
          <li><button class="nav-btn" aria-current={route.page.startsWith("payment") ? "page" : undefined}
            onclick={() => navigate("payments")} data-testid="nav-payments">Zahlungen</button></li>
          <li><button class="nav-btn" aria-current={["catalog", "venue", "payer"].includes(route.page) ? "page" : undefined}
            onclick={() => navigate("catalog")} data-testid="nav-catalog">Orte &amp; Zahler</button></li>
          <li>
            <details class="dropdown" bind:open={moreOpen}>
              <summary class="nav-btn" data-testid="nav-more" aria-current={MORE.some(([p]) => p === route.page) || route.page === "checkout" ? "page" : undefined}>Mehr</summary>
              <ul dir="rtl">
                {#each MORE as [page, label] (page)}
                  <li><button class="link" dir="ltr" onclick={() => go(page)} data-testid={`nav-${page}`}>{label}</button></li>
                {/each}
              </ul>
            </details>
          </li>
        {/if}
        <li>
          <button class="nav-btn" aria-current={route.page === "datasets" ? "page" : undefined}
            onclick={() => navigate("datasets")} data-testid="nav-datasets">
            Datenbestände ▾
          </button>
        </li>
      </ul>
    {/if}
  </nav>
</header>

<main class="container">
  {#each errors.list as text (text)}
    <div class="banner banner-error" role="alert">
      {text}<button class="link" onclick={dismissErrors}>Schließen</button>
    </div>
  {/each}

  {#if wizard}
    <Wizard onstatus={takeStatus} onfinish={(s) => { takeStatus(s); wizard = false; }} />
  {:else if route.page === "help"}
    {#key route.version}<Help section={route.id} />{/key}
  {:else if route.page === "datasets" && status && status.state !== "not_configured"}
    <Datasets {status} onstatus={takeStatus} />
  {:else if status?.state === "ready"}
    {#if status.read_only}
      <div class="banner banner-error" role="alert">
        Nur-Lese-Modus: Ein anderes Gerät verwendet eine neuere Programmversion. Bitte Dienstwerk aktualisieren.
      </div>
    {/if}
    {#if !status.data_dir_available}
      <div class="banner banner-warning" role="status">
        Der Datenordner {status.data_dir} ist nicht erreichbar. Änderungen werden lokal gespeichert und später übertragen.
      </div>
    {:else if status.dirty}
      <div class="banner banner-warning" role="status">
        Es gibt noch nicht übertragene Änderungen.<button class="link" onclick={syncNow}>Jetzt synchronisieren</button>
      </div>
    {/if}
    {#if status.merge_notices > 0}
      <div class="banner banner-info" role="status">
        Beim Zusammenführen von Änderungen anderer Geräte gab es {status.merge_notices} Hinweis(e).
        <button class="link" onclick={() => navigate("sync")}>Ansehen</button>
      </div>
    {/if}
    {#if status.legacy}<LegacyHint legacy={status.legacy} onchanged={refresh} />{/if}
    {#if status.quarter}<QuarterBanners quarter={status.quarter} />{/if}
    {#if changedElsewhere}
      <div class="banner banner-info" role="status" data-testid="changed-elsewhere">
        Auf einem anderen Gerät wurde etwas geändert.<button class="link" onclick={reload}>Neu laden</button>
        <small class="muted">(nicht gespeicherte Eingaben gehen verloren)</small>
      </div>
    {/if}
    <Notes />
    {#key `${status.dataset?.key}-${route.version}`}
      {#if route.page === "service" && route.id}
        <ServiceEdit id={route.id} onchanged={refresh} />
      {:else if route.page === "trash"}
        <Trash onchanged={refresh} />
      {:else if route.page === "catalog"}
        <Catalog />
      {:else if route.page === "venue" && route.id}
        <VenueEdit id={route.id} onchanged={refresh} />
      {:else if route.page === "payer" && route.id}
        <PayerEdit id={route.id} />
      {:else if route.page === "requests"}
        <Requests onchanged={refresh} />
      {:else if route.page === "request" && route.id}
        <RequestDetail id={route.id} onchanged={refresh} />
      {:else if route.page === "request-new"}
        <RequestNew quarter={route.id} onchanged={refresh} />
      {:else if route.page === "payments"}
        <Payments />
      {:else if route.page === "payment" && route.id}
        <PaymentEdit id={route.id} onchanged={refresh} />
      {:else if route.page === "payment-new"}
        <PaymentNew requestId={route.id} onchanged={refresh} />
      {:else if route.page === "overview"}
        <Overview onchanged={refresh} />
      {:else if route.page === "settings"}
        <Settings />
      {:else if route.page === "profile"}
        <Profile />
      {:else if route.page === "sync"}
        <Sync {status} onstatus={takeStatus} />
      {:else if route.page === "checkouts"}
        <Checkouts onchanged={refresh} />
      {:else if route.page === "checkout" && route.id}
        <CheckoutDetail id={route.id} />
      {:else if route.page === "import"}
        <Import onchanged={refresh} />
      {:else}
        <Services onchanged={refresh} />
      {/if}
    {/key}
  {:else if status?.state === "failed"}
    <div class="banner banner-error" role="alert" data-testid="open-failed">
      Der Datenbestand {status.dataset ? `„${status.dataset.label}“ ` : ""}konnte nicht geöffnet werden: {status.error}
      <button class="link" onclick={() => navigate("datasets")}>Anderen Datenbestand öffnen</button>
    </div>
  {:else}
    <p aria-busy="true">Wird geöffnet …</p>
  {/if}
</main>

<footer class="container">
  <small>
    Dienstwerk {info?.version ?? ""} (Schema {info?.schema_version ?? ""})
    {#if status?.device}· Gerät: {status.device}{/if}
    {#if status?.data_dir}· Datenordner: {status.data_dir}{/if}
    {#if !wizard}· <button class="link" onclick={() => navigate("help")} data-testid="footer-help">Hilfe</button>
      · <button class="link" onclick={() => navigate("help", "ueber")} data-testid="footer-license">Lizenz: GPLv3</button>{/if}
  </small>
</footer>
