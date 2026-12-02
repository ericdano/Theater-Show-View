<script lang="ts">
  import { app, currentScope, displayName, standbyIds } from './store.svelte';
  import type { Device } from './types';

  let { device }: { device: Device } = $props();

  const scope = $derived(currentScope(device));
  const active = $derived(scope ? app.active[scope.id] : undefined);
  const current = $derived(app.notes.find((n) => n.id === active?.noteId));
  const next = $derived(app.notes.find((n) => n.id === active?.nextNoteId));
  const standby = $derived.by(() => {
    if (!scope) return undefined;
    const ids = standbyIds(device, scope.id);
    for (const l of scope.lists) for (const c of l.cues) if (ids.includes(c.id)) return c;
    return undefined;
  });
</script>

<div class="stage">
  <header>
    <span class="dot {device.status.state}"></span>
    <span>{scope?.name ?? displayName(device)}</span>
    <span class="grow"></span>
    {#if standby}<span class="standby">Standby: {standby.number} {standby.name}</span>{/if}
    <button onclick={() => (app.stageMode = false)}>Exit (Esc)</button>
  </header>

  {#if device.status.state !== 'live'}
    <div class="lost">Connection lost: showing the last known note.</div>
  {/if}

  <main>
    {#if current}
      <div class="since">From cue {current.cueNumber}{current.cueName ? ` · ${current.cueName}` : ''}</div>
      {#if current.title}<h1>{current.title}</h1>{/if}
      <p>{current.body}</p>
    {:else}
      <p class="none">No note right now.</p>
    {/if}
  </main>

  {#if next}
    <footer>
      <span class="label">Next at cue {next.cueNumber}</span>
      <span>{next.title || next.body.split('\n')[0]}</span>
    </footer>
  {/if}
</div>

<style>
  .stage { height: 100vh; display: flex; flex-direction: column; background: #000; }
  header { display: flex; align-items: center; gap: 12px; padding: 10px 16px; color: var(--dim); font-size: 14px; }
  .grow { flex: 1; }
  .standby { color: #9fc2ff; }
  .lost { background: #5a2420; color: #ffd0cb; padding: 8px 16px; font-size: 16px; }
  main { flex: 1; overflow-y: auto; padding: 4vh 5vw; }
  .since { color: var(--accent); font-size: clamp(16px, 2.4vw, 28px); margin-bottom: 1vh; }
  h1 { font-size: clamp(32px, 6vw, 84px); margin: 0 0 2vh; line-height: 1.05; }
  p { font-size: clamp(22px, 3.6vw, 52px); line-height: 1.3; white-space: pre-wrap; margin: 0; color: #f2f2f2; }
  .none { color: #555; }
  footer { display: flex; gap: 16px; align-items: baseline; padding: 14px 5vw; background: #111; font-size: clamp(16px, 2.2vw, 28px); }
  .label { color: var(--warn); white-space: nowrap; }
</style>
