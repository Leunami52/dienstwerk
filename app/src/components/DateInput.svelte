<script lang="ts">
  // German date field with shorthand completion and a calendar button (the web view's own date picker).
  import { isoOf, normDate } from "../lib/input";
  interface Props {
    value: string;
    name: string;
    invalid?: boolean;
    onchange?: () => void;
  }
  let { value = $bindable(), name, invalid = false, onchange }: Props = $props();
  let picker: HTMLInputElement | undefined = $state();

  function openCalendar(): void {
    if (!picker) return;
    picker.value = isoOf(value);
    try {
      picker.showPicker();
    } catch {
      picker.focus();
      picker.click();
    }
  }

  function picked(): void {
    if (!picker?.value) return;
    const [y, m, d] = picker.value.split("-");
    value = `${d}.${m}.${y}`;
    onchange?.();
  }
</script>

<span class="date-wrap">
  <input type="text" {name} bind:value inputmode="numeric" placeholder="TT.MM.JJJJ" autocomplete="off"
    data-testid={`field-${name}`} aria-invalid={invalid ? "true" : undefined}
    onchange={() => { value = normDate(value); onchange?.(); }} />
  <button type="button" class="date-btn" title="Kalender öffnen" aria-label="Kalender öffnen" onclick={openCalendar}>
    <svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true"><rect x="3" y="5" width="18" height="16" rx="2" fill="none" stroke="currentColor" stroke-width="2"/><path d="M3 10h18M8 3v4M16 3v4" stroke="currentColor" stroke-width="2" stroke-linecap="round"/></svg>
  </button>
  <input type="date" class="date-picker" tabindex="-1" aria-hidden="true" bind:this={picker} onchange={picked} />
</span>
