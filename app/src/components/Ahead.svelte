<script lang="ts">
  // Marks what is in advance (service not held, time frame not over, payment still to come). Derived from the
  // dates on every load, so the mark disappears by itself.
  interface Props { title: string; testid?: string }
  let { title, testid = "ahead" }: Props = $props();
</script>

<span class="badge st-ahead" {title} data-testid={testid}>im Voraus</span>
