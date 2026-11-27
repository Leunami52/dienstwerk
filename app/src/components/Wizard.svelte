<script lang="ts">
  // First-run wizard (ROADMAP.md C2): no command line needed to start with Dienstwerk.
  import { open } from "@tauri-apps/plugin-dialog";
  import { onMount } from "svelte";
  import { api, apiError, type FolderState, type Status } from "../lib/api";
  import CsvImport from "./CsvImport.svelte";
  import Field from "./Field.svelte";
  import ProfileEditor from "./ProfileEditor.svelte";

  interface Props {
    /** `first`: the first start; `add`: a further data set from the data-sets page. */
    mode?: "first" | "add";
    onfinish: (status: Status) => void;
    onstatus: (status: Status) => void;
    oncancel?: () => void;
  }
  let { mode = "first", onfinish, onstatus, oncancel }: Props = $props();

  type Step = "choice" | "folder" | "profile" | "import";
  let step = $state<Step>("choice");
  let isNew = $state(true);
  let status = $state<Status | null>(null);

  // folder step
  let suggested = $state("");
  let path = $state("");
  let deviceName = $state("");
  let folder = $state<FolderState>("missing");
  let replaceLocal = $state(false);
  let label = $state("");
  let testData = $state(false);
  let localMismatch = $state(false);
  let setupError = $state("");
  let busy = $state(false);

  // profile step
  let profileSaved = $state(false);

  onMount(async () => {
    try {
      const info = await api.wizardInfo();
      suggested = info.suggested_dir ?? "";
      deviceName = info.device_name;
    } catch (e) {
      setupError = apiError(e).message;
    }
  });

  function choose(newDataSet: boolean): void {
    isNew = newDataSet;
    path = newDataSet && mode === "first" ? suggested : "";
    setupError = "";
    localMismatch = false;
    step = "folder";
  }

  // hint about the chosen folder, updated while typing
  $effect(() => {
    const current = path;
    const timer = setTimeout(() => {
      api.inspectFolder(current).then((state) => (folder = state), () => undefined);
    }, 250);
    return () => clearTimeout(timer);
  });

  const folderHint = $derived.by((): { text: string; kind: "ok" | "warn" | "error" } | null => {
    if (!path.trim()) return null;
    if (folder === "not_a_folder") return { text: "Das ist kein Ordner.", kind: "error" };
    if (isNew) {
      switch (folder) {
        case "missing": return { text: "Der Ordner wird neu angelegt.", kind: "ok" };
        case "empty": return { text: "Leerer Ordner – passt.", kind: "ok" };
        case "dataset": return { text: "Hier gibt es schon einen Datenbestand. Zum Weiterarbeiten „Bestehenden öffnen“ wählen.", kind: "error" };
        default: return { text: "Der Ordner enthält andere Dateien – Dienstwerk legt seine Dateien dazu.", kind: "warn" };
      }
    }
    return folder === "dataset"
      ? { text: "Datenbestand gefunden.", kind: "ok" }
      : { text: "Hier wurde kein Datenbestand gefunden. Bei einem synchronisierten Ordner warten, bis er vollständig übertragen ist.", kind: "warn" };
  });

  async function pickFolder(): Promise<void> {
    const chosen = await open({ directory: true, defaultPath: path || suggested, title: "Datenordner wählen" });
    if (typeof chosen === "string") path = chosen;
  }

  async function setUp(): Promise<void> {
    busy = true;
    setupError = "";
    try {
      if (mode === "add") {
        status = await api.addDataset({ path, isNew, label, test: testData, replaceLocal });
        onstatus(status);
        step = "import"; // personal data belong to the device and are already set
      } else {
        status = await api.setupDataSet({ path, isNew, deviceName, replaceLocal });
        onstatus(status);
        step = "profile";
      }
    } catch (e) {
      const err = apiError(e);
      localMismatch = err.code === "local_mismatch";
      setupError = err.message;
    } finally {
      busy = false;
    }
  }

  async function finish(): Promise<void> {
    onfinish(status ?? (await api.status()));
  }
</script>

<section class="wizard" data-testid="wizard">
  {#if step === "choice"}
    {#if mode === "add"}
      <h2>Datenbestand hinzufügen</h2>
      <p>Einen weiteren Datenbestand anlegen oder öffnen – zum Beispiel zum Ausprobieren.</p>
    {:else}
      <h2>Willkommen bei Dienstwerk</h2>
      <p>Auf diesem Gerät ist noch kein Datenbestand eingerichtet. Wie möchtest du beginnen?</p>
    {/if}
    <div class="grid">
      <article>
        <h3>Neu beginnen</h3>
        <p>Einen neuen, leeren Datenbestand anlegen – zum Beispiel auf dem ersten Gerät.</p>
        <button data-testid="choose-new" onclick={() => choose(true)}>Neuen Datenbestand anlegen</button>
      </article>
      <article>
        <h3>Bestehenden öffnen</h3>
        <p>Einen Datenbestand öffnen, den es schon gibt – etwa einen Ordner, den Syncthing von einem anderen Gerät
          gebracht hat.</p>
        <button class="secondary" data-testid="choose-open" onclick={() => choose(false)}>Bestehenden öffnen</button>
      </article>
    </div>
    {#if oncancel}
      <button class="secondary outline" onclick={oncancel}>Abbrechen</button>
    {/if}
  {:else if step === "folder"}
    <h2>{isNew ? "Neuen Datenbestand anlegen" : "Bestehenden Datenbestand öffnen"}</h2>
    <p class="muted">
      {#if isNew}
        Der Datenordner enthält alle Daten. Soll er auf mehrere Geräte kommen, einen Ordner wählen, den ein
        Synchronisationsprogramm (z. B. Syncthing) überträgt.
      {:else}
        Den Ordner wählen, in dem die Datei <code>dienstwerk.sqlite</code> liegt.
      {/if}
    </p>
    <form onsubmit={(e) => { e.preventDefault(); void setUp(); }}>
      <label for="path">Datenordner</label>
      <div role="group">
        <input id="path" name="path" bind:value={path} data-testid="field-path" placeholder="/home/…/Dienstwerk" />
        <button type="button" class="secondary" onclick={pickFolder}>Auswählen …</button>
      </div>
      {#if folderHint}
        <small class={folderHint.kind === "error" ? "error field-hint" : "field-hint"} data-testid="folder-hint">{folderHint.text}</small>
      {/if}
      {#if mode === "add"}
        <Field label="Name des Datenbestands" name="label" bind:value={label}
          hint="Leer = Name des Ordners, z. B. „Orgeldienste“ oder „Test“." />
        <label>
          <input type="checkbox" bind:checked={testData} data-testid="test-data" />
          Testdaten – zum Ausprobieren; das Fenster ist dann deutlich farbig markiert
        </label>
      {:else}
        <Field label="Name dieses Geräts" name="device_name" bind:value={deviceName}
          hint="Erscheint bei Änderungen und Zusammenführungen, z. B. „Laptop“ oder „Büro“." />
      {/if}
      {#if setupError}
        <div class="banner banner-error" role="alert" data-testid="setup-error">{setupError}</div>
      {/if}
      {#if localMismatch}
        <label>
          <input type="checkbox" bind:checked={replaceLocal} data-testid="replace-local" />
          Den vorhandenen lokalen Datenbestand sichern und ersetzen
        </label>
      {/if}
      <div class="actions">
        <button type="button" class="secondary outline" onclick={() => (step = "choice")}>Zurück</button>
        <button type="submit" disabled={busy || folderHint?.kind === "error"} aria-busy={busy} data-testid="setup">
          {isNew ? "Anlegen" : "Öffnen"}
        </button>
      </div>
    </form>
  {:else if step === "profile"}
    <h2>Persönliche Daten (optional)</h2>
    <p class="muted">Für das Anforderungsformular. Werden <strong>nur auf diesem Gerät</strong> gespeichert und nie
      synchronisiert. Kann jederzeit später in den Einstellungen ergänzt werden.</p>
    <ProfileEditor onsaved={(saved) => { profileSaved = true; if (saved.warnings.length === 0) step = "import"; }}>
      <button type="button" class="secondary outline" data-testid="skip-profile" onclick={() => (step = "import")}>
        {profileSaved ? "Weiter" : "Überspringen"}
      </button>
    </ProfileEditor>
  {:else if step === "import"}
    <h2>Papieraufzeichnungen übernehmen (optional)</h2>
    <p class="muted">Bisherige Dienste aus einer CSV-Datei übernehmen – die Vorlage und die Anleitung gibt es in der
      Hilfe. Es wird erst geprüft; gespeichert wird nur, wenn alles passt.</p>
    <CsvImport onimported={async () => { status = await api.status(); }}>
      {#snippet extra()}
        <button type="button" class="secondary outline" data-testid="skip-import" onclick={finish}>Überspringen</button>
      {/snippet}
      {#snippet done()}
        <button data-testid="finish" onclick={finish}>Fertig</button>
      {/snippet}
    </CsvImport>
  {/if}
</section>

<style>
  .wizard { max-width: 48rem; margin: 1.5rem auto; }
  .actions { display: flex; gap: 1rem; justify-content: flex-end; margin-top: 1rem; }
  .actions button { width: auto; }
  .field-hint { display: block; margin: -0.5rem 0 var(--pico-spacing); }
</style>
