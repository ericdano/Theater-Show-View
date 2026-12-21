<script lang="ts">
  import { app, confirmAction, deleteNote, formatCueTime, parseCueTime, saveNote, scopeHasTimes } from './store.svelte';
  import type { Note } from './types';

  let { note }: { note: Note } = $props();
  // Edit a copy; the store keeps the saved version. The editor is re-created per note ({#key}).
  // svelte-ignore state_referenced_locally
  let draft = $state<Note>({ ...note });
  // svelte-ignore state_referenced_locally
  let atText = $state(formatCueTime(note.at));
  const hasTimes = $derived(scopeHasTimes(draft.scope));
  /** A Stage Crew cue in the script (no device). */
  const crewCue = $derived(draft.scope === 'script');
  const cueText = $derived(crewCue ? `crew cue ${draft.cueNumber || draft.cueName}` : `cue ${draft.cueNumber}`);
  const at = $derived(parseCueTime(atText));
  /** Other notes on this cue. */
  const siblings = $derived(app.notes.filter((n) => n.scope === draft.scope && n.cueId === draft.cueId && n.id !== draft.id));

  async function save(e: Event) {
    e.preventDefault();
    if (at === undefined) return;
    const saved = await saveNote({ ...draft, at: hasTimes ? at : null });
    if (saved) app.editing = null;
  }

  /** Start another note on the same cue (e.g. one later in the cue). */
  function another() {
    app.editing = { ...draft, id: '', title: '', body: '', at: null, updatedAt: 0 };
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
    <h3>{draft.id ? 'Edit note' : 'New note'} · {cueText}{draft.cueName && draft.cueNumber ? ` · ${draft.cueName}` : ''}</h3>
    {#if siblings.length}
      <p class="dim hint">
        Also on this cue: {siblings.map((n) => (n.at ? formatCueTime(n.at) + ' in' : 'at the GO') + (n.title ? ` (${n.title})` : '')).join(', ')}
      </p>
    {/if}
    <label>Title <input bind:value={draft.title} placeholder="e.g. Scene 2 shift: SL wagon" /></label>
    <label>
      Note
      <textarea rows="8" bind:value={draft.body} placeholder="What crew need to know or do from this cue until the next note"></textarea>
    </label>
    <label>
      Crew act on this note
      <select bind:value={draft.trigger}>
        {#if crewCue}
          <option value="go">when the show reaches {cueText} in the script</option>
          <option value="standby">before that: flag it when {cueText} is next</option>
        {:else}
          <option value="go">when cue {draft.cueNumber} is fired (GO)</option>
          <option value="standby">before the GO: flag it when cue {draft.cueNumber} is on standby</option>
        {/if}
      </select>
    </label>
    {#if hasTimes}
      <label>
        Time into the cue
        <span class="atrow">
          <input bind:value={atText} placeholder="at the GO" size="8" inputmode="decimal" aria-invalid={at === undefined} />
          <span class="dim">{at === undefined ? 'Use m:ss, like 1:23 or 1:23.5' : at ? `goes up ${formatCueTime(at)} after cue ${draft.cueNumber} starts` : 'blank = when the cue is fired'}</span>
        </span>
      </label>
    {/if}
    <p class="dim hint">
      The note stays up until the next note's cue{hasTimes ? ' or time' : ''}. A note with no text clears the screen from its cue on.
    </p>
    <div class="row">
      {#if draft.id}<button type="button" class="danger" onclick={remove}>Delete</button>{/if}
      {#if draft.id && hasTimes}<button type="button" onclick={another} title="Add another note on this cue, for later in it">＋ Another note on this cue</button>{/if}
      <span class="grow"></span>
      <button type="button" onclick={() => (app.editing = null)}>Cancel</button>
      <button class="primary" type="submit" disabled={at === undefined}>Save</button>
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
  .atrow { display: flex; align-items: center; gap: 10px; }
  .atrow input[aria-invalid='true'] { border-color: var(--danger, #d9534f); }
</style>
