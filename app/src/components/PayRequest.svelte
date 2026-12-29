<script lang="ts">
  // Mark a whole request as paid: today, or on the day entered here (one payment for all its unpaid services).
  import { onMount } from "svelte";
  import { api, apiError } from "../lib/api";
  import { addNote, addNotes, clearNotes } from "../lib/notes.svelte";
  import { navigate } from "../lib/router.svelte";
  import DateInput from "./DateInput.svelte";

  interface Props {
    id: string;
    number: number;
    /** Services not paid yet, and their sum. */
    count: number;
    sum: string;
    /** After the payment was recorded, and after it was taken back. */
    onpaid: () => Promise<void>;
    oncancel: () => void;
  }
  let { id, number, count, sum, onpaid, oncancel }: Props = $props();

  const now = new Date();
  const two = (n: number): string => String(n).padStart(2, "0");
  let day = $state(`${two(now.getDate())}.${two(now.getMonth() + 1)}.${now.getFullYear()}`);
  let error = $state("");
  let busy = $state(false);
  let form: HTMLFormElement | undefined = $state();
  onMount(() => form?.querySelector("input")?.select());

  async function save(): Promise<void> {
    busy = true;
    error = "";
    try {
      const done = await api.payRequest(id, day);
      const [first, ...more] = done.notes;
      clearNotes();
      if (first) {
        addNote("success", first.text, {
          label: "Rückgängig",
          run: async () => { addNotes([await api.deletePayment(done.payment_id)]); await onpaid(); },
        });
      }
      addNotes(more);
      await onpaid();
    } catch (e) {
      const err = apiError(e);
      error = err.fields["received_on"] ?? err.message;
    } finally {
      busy = false;
    }
  }
</script>

<form class="pay-request" bind:this={form} onsubmit={(e) => { e.preventDefault(); void save(); }} data-testid="pay-request">
  <span><strong>Nr. {number} als bezahlt erfassen:</strong> {sum} für {count} Dienst{count === 1 ? "" : "e"}, erhalten am</span>
  <DateInput name="paid_on" bind:value={day} invalid={!!error} />
  <button type="submit" disabled={busy} data-testid="pay-request-save">Als bezahlt erfassen</button>
  <button type="button" class="outline secondary" data-shortcut="cancel" onclick={oncancel}>Abbrechen</button>
  <button type="button" class="link" onclick={() => navigate("payment-new", id)} data-testid="pay-request-more">Anderer Betrag oder nur einzelne Dienste …</button>
  {#if error}<small class="error" data-testid="pay-request-error">{error}</small>{/if}
</form>

<style>
  .pay-request { display: flex; flex-wrap: wrap; gap: .5rem .8rem; align-items: center; margin: 0; padding: .4rem 0; }
  .pay-request button[type="submit"], .pay-request button.outline { width: auto; margin: 0; padding: .35rem .9rem; }
  .pay-request button.link { margin: 0; }
</style>
