<!--
  Stage view panel "Now & next" for one device: running cues with time left
  and the note in effect; below a draggable divider, the cue on standby and
  the next note (flagged when crew must act before the GO).
-->
<script lang="ts">
  import { ago, app, CUE_COLOURS, currentScope, formatQlabTime, formatTime, standbyIds } from './store.svelte';
  import type { TmixLive } from './types';
  import { smoothElapsed } from './countdown.svelte';
  import Splitter from './Splitter.svelte';
  import type { CueRow, Device, EosLive, QlabLive } from './types';

  let { device, split = $bindable(0.6) }: { device: Device; split?: number } = $props();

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

  // TheatreMix: no running cues or standby, only the cue that fired last.
  const isTmix = $derived(device.config.kind === 'theatremix');
  const tmixCue = $derived(isTmix ? (device.live as TmixLive | null)?.current : null);
  let now = $state(Date.now());
  $effect(() => {
    if (!isTmix) return;
    const t = setInterval(() => (now = Date.now()), 1000);
    return () => clearInterval(t);
  });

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

<div class="crew">
  <div class="split">
    <section class="now" style="flex-basis:{split * 100}%">
      <div class="label">
        Now
        {#if active?.inferred}<span class="tag" title="Worked out from the playhead; no GO seen yet">from playhead</span>{/if}
        {#if active?.manual}<span class="tag">picked by hand</span>{/if}
      </div>

      {#if isTmix}
        {#if tmixCue}
          <div class="run tmix" style:border-left-color={CUE_COLOURS[tmixCue.colour] ?? 'transparent'}>
            <span class="rn">{tmixCue.number}</span>
            <span class="rname">{tmixCue.text}</span>
            <span class="rtime">{ago(tmixCue.at, now)}</span>
          </div>
        {:else}
          <div class="more">Waiting for a cue to fire.</div>
        {/if}
      {/if}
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

    <Splitter bind:value={split} fraction vertical={false} min={0.2} maxFraction={0.85} reset={0.6} label="Resize Now and Up next" />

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
          <p class="none">{isTmix ? 'No more notes after this.' : 'Nothing on standby.'}</p>
        {/if}
      </div>
    </section>
  </div>
</div>

<style>
  /* Sizes follow the panel (container query units), not the window. */
  .crew { height: 100%; display: flex; flex-direction: column; container-type: size; }
  .split { flex: 1; min-height: 0; display: flex; flex-direction: column; }
  section { min-height: 0; overflow-y: auto; padding: 1.5cqh 3cqw; display: flex; flex-direction: column; gap: 6px; }
  .now { flex-grow: 0; flex-shrink: 0; }
  .next { flex: 1 1 0; background: #0c0c0e; }
  .next.ready { background: #1f1a08; box-shadow: inset 4px 0 0 var(--warn); }
  .label { font-size: clamp(11px, min(2cqw, 3cqh), 16px); text-transform: uppercase; letter-spacing: 0.08em; color: var(--dim); display: flex; gap: 10px; align-items: center; flex-wrap: wrap; }
  .tag { font-size: 11px; border: 1px solid #3a3a3e; border-radius: 4px; padding: 0 5px; text-transform: none; letter-spacing: 0; }
  .ready-tag { color: #000; background: var(--warn); border-radius: 4px; padding: 1px 8px; font-weight: 700; letter-spacing: 0.04em; }
  .run { position: relative; display: flex; align-items: baseline; gap: 2cqw; padding: 6px 12px 10px; background: #0f1f12; border-radius: 8px; font-size: clamp(14px, min(3.6cqw, 5cqh), 30px); overflow: hidden; flex-shrink: 0; }
  .run.group { background: #121512; opacity: 0.75; font-size: clamp(12px, min(2.6cqw, 4cqh), 22px); }
  .run.paused { background: #2a2410; }
  .run.tmix { background: #111; border-left: 6px solid transparent; padding-bottom: 8px; }
  .run.tmix .rtime { font-weight: 400; color: var(--dim); font-size: 0.7em; }
  .rn { color: var(--warn); min-width: 3ch; font-variant-numeric: tabular-nums; }
  .rname { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .rtime { font-variant-numeric: tabular-nums; font-weight: 600; color: #e8ffe4; }
  .run.paused .rtime { color: #f3d9a4; }
  .bar { position: absolute; left: 0; right: 0; bottom: 0; height: 4px; background: rgba(255, 255, 255, 0.08); }
  .bar div { height: 100%; background: var(--live); }
  .more { color: var(--dim); font-size: 13px; padding-left: 12px; }
  .note { margin-top: 0.5cqh; }
  .since { color: var(--accent); font-size: clamp(13px, min(3cqw, 4.5cqh), 26px); margin-bottom: 0.6cqh; }
  h1 { font-size: clamp(22px, min(8cqw, 11cqh), 80px); margin: 0 0 1cqh; line-height: 1.05; }
  h2 { font-size: clamp(18px, min(5.5cqw, 7cqh), 52px); margin: 0 0 0.8cqh; line-height: 1.1; color: #ddd; }
  .now p { font-size: clamp(16px, min(5cqw, 7cqh), 50px); line-height: 1.3; white-space: pre-wrap; margin: 0; color: #f2f2f2; }
  .next p { font-size: clamp(14px, min(3.6cqw, 5cqh), 34px); line-height: 1.3; white-space: pre-wrap; margin: 0; color: #cfcfcf; }
  .none { color: #555 !important; }
  .standby { font-size: clamp(14px, min(3.6cqw, 5cqh), 30px); color: #9fc2ff; }
  .sb { font-size: 0.6em; text-transform: uppercase; letter-spacing: 0.08em; border: 1px solid #3c5a86; border-radius: 4px; padding: 1px 6px; vertical-align: middle; }
</style>
