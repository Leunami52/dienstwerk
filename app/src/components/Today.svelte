<script lang="ts">
  // Marks what concerns today (one colour for all); entered in advance → also dashed and said so.
  interface Props { ahead?: boolean; what?: string }
  let { ahead = false, what = "erfasst" }: Props = $props();
  const title = $derived(ahead ? `Betrifft heute – war im Voraus ${what}. Ist es wirklich so eingetreten?` : "Betrifft heute.");
</script>

<span class="badge st-today" class:was-ahead={ahead} {title} data-testid="today">{ahead ? `heute · im Voraus ${what}` : "heute"}</span>
