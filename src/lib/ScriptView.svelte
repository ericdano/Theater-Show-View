<!--
  The show's script in the main area: follows the show as marked cues fire.
  With edit access, "Mark cues" places cues in the text (click a word) and
  changes them (click a cue), and "Follow the script" makes this app the one
  moving through the script line by line (keys, a clicker, the ▲ ▼ buttons or
  tapping a line) for every app to see. Importing and correcting the text happen on a
  Mac or Windows computer (see ScriptReview.svelte).
-->
<script lang="ts">
  import {
    app, canEdit, canFollow, canImportScript, chooseScriptFile, editScript, exportScriptToWord, followKeys, isFollower, keyName, otherFollower, removeScript,
    saveCueMark, setScriptLine, stepScript, toggleFollowScript,
  } from './store.svelte';
  import { layout } from './layout.svelte';
  import type { CueMark } from './types';
  import ScriptText from './ScriptText.svelte';
  import MarkEditor from './MarkEditor.svelte';
  import DeckCrews from './DeckCrews.svelte';

  const FOLLOW_KEY = 'cueview.scriptFollow';
  let follow = $state(localStorage.getItem(FOLLOW_KEY) !== 'off');
  $effect(() => localStorage.setItem(FOLLOW_KEY, follow ? 'on' : 'off'));

  // The script's own font size on this device (the whole window has Text size in Settings).
  const SIZE_KEY = 'cueview.scriptSize';
  let size = $state(Number(localStorage.getItem(SIZE_KEY)) || 1);
  function resize(by: number) {
    size = by === 0 ? 1 : Math.min(2.5, Math.max(0.7, Math.round((size + by) * 100) / 100));
    localStorage.setItem(SIZE_KEY, String(size));
  }

  let marking = $state(false);
  let character = $state('');
  let find = $state('');
  let flash = $state<number | null>(null);
  let editor = $state<{ draft: CueMark; x: number; y: number } | null>(null);
  let crewsOpen = $state(false);
  /** A mark waiting for its new place. */
  let moving = $state<CueMark | null>(null);

  const script = $derived(app.script);
  const speakers = $derived.by(() => {
    const n = new Map<string, number>();
    for (const b of script?.blocks ?? []) if (b.speaker) n.set(b.speaker, (n.get(b.speaker) ?? 0) + 1);
    return [...n.entries()].sort((a, b) => b[1] - a[1]).map(([s]) => s);
  });
  const current = $derived(app.marks.find((m) => m.id === app.scriptLive.current));
  const currentBlock = $derived(script?.blocks.find((b) => b.id === current?.blockId));
  const following = $derived(isFollower());
  const other = $derived(otherFollower());
  const device = $derived(app.selectedId ? app.devices[app.selectedId] : undefined);

  function pick(blockId: number, at: number, x: number, y: number) {
    if (moving) {
      const m = { ...moving, blockId, at };
      moving = null;
      saveCueMark(m);
      return;
    }
    editor = {
      draft: { id: '', blockId, at, scope: '', scopeName: '', cueId: '', cueNumber: '', cueName: '', deviceKind: '', label: '' },
      x,
      y,
    };
  }

  /** Find: the next block after the last result whose text or speaker matches. */
  function findNext(e?: Event) {
    e?.preventDefault();
    const q = find.trim().toLowerCase();
    if (!q || !script) return;
    const blocks = script.blocks;
    const from = flash == null ? -1 : blocks.findIndex((b) => b.id === flash);
    for (let k = 1; k <= blocks.length; k++) {
      const b = blocks[(from + k) % blocks.length];
      if (b.text.toLowerCase().includes(q) || b.speaker?.toLowerCase().includes(q)) {
        flash = null;
        queueMicrotask(() => (flash = b.id));
        return;
      }
    }
    app.error = `“${find.trim()}” isn't in the script.`;
  }

  function key(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      if (moving) moving = null;
      else if (marking && !editor) marking = false;
    }
  }
</script>

<svelte:window onkeydown={key} />

<header>
  <button class="icon" title="Collapse or expand the device list (⌘B)" onclick={() => (layout.sidebarCollapsed = !layout.sidebarCollapsed)}>☰</button>
  <div class="title">
    <h1>{script?.title || 'Script'}</h1>
    {#if script}
      <span class="dim">{script.source}{app.marks.length ? ` · ${app.marks.length} cue${app.marks.length === 1 ? '' : 's'} marked` : ''}</span>
    {/if}
  </div>
  <button onclick={() => (app.stageMode = true)} title="Full-screen view for the deck crew (⇧⌘F)">Stage view</button>
  {#if device}
    <button class:on={layout.notesVisible} title="Show or hide Deck Crew notes (⇧⌘N)" onclick={() => (layout.notesVisible = !layout.notesVisible)}>Notes</button>
  {/if}
  {#if canImportScript()}
    {#if script}<button onclick={editScript} title="Correct speakers, line types and text">Edit script…</button>{/if}
    {#if script}<button onclick={exportScriptToWord} title="Save the script as a Word file with a cue tag at each cue, to mark up offline and import again">Export to Word…</button>{/if}
    <button onclick={chooseScriptFile} title="Read a PDF or Word file">{script ? 'Import again…' : 'Import a script…'}</button>
    {#if script}<button class="icon" title="Remove the script" aria-label="Remove the script" onclick={removeScript}>🗑</button>{/if}
  {/if}
</header>

{#if script}
  <div class="bar">
    <label class="check" title="Keep the show's place in view as cues fire and the script is followed"><input type="checkbox" bind:checked={follow} /> Scroll with the show</label>
    <form class="find" onsubmit={findNext}>
      <input type="search" bind:value={find} placeholder="Find in the script" aria-label="Find in the script" />
    </form>
    <select bind:value={character} aria-label="Pick out one speaker's lines" title="Pick out one speaker's lines">
      <option value="">Everyone</option>
      {#each speakers as s (s)}<option value={s}>{s}</option>{/each}
    </select>
    <span class="size" role="group" aria-label="Script font size">
      <button onclick={() => resize(-0.1)} disabled={size <= 0.7} title="Smaller script text" aria-label="Smaller script text">A−</button>
      <button class="pct" onclick={() => resize(0)} title="Back to normal size">{Math.round(size * 100)}%</button>
      <button onclick={() => resize(0.1)} disabled={size >= 2.5} title="Bigger script text" aria-label="Bigger script text">A+</button>
    </span>
    <span class="grow"></span>
    {#if current}
      <span class="place" title="The last marked cue that fired">At {current.label || ''} {current.cueNumber}{currentBlock?.speaker ? ` · ${currentBlock.speaker}` : ''}</span>
    {/if}
    {#if other}
      <span class="who" title="Only one app at a time follows the script">Followed by {other}</span>
    {/if}
    {#if canFollow()}
      <button class:primary={following} onclick={toggleFollowScript} title="Move through the script line by line for every app to see. One app at a time. (⇧⌘L)">
        {following ? 'Stop following' : 'Follow the script'}
      </button>
    {/if}
    {#if canEdit() && !app.status?.demo}
      <button class:primary={marking} onclick={() => ((marking = !marking), (moving = null))} title="Click a word to place a Deck Crew note or cue there; click a cue to change it">
        {marking ? 'Done marking' : 'Mark cues'}
      </button>
    {/if}
  </div>
  {#if moving}
    <div class="banner">Click where {moving.label} {moving.cueNumber} goes. <button onclick={() => (moving = null)}>Cancel</button></div>
  {:else if marking}
    <div class="banner hint">
      Click a word to place a Deck Crew note or cue before it. Click a cue to change, move or remove it.
      <button onclick={() => (crewsOpen = true)} title="Names and colours of the crews who take Deck Crew cues">Deck Crews…</button>
    </div>
  {:else if following}
    <div class="banner follow">
      You're following the script: {keyName(followKeys.next)} next line, {keyName(followKeys.back)} back, or tap a line. Every app shows this line.
    </div>
  {/if}
  <div class="area">
    <div class="scroll" style:font-size="{size}em">
      <ScriptText
        {script}
        marks={app.marks}
        live={app.scriptLive}
        {follow}
        marking={marking || !!moving}
        {character}
        {flash}
        line={app.scriptLive.line ?? null}
        following={following && !marking && !moving}
        online={setScriptLine}
        onpick={pick}
        onmark={(m, x, y) => (moving ? null : (editor = { draft: { ...m }, x, y }))}
      />
    </div>
    {#if following}
      <div class="pad" aria-label="Move through the script">
        <button onclick={() => stepScript(-1)} title="Back a line ({keyName(followKeys.back)})" aria-label="Back a line">▲</button>
        <button onclick={() => stepScript(1)} title="Next line ({keyName(followKeys.next)})" aria-label="Next line">▼</button>
      </div>
    {/if}
  </div>
{:else}
  <div class="empty">
    <h2>No script yet</h2>
    {#if canImportScript()}
      <p class="dim">Import the script as a PDF or Word file. You can check and correct what Theater Show View read before using it.</p>
      <p><button class="primary" onclick={chooseScriptFile}>Import a script…</button></p>
      <p class="dim small">A Word file reads best. See “Preparing a script” in the Theater Show View docs for how to format one.</p>
    {:else}
      <p class="dim">The script is imported on the Mac or Windows computer running the show. It appears here once it's there.</p>
    {/if}
  </div>
{/if}

{#if crewsOpen}<DeckCrews onclose={() => (crewsOpen = false)} />{/if}

{#if editor}
  {#key editor}
    <MarkEditor draft={editor.draft} x={editor.x} y={editor.y} onclose={() => (editor = null)} onmove={(m) => (moving = m)} />
  {/key}
{/if}

<style>
  header { display: flex; align-items: center; gap: 10px; padding: 8px 12px; background: #111; border-bottom: 1px solid var(--line); }
  .title { flex: 1; min-width: 0; display: flex; align-items: baseline; gap: 12px; }
  h1 { font-size: 18px; font-weight: 500; margin: 0; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .title span { font-size: 13px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  @media (max-width: 700px) { .title > span.dim { display: none; } }
  .bar { display: flex; flex-wrap: wrap; align-items: center; gap: 8px; padding: 6px 12px; border-bottom: 1px solid #2a2a2e; }
  .check { display: flex; align-items: center; gap: 6px; font-size: 13px; }
  .find input { width: 180px; }
  .grow { flex: 1; }
  .size { display: inline-flex; }
  .size button { padding: 4px 9px; border-radius: 0; }
  .size button:first-child { border-radius: 6px 0 0 6px; }
  .size button:last-child { border-radius: 0 6px 6px 0; }
  .size .pct { min-width: 54px; font-size: 12px; color: var(--dim); }
  .place { font-size: 13px; color: var(--live); white-space: nowrap; }
  .banner { display: flex; align-items: center; gap: 10px; padding: 6px 12px; background: #3a2a14; color: #f3d9a4; font-size: 13px; }
  .banner.hint { background: #1d2633; color: #b9cde6; }
  .banner.follow { background: #16301f; color: #bfe6b8; }
  .who { font-size: 13px; color: #9fd3ff; white-space: nowrap; }
  header button.on { background: #2e3440; }
  .area { flex: 1; min-height: 0; display: flex; flex-direction: column; position: relative; }
  .pad { position: absolute; right: 18px; bottom: 18px; display: flex; flex-direction: column; gap: 8px; z-index: 5; }
  .pad button { width: 64px; height: 56px; font-size: 22px; border-radius: 12px; background: #1f2a22; border: 1px solid #3c6a48; box-shadow: 0 6px 18px rgba(0, 0, 0, 0.5); }
  .scroll { flex: 1; overflow-y: auto; min-height: 0; padding-left: 40px; }
  @media (max-width: 900px) { .scroll { padding-left: 0; } }
  .empty { margin: auto; text-align: center; max-width: 460px; padding: 24px; }
  .small { font-size: 12px; }
</style>
