<script lang="ts">
  // Personal data for the request form – kept on this device only (port of profile.html).
  import { addNote, clearNotes } from "../lib/notes.svelte";
  import { navigate } from "../lib/router.svelte";
  import ProfileEditor from "../components/ProfileEditor.svelte";
</script>

<p><button class="link" onclick={() => navigate("settings")}>← Einstellungen</button></p>
<h2>Persönliche Daten</h2>
<p class="muted">Diese Angaben stehen im Anforderungsformular. Sie werden <strong>nur auf diesem Gerät</strong> gespeichert und
  nie synchronisiert – auf jedem Gerät, auf dem Formulare erstellt werden, einmal eintragen.</p>
<ProfileEditor onsaved={(saved) => { clearNotes(); addNote("success", saved.missing.length ? `Gespeichert. Für Formulare fehlt noch: ${saved.missing.join(", ")}.` : "Persönliche Daten gespeichert."); }} />
