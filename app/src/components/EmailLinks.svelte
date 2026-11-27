<script lang="ts">
  // E-mail addresses (comma-separated) as links that open the mail program.
  import { mailtoUrl, openMail } from "../lib/files";
  interface Props { addresses: string }
  let { addresses }: Props = $props();
  const list = $derived(addresses.split(",").map((a) => a.trim()).filter(Boolean));
</script>

{#each list as address, i (address)}{i ? ", " : ""}<a href={mailtoUrl(address)} data-testid="email-link"
    onclick={(e) => { e.preventDefault(); void openMail(mailtoUrl(address)); }}>{address}</a>{/each}
