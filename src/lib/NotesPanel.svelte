<script lang="ts">
  import { activateNote, app, canEdit, currentScope, editNoteForCue, exportNotes, importNotes, notesFor, standbyIds } from './store.svelte';
  import type { Device } from './types';

  let { device }: { device: Device } = $props();

  const scope = $derived(currentScope(device));
  const notes = $derived(scope ? notesFor(scope) : []);
  const active = $derived(scope ? app.active[scope.id] : undefined);
  const current = $derived(app.notes.find((n) => n.id === active?.noteId));
  const next = $derived(app.notes.find((n) => n.id === active?.nextNoteId));
  const standbyCue = $derived.by(() => {
    if (!scope) return undefined;
    const ids = standbyIds(device, scope.id);
    for (const l of scope.lists) for (const c of l.cues) if (ids.includes(c.id)) return c;
    return undefined;
  });
</script>

<aside class="notes">
  <header>
    <strong>Stagehand notes</strong>
    {#if scope && standbyCue && canEdit()}
      <button title="Add a note starting at the standby cue" onclick={() => editNoteForCue(scope, standbyCue)}>＋ At standby cue</button>
    {/if}
  </header>

  {#if !scope}
    <p class="dim pad">Notes appear once cues have loaded.</p>
  {:else}
    <section class="current">
      <div class="label">
        Now {#if active?.inferred}<span class="tag" title="Worked out from the playhead; no GO seen yet">from playhead</span>{/if}
        {#if active?.manual}<span class="tag">picked by hand</span>{/if}
      </div>
      {#if current}
        <div class="cue">Since cue {current.cueNumber} {current.cueName ? `· ${current.cueName}` : ''}</div>
        {#if current.title}<h2>{current.title}</h2>{/if}
        <p class="body">{current.body}</p>
      {:else}
        <p class="dim">No note in effect.</p>
      {/if}
    </section>
    {#if next}
      <section class="next">
        <div class="label">Next at cue {next.cueNumber}</div>
        <div>{next.title || next.body.split('\n')[0]}</div>
      </section>
    {/if}

    <h4>
      <span>All notes · {scope.name}</span>
      <span class="file">
        {#if canEdit()}<button onclick={() => importNotes(scope)} title="Load notes for this show from a .cuenotes file">Load…</button>{/if}
        <button onclick={() => exportNotes(scope)} disabled={notes.length === 0} title="Save this show's notes to a .cuenotes file">Save…</button>
      </span>
    </h4>
    <ul>
      {#each notes as n (n.id)}
        <li class:on={n.id === current?.id}>
          <button class="show" title={canEdit() ? 'Show this note now' : ''} disabled={!canEdit()} onclick={() => activateNote(scope.id, n.id)}>
            <span class="q">{n.cueNumber || '?'}</span>
            <span class="t">{n.title || n.body.split('\n')[0] || '(empty: clears the note)'}</span>
            {#if n.trigger === 'standby'}<span class="tag">standby</span>{/if}
          </button>
          {#if canEdit()}<button class="icon" title="Edit" onclick={() => (app.editing = { ...n })}>✎</button>{/if}
        </li>
      {:else}
        <li class="dim pad">
          No notes yet.{canEdit() ? " Click ◇ next to a cue to add one. A note stays up from its cue until the next note's cue." : ''}
        </li>
      {/each}
    </ul>
  {/if}
</aside>

<style>
  aside { background: var(--bg2); border-left: 1px solid var(--line); overflow-y: auto; display: flex; flex-direction: column; }
  header { display: flex; justify-content: space-between; align-items: center; padding: 10px 12px; gap: 8px; }
  header button { font-size: 13px; }
  .pad { padding: 8px 12px; }
  section { margin: 0 10px 10px; padding: 12px; border-radius: 10px; background: #111; }
  .current { border: 1px solid #3a3a3e; }
  .label { font-size: 11px; text-transform: uppercase; letter-spacing: 0.06em; color: var(--dim); margin-bottom: 4px; }
  .cue { font-size: 13px; color: var(--accent); margin-bottom: 4px; }
  h2 { margin: 4px 0; font-size: 20px; font-weight: 600; }
  .body { white-space: pre-wrap; margin: 4px 0 0; font-size: 16px; line-height: 1.4; user-select: text; -webkit-user-select: text; }
  .next { opacity: 0.8; }
  h4 { display: flex; justify-content: space-between; align-items: center; gap: 8px; }
  .file { display: flex; gap: 4px; }
  .file button { font-size: 11px; padding: 2px 8px; text-transform: none; letter-spacing: 0; }
  h4 { margin: 10px 12px 4px; color: var(--dim); font-weight: 500; font-size: 12px; text-transform: uppercase; letter-spacing: 0.05em; }
  ul { list-style: none; margin: 0; padding: 0 6px 20px; }
  li { display: flex; align-items: center; border-radius: 8px; }
  li.on { background: #2e3440; }
  .show:disabled { cursor: default; }
  .show { flex: 1; display: flex; gap: 8px; align-items: baseline; background: none; border: none; text-align: left; min-width: 0; }
  .q { color: var(--warn); min-width: 36px; font-variant-numeric: tabular-nums; }
  .t { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; flex: 1; }
  .tag { font-size: 10px; color: var(--dim); border: 1px solid #3a3a3e; border-radius: 4px; padding: 0 4px; margin-left: 4px; text-transform: none; letter-spacing: 0; }
</style>
