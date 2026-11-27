<script lang="ts">
  // A running count; the fixed number on hover (decision D4).
  interface Props {
    count: number;
    /** The fixed number (null: not saved yet; left out: the list has none, e.g. payments). */
    number?: number | null;
    /** Makes the count a link (e.g. to the detail page). */
    onclick?: () => void;
    testid?: string;
  }
  let { count, number, onclick, testid }: Props = $props();
  const title = $derived(number === undefined ? undefined : number === null ? "noch keine feste Nr." : `Nr. ${number}`);
</script>

{#if onclick}
  <button class="link count" {title} {onclick} data-number={number} data-testid={testid}>{count}</button>
{:else}
  <span class="count" {title} data-number={number} data-testid={testid}>{count}</span>
{/if}
