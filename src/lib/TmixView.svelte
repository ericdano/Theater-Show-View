<!--
  TheatreMix in the main window. TheatreMix only reports cues as they fire, so
  this shows the cue that fired last, a list of what fired this session, and a
  way to add a Stage Crew note at any cue number (fired yet or not).
-->
<script lang="ts">
  import { ago, app, canEdit, CUE_COLOURS, currentScope, editNoteForCue } from './store.svelte';
  import type { Device, TmixCue, TmixLive } from './types';

  let { device }: { device: Device } = $props();

  const live = $derived(device.live as TmixLive | null);
  const scope = $derived(currentScope(device));
  const noted = $derived(new Set(app.notes.filter((n) => n.scope === scope?.id).map((n) => n.cueId)));

  let now = $state(Date.now());
  $effect(() => {
    const t = setInterval(() => (now = Date.now()), 1000);
    return () => clearInterval(t);
  });

  let cueNumber = $state('');

  function note(c: { number: string; text?: string }) {
    if (!scope) return;
    editNoteForCue(scope, { id: c.number, number: c.number, name: c.text ?? '', depth: 0 });
  }

  function addAt(e: Event) {
    e.preventDefault();
    const n = cueNumber.trim();
    if (!n) return;
    const seen = live?.history.find((h) => h.number === n);
    note({ number: n, text: seen?.text });
    cueNumber = '';
  }

  const clock = (ms: number) => new Date(ms).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', second: '2-digit' });
  const swatch = (c: TmixCue) => CUE_COLOURS[c.colour] ?? 'transparent';
</script>

<div class="tmix">
  {#if live?.subscribeFailed}
    <div class="banner">
      TheatreMix refused to send cue events: it already sends them to five programs, its maximum. Close one of
      them, or have crew connect through a Theater Show View server, which uses one connection for everyone. Retrying.
    </div>
  {/if}

  <section class="current" style:--swatch={live?.current ? swatch(live.current) : 'transparent'}>
    <div class="label">Last cue fired</div>
    {#if live?.current}
      <div class="row">
        <span class="num">{live.current.number}</span>
        <span class="text">{live.current.text || ''}</span>
        {#if canEdit()}
          <button class="note-btn" class:has={noted.has(live.current.number)} title={noted.has(live.current.number) ? 'Edit Stage Crew note' : 'Add a Stage Crew note starting at this cue'} onclick={() => live?.current && note(live.current)}>
            {noted.has(live.current.number) ? '◆' : '◇'}
          </button>
        {/if}
      </div>
      <div class="dim">{ago(live.current.at, now)} · {clock(live.current.at)}</div>
    {:else}
      <p class="dim">
        Waiting for a cue to fire. TheatreMix doesn't say which cue it's on, so the next GO shows up here.
      </p>
    {/if}
  </section>

  {#if canEdit() && scope}
    <form class="add" onsubmit={addAt}>
      <label>Add a Stage Crew note at cue <input bind:value={cueNumber} placeholder="e.g. 14" size="6" inputmode="decimal" /></label>
      <button type="submit" disabled={!cueNumber.trim()}>Add note…</button>
      <span class="dim small">Any cue number works, even one that hasn't fired yet.</span>
    </form>
  {/if}

  <h4>Fired this session</h4>
  <div class="list">
    <table>
      <tbody>
        {#each live?.history ?? [] as c, i (c.at + ':' + i)}
          <tr class:latest={i === 0}>
            <td class="time">{clock(c.at)}</td>
            <td class="sw"><span style:background={swatch(c)}></span></td>
            <td class="num">{c.number}</td>
            <td class="text">{c.text}</td>
            <td class="n">
              <button class="note-btn" class:has={noted.has(c.number)} disabled={!canEdit()} title={noted.has(c.number) ? 'Edit Stage Crew note' : 'Add a Stage Crew note starting at this cue'} onclick={() => note(c)}>
                {noted.has(c.number) ? '◆' : '◇'}
              </button>
            </td>
          </tr>
        {:else}
          <tr><td class="dim empty" colspan="5">No cues have fired since Theater Show View connected.</td></tr>
        {/each}
      </tbody>
    </table>
  </div>
</div>

<style>
  .tmix { flex: 1; min-height: 0; display: flex; flex-direction: column; }
  .banner { padding: 8px 12px; background: #4a2420; color: #ffd0cb; font-size: 14px; }
  .current { margin: 12px; padding: 14px 16px; border-radius: 10px; background: #111; border-left: 6px solid var(--swatch); }
  .label { font-size: 11px; text-transform: uppercase; letter-spacing: 0.06em; color: var(--dim); margin-bottom: 6px; }
  .row { display: flex; align-items: baseline; gap: 14px; }
  .current .num { font-size: 40px; font-weight: 600; color: var(--warn); font-variant-numeric: tabular-nums; }
  .current .text { font-size: 26px; flex: 1; min-width: 0; }
  .add { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; padding: 0 12px 8px; }
  .add label { display: flex; align-items: center; gap: 6px; }
  .small { font-size: 12px; }
  h4 { margin: 8px 12px 4px; color: var(--dim); font-weight: 500; font-size: 12px; text-transform: uppercase; letter-spacing: 0.05em; }
  .list { flex: 1; min-height: 0; overflow: auto; }
  table { width: 100%; border-collapse: collapse; font-size: 15px; }
  td { padding: 6px 8px; border-bottom: 1px solid #242427; }
  tr.latest td { background: var(--running); }
  .time { width: 90px; color: var(--dim); font-variant-numeric: tabular-nums; }
  .sw { width: 12px; }
  .sw span { display: inline-block; width: 8px; height: 8px; border-radius: 2px; }
  td.num { width: 70px; color: var(--warn); font-variant-numeric: tabular-nums; }
  .n { width: 34px; text-align: center; }
  .note-btn { background: none; border: none; padding: 0 4px; color: #4a4a4f; font-size: 16px; }
  .note-btn.has { color: var(--warn); }
  .note-btn:disabled { cursor: default; }
  .note-btn:disabled:not(.has) { visibility: hidden; }
  tr:hover .note-btn { color: var(--dim); }
  tr:hover .note-btn.has { color: var(--warn); }
  .empty { text-align: center; padding: 24px; }
</style>
