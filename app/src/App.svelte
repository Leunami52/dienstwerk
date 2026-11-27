<script lang="ts">
  import { onMount } from "svelte";
  import { api, type AppInfo, type Status } from "./lib/api";
  import { dismissErrors, errors, reportError } from "./lib/errors.svelte";
  import { navigate, route } from "./lib/router.svelte";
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
  import Notes from "./components/Notes.svelte";
  import { addNote } from "./lib/notes.svelte";

  let info = $state<AppInfo | null>(null);
  let status = $state<Status | null>(null);
  // shown on the first start, and kept until its last step even after the data set exists
  let wizard = $state(false);

  const testData = $derived(status?.dataset?.test ?? false);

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
    api.appInfo().then((i) => (info = i), reportError);
    void refresh();
  });
</script>

<header class="container" class:test-data={testData}>
  <nav>
    <ul>
      <li><button class="link brand" onclick={() => navigate("services")}><strong>Dienstwerk</strong></button></li>
      {#if status?.dataset}<li class="muted dataset-name" data-testid="dataset-label">{status.dataset.label}</li>{/if}
      {#if testData}<li><span class="badge badge-test" data-testid="test-badge">Testdaten</span></li>{/if}
    </ul>
    {#if !wizard && status && status.state !== "not_configured"}
      <ul>
        {#if status.state === "ready"}
          <li><button class="link" aria-current={route.page === "services" || route.page === "service" ? "page" : undefined}
            onclick={() => navigate("services")} data-testid="nav-services">Dienste</button></li>
          <li><button class="link" aria-current={route.page.startsWith("request") ? "page" : undefined}
            onclick={() => navigate("requests")} data-testid="nav-requests">Anforderungen</button></li>
          <li><button class="link" aria-current={route.page.startsWith("payment") ? "page" : undefined}
            onclick={() => navigate("payments")} data-testid="nav-payments">Zahlungen</button></li>
          <li><button class="link" aria-current={["catalog", "venue", "payer"].includes(route.page) ? "page" : undefined}
            onclick={() => navigate("catalog")} data-testid="nav-catalog">Orte &amp; Zahler</button></li>
        {/if}
        <li>
          <button class="link" aria-current={route.page === "datasets" ? "page" : undefined}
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
        <Requests />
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
  </small>
</footer>
