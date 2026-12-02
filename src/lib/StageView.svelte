<!--
  Full-screen view for the stage crew, in two parts:
  Now: the cue(s) running, with time left, and the note in effect.
  Up next: the cue on standby and the next note, flagged when crew must act
  before the GO. The divider between them is draggable and remembered.
-->
<script lang="ts">
  import { app, currentScope, displayName, formatQlabTime, formatTime, standbyIds } from './store.svelte';
  import { smoothElapsed } from './countdown.svelte';
  import { DEFAULT_LAYOUT, layout } from './layout.svelte';
  import Splitter from './Splitter.svelte';
  import type { CueRow, Device, EosLive, QlabLive } from './types';

  let { device }: { device: Device } = $props();

  const scope = $derived(currentScope(device));
  const active = $derived(scope ? app.active[scope.id] : undefined);
  const current = $derived(app.notes.find((n) => n.id === active?.noteId));
  const next = $derived(app.notes.find((n) => n.id === active?.nextNoteId));

  /** Every cue in this show by id, in list order. */
  const cues = $derived.by(() => {
    const m = new Map<string, CueRow>();
    for (const l of scope?.lists ?? []) for (const c of l.cues) if (!m.has(c.id)) m.set(c.id, c);
    return m;
  });
  const standby = $derived.by(() => {
    if (!scope) return undefined;
    const ids = standbyIds(device, scope.id);
    for (const c of cues.values()) if (ids.includes(c.id)) return c;
    return undefined;
  });
  /** The next note belongs to the standby cue itself (rather than a later one). */
  const nextIsStandbyCue = $derived(!!next && next.cueId === standby?.id);
  /** Crew must act on it before the GO, and its cue is about to go. */
  const getReady = $derived(nextIsStandbyCue && next?.trigger === 'standby');

  // Running cues with their time left, in cue-list order.
  const isQlab = $derived(device.config.kind === 'qlab');
  const qlive = $derived(isQlab && scope ? (device.live as QlabLive | null)?.workspaces?.[scope.id] : undefined);
  const elive = $derived(!isQlab ? (device.live as EosLive | null) : undefined);
  const elapsedNow = smoothElapsed(() => qlive);
  const MAX_SHOWN = 3;

  const runningCues = $derived.by(() => {
    const ids = new Set(
      isQlab
        ? [...(qlive?.running ?? []), ...(qlive?.paused ?? [])]
        : elive?.active && elive.active.percent < 1 ? [elive.active.id] : [],
    );
    if (ids.size === 0) return [] as CueRow[];
    // Groups run as long as their children; show the cues doing the work first.
    return [...cues.values()].filter((c) => ids.has(c.id)).sort((a, b) => Number(!!a.isGroup) - Number(!!b.isGroup));
  });

  function timing(c: CueRow): { text: string; progress: number | null; paused: boolean } {
    if (isQlab) {
      const el = elapsedNow(c.id) ?? 0;
      const paused = qlive?.paused.includes(c.id) ?? false;
      if (!c.duration) return { text: formatQlabTime(el), progress: null, paused };
      return { text: '-' + formatQlabTime(Math.max(0, c.duration - el)), progress: Math.min(1, el / c.duration), paused };
    }
    const pct = elive?.active?.id === c.id ? elive.active.percent : 0;
    if (!c.duration) return { text: `${Math.round(pct * 100)}%`, progress: pct, paused: false };
    return { text: '-' + formatTime(Math.max(0, c.duration * (1 - pct))), progress: pct, paused: false };
  }

  const cueLabel = (c: CueRow | undefined) => (c ? `${c.number}${c.name || c.type ? ` · ${c.name || c.type}` : ''}` : '');
</script>

<div class="stage">
  <header>
    <span class="dot {device.status.state}"></span>
    <span>{scope?.name ?? displayName(device)}</span>
    <span class="grow"></span>
    <button onclick={() => (app.stageMode = false)}>Exit (Esc)</button>
  </header>

  {#if device.status.state !== 'live'}
    <div class="lost">Connection lost: showing the last known note.</div>
  {/if}

  <div class="split">
    <section class="now" style="flex-basis:{layout.stageSplit * 100}%">
      <div class="label">
        Now
        {#if active?.inferred}<span class="tag" title="Worked out from the playhead; no GO seen yet">from playhead</span>{/if}
        {#if active?.manual}<span class="tag">picked by hand</span>{/if}
      </div>

      {#each runningCues.slice(0, MAX_SHOWN) as c (c.id)}
        {@const t = timing(c)}
        <div class="run" class:paused={t.paused} class:group={c.isGroup}>
          <span class="rn">{c.number}</span>
          <span class="rname">{c.name || c.type || ''}{t.paused ? ' (paused)' : ''}</span>
          <span class="rtime">{t.text}</span>
          {#if t.progress != null}<div class="bar"><div style:width="{t.progress * 100}%"></div></div>{/if}
        </div>
      {/each}
      {#if runningCues.length > MAX_SHOWN}<div class="more">+{runningCues.length - MAX_SHOWN} more running</div>{/if}

      <div class="note">
        {#if current}
          <div class="since">Note from cue {current.cueNumber}{current.cueName ? ` · ${current.cueName}` : ''}</div>
          {#if current.title}<h1>{current.title}</h1>{/if}
          <p>{current.body}</p>
        {:else}
          <p class="none">No note right now.</p>
        {/if}
      </div>
    </section>

    <Splitter
      bind:value={layout.stageSplit}
      fraction
      vertical={false}
      min={0.25}
      maxFraction={0.85}
      reset={DEFAULT_LAYOUT.stageSplit}
      label="Resize Now and Up next"
    />

    <section class="next" class:ready={getReady}>
      <div class="label">
        Up next
        {#if getReady}<span class="ready-tag">Get ready: before the GO</span>{/if}
      </div>
      {#if standby}
        <div class="standby"><span class="sb">Standby</span> <span class="rn">{standby.number}</span> {standby.name || standby.type || ''}</div>
      {/if}
      <div class="note">
        {#if next}
          {#if !nextIsStandbyCue}<div class="since">Next note at cue {cueLabel(cues.get(next.cueId)) || next.cueNumber}</div>{/if}
          {#if next.title}<h2>{next.title}</h2>{/if}
          <p>{next.body}</p>
        {:else if standby}
          <p class="none">No more notes after this.</p>
        {:else}
          <p class="none">Nothing on standby.</p>
        {/if}
      </div>
    </section>
  </div>
</div>

<style>
  .stage { height: 100vh; display: flex; flex-direction: column; background: #000; }
  header { display: flex; align-items: center; gap: 12px; padding: 10px 16px; color: var(--dim); font-size: 14px; }
  .grow { flex: 1; }
  .lost { background: #5a2420; color: #ffd0cb; padding: 8px 16px; font-size: 16px; }
  .split { flex: 1; min-height: 0; display: flex; flex-direction: column; }
  section { min-height: 0; overflow-y: auto; padding: 2vh 5vw; display: flex; flex-direction: column; gap: 8px; }
  .now { flex-grow: 0; flex-shrink: 0; }
  .next { flex: 1 1 0; background: #0c0c0e; }
  .next.ready { background: #1f1a08; box-shadow: inset 4px 0 0 var(--warn); }
  .label { font-size: clamp(12px, 1.3vw, 16px); text-transform: uppercase; letter-spacing: 0.08em; color: var(--dim); display: flex; gap: 10px; align-items: center; }
  .tag { font-size: 11px; border: 1px solid #3a3a3e; border-radius: 4px; padding: 0 5px; text-transform: none; letter-spacing: 0; }
  .ready-tag { color: #000; background: var(--warn); border-radius: 4px; padding: 1px 8px; font-weight: 700; letter-spacing: 0.04em; }
  .run { position: relative; display: flex; align-items: baseline; gap: 16px; padding: 8px 14px 12px; background: #0f1f12; border-radius: 8px; font-size: clamp(16px, 2.2vw, 30px); overflow: hidden; flex-shrink: 0; }
  .run.group { background: #121512; opacity: 0.75; font-size: clamp(14px, 1.6vw, 22px); }
  .run.paused { background: #2a2410; }
  .rn { color: var(--warn); min-width: 3ch; font-variant-numeric: tabular-nums; }
  .rname { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .rtime { font-variant-numeric: tabular-nums; font-weight: 600; color: #e8ffe4; }
  .run.paused .rtime { color: #f3d9a4; }
  .bar { position: absolute; left: 0; right: 0; bottom: 0; height: 4px; background: rgba(255, 255, 255, 0.08); }
  .bar div { height: 100%; background: var(--live); }
  .more { color: var(--dim); font-size: 14px; padding-left: 14px; }
  .note { margin-top: 1vh; }
  .since { color: var(--accent); font-size: clamp(15px, 2vw, 26px); margin-bottom: 0.8vh; }
  h1 { font-size: clamp(30px, 5.5vw, 80px); margin: 0 0 1.5vh; line-height: 1.05; }
  h2 { font-size: clamp(22px, 3.6vw, 52px); margin: 0 0 1vh; line-height: 1.1; color: #ddd; }
  .now p { font-size: clamp(22px, 3.4vw, 50px); line-height: 1.3; white-space: pre-wrap; margin: 0; color: #f2f2f2; }
  .next p { font-size: clamp(18px, 2.4vw, 34px); line-height: 1.3; white-space: pre-wrap; margin: 0; color: #cfcfcf; }
  .none { color: #555 !important; }
  .standby { font-size: clamp(16px, 2.2vw, 30px); color: #9fc2ff; }
  .sb { font-size: 0.6em; text-transform: uppercase; letter-spacing: 0.08em; border: 1px solid #3c5a86; border-radius: 4px; padding: 1px 6px; vertical-align: middle; }
</style>
