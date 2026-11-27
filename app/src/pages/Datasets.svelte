<script lang="ts">
  // Data sets on this device (ROADMAP.md C3): open, rename, mark as test data, remove from the list, add.
  import { onMount } from "svelte";
  import { api, apiError, type DatasetInfo, type Status } from "../lib/api";
  import { localTime } from "../lib/format";
  import { navigate } from "../lib/router.svelte";
  import Wizard from "../components/Wizard.svelte";

  interface Props {
    status: Status | null;
    onstatus: (status: Status) => void;
  }
  let { status, onstatus }: Props = $props();

  let list = $state<DatasetInfo[]>([]);
  let error = $state("");
  let editing = $state<string | null>(null);
  let editLabel = $state("");
  let editTest = $state(false);
  let confirmRemove = $state<string | null>(null);
  let adding = $state(false);
  let busy = $state(false);

  const current = $derived(status?.dataset?.key ?? null);

  async function load(): Promise<void> {
    try {
      list = await api.listDatasets();
    } catch (e) {
      error = apiError(e).message;
    }
  }

  onMount(load);

  async function open(key: string): Promise<void> {
    busy = true;
    error = "";
    try {
      onstatus(await api.switchDataset(key));
      await load();
      navigate("services");
    } catch (e) {
      error = apiError(e).message;
    } finally {
      busy = false;
    }
  }

  function edit(d: DatasetInfo): void {
    editing = d.key;
    editLabel = d.label;
    editTest = d.test;
  }

  async function save(key: string): Promise<void> {
    try {
      onstatus(await api.updateDataset(key, editLabel, editTest));
      editing = null;
      await load();
    } catch (e) {
      const err = apiError(e);
      error = err.fields["label"] ?? err.message;
    }
  }

  async function remove(key: string): Promise<void> {
    try {
      list = await api.removeDataset(key);
      confirmRemove = null;
    } catch (e) {
      error = apiError(e).message;
    }
  }

  async function added(next: Status): Promise<void> {
    adding = false;
    onstatus(next);
    await load();
    navigate("services");
  }
</script>

{#if adding}
  <Wizard mode="add" onstatus={onstatus} onfinish={added} oncancel={() => (adding = false)} />
{:else}
  <h2>Datenbestände</h2>
  <p class="muted">Jeder Datenbestand hat seinen eigenen Datenordner. Aus der Liste entfernen löscht keine Daten –
    der Ordner bleibt, wie er ist.</p>
  {#if error}
    <div class="banner banner-error" role="alert" data-testid="datasets-error">{error}</div>
  {/if}
  <table data-testid="datasets">
    <thead>
      <tr><th>Name</th><th>Datenordner</th><th>Zuletzt verwendet</th><th></th></tr>
    </thead>
    <tbody>
      {#each list as d (d.key)}
        <tr data-testid={`dataset-${d.label}`}>
          <td>
            {#if editing === d.key}
              <input bind:value={editLabel} aria-label="Name" data-testid="edit-label" />
              <label><input type="checkbox" bind:checked={editTest} data-testid="edit-test" /> Testdaten</label>
            {:else}
              <strong>{d.label}</strong>
              {#if d.test}<span class="badge badge-test">Testdaten</span>{/if}
              {#if d.key === current}<span class="badge">geöffnet</span>{/if}
              {#if d.main}<br /><small class="muted">Hauptdatenbestand (auch für Dienstwerk 1.x und die Kommandozeile)</small>{/if}
            {/if}
          </td>
          <td><code>{d.data_dir}</code>{#if !d.available}<br /><small class="error">Ordner nicht erreichbar</small>{/if}</td>
          <td class="nowrap">{localTime(d.last_used)}</td>
          <td class="nowrap row-actions">
            {#if editing === d.key}
              <button class="link" onclick={() => save(d.key)} data-testid="save-dataset">Speichern</button>
              <button class="link" onclick={() => (editing = null)}>Abbrechen</button>
            {:else if confirmRemove === d.key}
              <span>Aus der Liste entfernen?</span>
              <button class="link" onclick={() => remove(d.key)} data-testid="confirm-remove">Ja, entfernen</button>
              <button class="link" onclick={() => (confirmRemove = null)}>Nein</button>
            {:else}
              {#if d.key !== current}
                <button class="link" disabled={busy} onclick={() => open(d.key)} data-testid="open-dataset">Öffnen</button>
              {/if}
              <button class="link" onclick={() => edit(d)} data-testid="edit-dataset">Bearbeiten</button>
              {#if !d.main && d.key !== current}
                <button class="link" onclick={() => (confirmRemove = d.key)} data-testid="remove-dataset">Entfernen</button>
              {/if}
            {/if}
          </td>
        </tr>
      {/each}
    </tbody>
  </table>
  <button onclick={() => (adding = true)} data-testid="add-dataset">Datenbestand hinzufügen …</button>
{/if}

<style>
  .row-actions button.link { display: inline-block; width: auto; margin: 0 .75rem 0 0; vertical-align: baseline; }
  td input { margin-bottom: .25rem; }
</style>
