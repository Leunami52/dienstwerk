<script lang="ts">
  // A labelled input with hint and error message (like the 1.x form fields).
  interface Props {
    label: string;
    value: string;
    name: string;
    error?: string | undefined;
    hint?: string;
    type?: string;
    inputmode?: "text" | "numeric" | "decimal";
    placeholder?: string;
  }
  let { label, value = $bindable(), name, error, hint, type = "text", inputmode, placeholder }: Props = $props();
</script>

<label>
  {label}
  <input
    {name}
    {type}
    {inputmode}
    {placeholder}
    bind:value
    data-testid={`field-${name}`}
    aria-invalid={error ? "true" : undefined}
    aria-describedby={error || hint ? `${name}-help` : undefined}
  />
  {#if error}
    <small id={`${name}-help`} class="error">{error}</small>
  {:else if hint}
    <small id={`${name}-help`}>{hint}</small>
  {/if}
</label>
