<script lang="ts">
  // E-mail to the payer about one or more requests (ROADMAP D-3): recipient, subject (from the presets) and
  // text, all editable; then the mail program takes over. Forms are attached there by hand (decision D8).
  import { onMount } from "svelte";
  import { api, type MailDraft } from "../lib/api";
  import { reportError } from "../lib/errors.svelte";
  import { mailtoUrl, openMail, showInFolder } from "../lib/files";
  import { navigate } from "../lib/router.svelte";

  interface Props {
    requestIds: string[];
    onclose: () => void;
  }
  let { requestIds, onclose }: Props = $props();
  let draft = $state<MailDraft | null>(null);
  let to = $state("");
  let subject = $state("");
  let body = $state("");

  onMount(async () => {
    try {
      const d = await api.mailDraft(requestIds);
      draft = d;
      to = d.to;
      subject = d.subject;
      body = d.body;
    } catch (e) {
      reportError(e);
      onclose();
    }
  });

  async function write(): Promise<void> {
    await openMail(mailtoUrl(to, subject, body));
  }
</script>

<dialog open data-testid="mail-dialog">
  <article>
    <header>
      <button class="link close-x" aria-label="Schließen" data-shortcut="cancel" onclick={onclose}>×</button>
      <strong>E-Mail an {draft?.payer_short ?? "den Zahler"}</strong>
    </header>
    {#if draft}
      {@const d = draft}
      {#if !d.to}
        <div class="banner banner-warning" data-testid="mail-no-address">
          Für {d.payer_short} ist keine E-Mail-Adresse gespeichert.
          <button class="link" onclick={() => { onclose(); navigate("payer", d.payer_id); }}>Unter Orte &amp; Zahler eintragen</button>
        </div>
      {/if}
      <label>An
        <input bind:value={to} placeholder="pfarre@beispiel.at" data-testid="mail-to" />
      </label>
      <label>Betreff
        <input bind:value={subject} data-testid="mail-subject" />
      </label>
      {#if d.subjects.length > 1}
        <div class="presets" data-testid="mail-presets">
          <small class="muted">Vorlagen:</small>
          {#each d.subjects as s (s)}
            <button type="button" class="link" class:chosen={s === subject} onclick={() => (subject = s)}>{s}</button>
          {/each}
        </div>
      {/if}
      <label>Text
        <textarea bind:value={body} rows="7" data-testid="mail-body"></textarea>
      </label>
      <p class="muted"><small>Die Formulare im E-Mail-Programm anhängen – am einfachsten aus dem Ordner hineinziehen.
        Vorlagen und Text lassen sich unter <em>Mehr → Einstellungen</em> anpassen.</small></p>
      <footer>
        {#if d.files[0]}
          {@const file = d.files[0]}
          <button class="secondary" onclick={() => showInFolder(file)} data-testid="mail-folder">Ordner mit den Formularen öffnen</button>
        {/if}
        <button onclick={write} disabled={!to.trim()} data-testid="mail-write">E-Mail-Programm öffnen</button>
      </footer>
    {:else}
      <p aria-busy="true">Wird vorbereitet …</p>
    {/if}
  </article>
</dialog>

<style>
  .close-x { float: right; text-decoration: none; font-size: 1.3rem; line-height: 1; }
  .presets { display: flex; flex-wrap: wrap; gap: .2rem .9rem; align-items: baseline; margin: -.4rem 0 .8rem; }
  .presets button { font-size: .85rem; }
  .presets .chosen { font-weight: 600; text-decoration: none; }
  footer { display: flex; gap: .8rem; justify-content: flex-end; flex-wrap: wrap; }
  footer button { width: auto; margin: 0; }
</style>
