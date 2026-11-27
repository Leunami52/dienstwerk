<script lang="ts">
  import { dismissNote, notes } from "../lib/notes.svelte";
  import { reportError } from "../lib/errors.svelte";
</script>

<div data-testid="notes">
  {#each notes.list as n (n.id)}
    <div class={`flash flash-${n.kind}`} role={n.kind === "warning" || n.kind === "error" ? "alert" : "status"}>
      {n.text}
      {#if n.undo}
        {@const undo = n.undo}
        <button class="link" data-testid="undo"
          onclick={() => { dismissNote(n.id); undo.run().catch(reportError); }}>{undo.label}</button>
      {/if}
      <button class="link dismiss" aria-label="Hinweis schließen" onclick={() => dismissNote(n.id)}>×</button>
    </div>
  {/each}
</div>

<style>
  .dismiss { float: right; text-decoration: none; }
</style>
