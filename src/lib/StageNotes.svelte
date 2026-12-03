<!--
  Stage view panel "Notes" for one device: every Stage Crew note for the show
  in cue order, the one in effect highlighted and kept in view.
-->
<script lang="ts">
  import { app, currentScope, notesFor } from './store.svelte';
  import type { Device } from './types';

  let { device }: { device: Device } = $props();

  const scope = $derived(currentScope(device));
  const notes = $derived(scope ? notesFor(scope) : []);
  const active = $derived(scope ? app.active[scope.id] : undefined);

  let body: HTMLElement | undefined = $state();
  $effect(() => {
    const id = active?.noteId;
    if (id && body) body.querySelector(`[data-id="${CSS.escape(id)}"]`)?.scrollIntoView({ block: 'nearest', behavior: 'smooth' });
  });
</script>

<div class="notes" bind:this={body}>
  {#each notes as n (n.id)}
    <div class="n" data-id={n.id} class:cur={n.id === active?.noteId} class:next={n.id === active?.nextNoteId}>
      <div class="q">
        Cue {n.cueNumber || '?'}
        {#if n.id === active?.noteId}<span class="tag now">now</span>{:else if n.id === active?.nextNoteId}<span class="tag">next</span>{/if}
        {#if n.trigger === 'standby'}<span class="tag">before the GO</span>{/if}
      </div>
      {#if n.title}<div class="title">{n.title}</div>{/if}
      {#if n.body}<div class="body">{n.body}</div>{/if}
    </div>
  {:else}
    <p class="dim pad">No Stage Crew notes for this show.</p>
  {/each}
</div>

<style>
  .notes { height: 100%; overflow-y: auto; container-type: inline-size; font-size: clamp(13px, 3cqw, 24px); padding: 6px; display: grid; gap: 6px; align-content: start; }
  .n { padding: 0.5em 0.7em; border-radius: 8px; background: #111; border: 1px solid transparent; }
  .n.cur { border-color: var(--accent); background: #16202e; }
  .n.next { border-color: #3a3a3e; }
  .q { color: var(--warn); font-size: 0.75em; display: flex; gap: 6px; align-items: center; flex-wrap: wrap; }
  .tag { font-size: 0.85em; color: var(--dim); border: 1px solid #3a3a3e; border-radius: 4px; padding: 0 5px; }
  .tag.now { color: #000; background: var(--accent); border-color: var(--accent); }
  .title { font-weight: 600; font-size: 1.1em; margin-top: 2px; }
  .body { white-space: pre-wrap; color: #d6d6d6; margin-top: 2px; line-height: 1.3; }
  .pad { padding: 10px; }
</style>
