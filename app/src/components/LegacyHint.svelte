<script lang="ts">
  // Dienstwerk 1.x is still set up on this device (ROADMAP F1): 2.0 has taken over its settings and data – offer
  // to remove the old menu entry, and say how to remove the old program.
  import { api, type LegacyInfo } from "../lib/api";
  import { reportError } from "../lib/errors.svelte";
  import { addNote } from "../lib/notes.svelte";

  interface Props { legacy: LegacyInfo; onchanged: () => void }
  let { legacy, onchanged }: Props = $props();

  async function removeLauncher(): Promise<void> {
    try {
      const note = await api.removeLegacyLauncher();
      addNote("success", note.text);
      onchanged();
    } catch (e) {
      reportError(e);
    }
  }
  async function dismiss(): Promise<void> {
    try {
      await api.dismissLegacyHint();
      onchanged();
    } catch (e) {
      reportError(e);
    }
  }
</script>

<div class="banner banner-info legacy" role="status" data-testid="legacy-hint">
  <strong>Dienstwerk 1 ist auf diesem Gerät noch eingerichtet.</strong> Dienstwerk 2 hat seine Einstellungen und
  Daten übernommen – das alte Programm wird nicht mehr gebraucht.
  <ul>
    {#if legacy.launcher}
      <li>Im Menü steht noch der alte Starter.
        <button class="link" onclick={removeLauncher} data-testid="remove-legacy-launcher">Alten Starter entfernen</button></li>
    {/if}
    {#if legacy.uv_tool}
      <li>Das alte Programm entfernen – im Terminal: <code>uv tool uninstall dienstwerk</code>
        <small>(bis dahin startet der Befehl <code>dienstwerk</code> im Terminal noch die alte Version)</small></li>
    {/if}
  </ul>
  <button class="link" onclick={dismiss} data-testid="dismiss-legacy-hint">Nicht mehr anzeigen</button>
</div>

<style>
  .legacy ul { margin: .4rem 0; }
  .legacy li { margin-bottom: .2rem; }
  .legacy button.link { margin-left: .3rem; }
</style>
