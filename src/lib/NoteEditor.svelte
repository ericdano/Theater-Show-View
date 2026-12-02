<script lang="ts">
  import { app, confirmAction, deleteNote, saveNote } from './store.svelte';
  import type { Note } from './types';

  let { note }: { note: Note } = $props();
  // Edit a copy; the store keeps the saved version. The editor is re-created per note ({#key}).
  // svelte-ignore state_referenced_locally
  let draft = $state<Note>({ ...note });

  async function save(e: Event) {
    e.preventDefault();
    const saved = await saveNote(draft);
    if (saved) app.editing = null;
  }

  async function remove() {
    if (draft.id && (await confirmAction('Delete this note?', 'Delete'))) {
      await deleteNote(draft.id);
      app.editing = null;
    }
  }
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div class="backdrop" onclick={(e) => e.target === e.currentTarget && (app.editing = null)}>
  <form onsubmit={save}>
    <h3>{draft.id ? 'Edit note' : 'New note'} · cue {draft.cueNumber}{draft.cueName ? ` · ${draft.cueName}` : ''}</h3>
    <label>Title <input bind:value={draft.title} placeholder="e.g. Scene 2 shift: SL wagon" /></label>
    <label>
      Note
      <textarea rows="8" bind:value={draft.body} placeholder="What crew need to know or do from this cue until the next note"></textarea>
    </label>
    <label>
      Crew act on this note
      <select bind:value={draft.trigger}>
        <option value="go">when cue {draft.cueNumber} is fired (GO)</option>
        <option value="standby">before the GO: flag it when cue {draft.cueNumber} is on standby</option>
      </select>
    </label>
    <p class="dim hint">
      The note stays up until the next note's cue. A note with no text clears the screen from its cue on.
    </p>
    <div class="row">
      {#if draft.id}<button type="button" class="danger" onclick={remove}>Delete</button>{/if}
      <span class="grow"></span>
      <button type="button" onclick={() => (app.editing = null)}>Cancel</button>
      <button class="primary" type="submit">Save</button>
    </div>
  </form>
</div>

<style>
  .backdrop { position: fixed; inset: 0; background: rgba(0, 0, 0, 0.6); display: grid; place-items: center; z-index: 10; }
  form { background: var(--bg2); border: 1px solid #3a3a3e; border-radius: 12px; padding: 18px; width: min(560px, 94vw); display: grid; gap: 12px; }
  h3 { margin: 0; font-weight: 500; }
  label { display: grid; gap: 4px; }
  .row { display: flex; gap: 8px; }
  .grow { flex: 1; }
  .hint { font-size: 13px; margin: 0; }
</style>
