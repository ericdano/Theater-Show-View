<script lang="ts">
  import { activateNote, app, canEdit, currentScope, editNoteForCue, exportNotes, formatCueTime, importNotes, noteCue, notesFor, standbyIds } from './store.svelte';
  import type { Device } from './types';
  import { DEFAULT_LAYOUT, dockNotes, layout, type Dock } from './layout.svelte';
  import Splitter from './Splitter.svelte';

  let { device, dock = 'right' }: { device: Device; dock?: Dock } = $props();
  const wide = $derived(dock === 'top' || dock === 'bottom');
  const docks: { d: Dock; icon: string; label: string }[] = [
    { d: 'left', icon: '◧', label: 'Dock on the left' },
    { d: 'top', icon: '⬒', label: 'Dock above the cues' },
    { d: 'bottom', icon: '⬓', label: 'Dock below the cues' },
    { d: 'right', icon: '◨', label: 'Dock on the right' },
  ];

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

<aside class="notes" class:wide>
  <header>
    <strong>Stage Crew notes</strong>
    <span class="grow"></span>
    {#if scope && standbyCue && canEdit()}
      <button title="Add a note starting at the standby cue" onclick={() => editNoteForCue(scope, standbyCue)}>＋ At standby cue</button>
    {/if}
    {#if scope && !app.status?.clientOnly}
      <span class="file">
        {#if canEdit()}<button onclick={() => importNotes(scope)} title="Load this show's Stage Crew notes from a .cuenotes file">Load notes…</button>{/if}
        {#if canEdit()}<button onclick={() => (app.csvImportOpen = true)} title="Load notes for QLab, EOS and TheatreMix cues from a CSV file (App type, Cue, Time, Note)">Load CSV…</button>{/if}
        <button onclick={() => exportNotes(scope)} disabled={notes.length === 0} title={notes.length === 0 ? 'No notes to save yet' : "Save this show's Stage Crew notes to a .cuenotes file"}>Save notes…</button>
      </span>
    {/if}
    <span class="docks" role="group" aria-label="Panel position">
      {#each docks as o (o.d)}
        <button class="icon" class:on={layout.notesDock === o.d} title={o.label} onclick={() => dockNotes(o.d)}>{o.icon}</button>
      {/each}
      <button class="icon" title="Hide notes (⇧⌘N)" onclick={() => (layout.notesVisible = false)}>✕</button>
    </span>
  </header>

  {#if !scope}
    <p class="dim pad">Notes appear once cues have loaded.</p>
  {:else}
  <div class="cols">
  <div class="now" style="flex-basis:{layout.notesInnerSplit * 100}%">
    <section class="current">
      <div class="label">
        Now {#if active?.inferred}<span class="tag" title="Worked out from the playhead; no GO seen yet">from playhead</span>{/if}
        {#if active?.manual}<span class="tag">picked by hand</span>{/if}
      </div>
      {#if current}
        <div class="cue">Since {noteCue(current)} {current.cueName ? `· ${current.cueName}` : ''}</div>
        {#if current.title}<h2>{current.title}</h2>{/if}
        <p class="body">{current.body}</p>
      {:else}
        <p class="dim">No note in effect.</p>
      {/if}
    </section>
    {#if next}
      <section class="next">
        <div class="label">
          Next at {noteCue(next).replace('Cue', 'cue')}
          {#if next.trigger === 'standby' && standbyCue?.id === next.cueId}<span class="tag ready">get ready: before the GO</span>{/if}
        </div>
        <div>{next.title || next.body.split('\n')[0]}</div>
      </section>
    {/if}
  </div>
  <Splitter
    bind:value={layout.notesInnerSplit}
    fraction
    vertical={wide}
    min={0.15}
    maxFraction={0.85}
    reset={DEFAULT_LAYOUT.notesInnerSplit}
    label="Resize current note and all notes"
  />
  <div class="all">
    <h4>All notes · {scope.name}</h4>
    <ul>
      {#each notes as n (n.id)}
        <li class:on={n.id === current?.id}>
          <button class="show" title={canEdit() ? 'Show this note now' : ''} disabled={!canEdit()} onclick={() => activateNote(scope.id, n.id)}>
            <span class="q">{n.cueNumber || '?'}{#if n.at}<small> +{formatCueTime(n.at)}</small>{/if}</span>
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
  </div>
  </div>
  {/if}
</aside>

<style>
  aside { background: var(--bg2); overflow: hidden; display: flex; flex-direction: column; flex: 1; min-width: 0; min-height: 0; }
  /* "Now" and "All notes" share the panel; the divider between them moves the split.
     Stacked when docked at a side, side by side when docked above or below. */
  .cols { flex: 1; min-height: 0; min-width: 0; display: flex; flex-direction: column; }
  aside.wide .cols { flex-direction: row; }
  .now { flex-grow: 0; flex-shrink: 0; overflow-y: auto; min-height: 0; min-width: 0; padding-top: 2px; }
  .all { flex: 1 1 0; overflow-y: auto; min-height: 0; min-width: 0; }
  .grow { flex: 1; }
  .docks { display: flex; gap: 0; }
  .docks button { padding: 2px 5px; color: var(--dim); font-size: 14px; }
  .docks button.on { color: var(--accent); }
  /* Above/below the cues: current note and the list side by side. */
  header { display: flex; flex-wrap: wrap; justify-content: space-between; align-items: center; padding: 10px 12px; gap: 8px; }
  header button { font-size: 13px; }
  .pad { padding: 8px 12px; }
  section { margin: 0 10px 10px; padding: 12px; border-radius: 10px; background: #111; }
  .current { border: 1px solid #3a3a3e; }
  .label { font-size: 11px; text-transform: uppercase; letter-spacing: 0.06em; color: var(--dim); margin-bottom: 4px; }
  .cue { font-size: 13px; color: var(--accent); margin-bottom: 4px; }
  h2 { margin: 4px 0; font-size: 20px; font-weight: 600; }
  .body { white-space: pre-wrap; margin: 4px 0 0; font-size: 16px; line-height: 1.4; user-select: text; -webkit-user-select: text; }
  .next { opacity: 0.8; }
  .tag.ready { color: #000; background: var(--warn); border-color: var(--warn); font-weight: 600; }
  h4 { display: flex; justify-content: space-between; align-items: center; gap: 8px; }
  .file { display: flex; gap: 4px; }
  .file button { font-size: 12px; padding: 3px 8px; }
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
