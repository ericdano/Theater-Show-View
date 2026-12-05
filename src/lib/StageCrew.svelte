<!--
  Stage view panel "Now & next" for one device: cues only (notes live in the
  "Stage Crew notes" panel). Above a draggable divider, what is running with
  time left; below it, the cue on standby and the cues after it (five in
  all unless the panel says otherwise).
-->
<script lang="ts">
  import { ago, CUE_COLOURS, currentScope, formatQlabTime, formatTime, standbyIds } from './store.svelte';
  import { smoothElapsed } from './countdown.svelte';
  import Splitter from './Splitter.svelte';
  import { look } from './stageLook.svelte';
  import type { CueRow, Device, EosLive, QlabLive, TmixLive } from './types';

  let { device, split = $bindable(0.6), upcoming = 5 }: { device: Device; split?: number; upcoming?: number } = $props();

  const scope = $derived(currentScope(device));
  const isQlab = $derived(device.config.kind === 'qlab');
  const isTmix = $derived(device.config.kind === 'theatremix');
  const qlive = $derived(isQlab && scope ? (device.live as QlabLive | null)?.workspaces?.[scope.id] : undefined);
  const elive = $derived(!isQlab && !isTmix ? (device.live as EosLive | null) : undefined);
  const tlive = $derived(isTmix ? (device.live as TmixLive | null) : undefined);
  const elapsedNow = smoothElapsed(() => qlive);
  const MAX_RUNNING = 3;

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

  /** The cues after the standby cue in its list, at the same level (not inside groups): `upcoming` in all, standby included. */
  const after = $derived.by(() => {
    if (!scope || !standby) return [] as CueRow[];
    for (const l of scope.lists) {
      const i = l.cues.findIndex((c) => c.id === standby.id);
      if (i < 0) continue;
      return l.cues.slice(i + 1).filter((c) => c.depth <= standby.depth).slice(0, Math.max(0, upcoming - 1));
    }
    return [];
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

  /** Eos: the active cue once its fade has finished. */
  const eosDone = $derived(elive?.active && elive.active.percent >= 1 ? cues.get(elive.active.id) : undefined);

  let now = $state(Date.now());
  $effect(() => {
    if (!isTmix) return;
    const t = setInterval(() => (now = Date.now()), 1000);
    return () => clearInterval(t);
  });

  /** Time played and time left (null when the cue has no length, so only played is known). */
  function timing(c: CueRow): { played: string; left: string | null; progress: number | null; paused: boolean } {
    if (isQlab) {
      const el = elapsedNow(c.id) ?? 0;
      const paused = qlive?.paused.includes(c.id) ?? false;
      if (!c.duration) return { played: formatQlabTime(el), left: null, progress: null, paused };
      return {
        played: formatQlabTime(el),
        left: '-' + formatQlabTime(Math.max(0, c.duration - el)),
        progress: Math.min(1, el / c.duration),
        paused,
      };
    }
    const pct = elive?.active?.id === c.id ? elive.active.percent : 0;
    if (!c.duration) return { played: `${Math.round(pct * 100)}%`, left: null, progress: pct, paused: false };
    return {
      played: formatTime(c.duration * pct),
      left: '-' + formatTime(Math.max(0, c.duration * (1 - pct))),
      progress: pct,
      paused: false,
    };
  }

  /** Cues tapped to show the other time, until when (ms). */
  let flipped = $state<Record<string, number>>({});
  const FLIP_MS = 5000;
  function flip(id: string) {
    if (flipped[id]) {
      delete flipped[id];
      return;
    }
    const until = Date.now() + FLIP_MS;
    flipped[id] = until;
    setTimeout(() => {
      if (flipped[id] === until) delete flipped[id];
    }, FLIP_MS);
  }

  /** Which time a running cue shows: the setting, or the other one while tapped. */
  function shown(c: CueRow, t: ReturnType<typeof timing>): { main: string; label: string; extra?: string } {
    if (!t.left) return { main: t.played, label: 'played' };
    const other = !!flipped[c.id];
    if (look.time === 'both') return other ? { main: t.left, label: 'left' } : { main: t.played, label: '', extra: t.left };
    const left = (look.time === 'left') !== other;
    return left ? { main: t.left, label: other ? 'left' : '' } : { main: t.played, label: other ? 'played' : '' };
  }

  const length = (c: CueRow) => (c.duration ? (isQlab ? formatQlabTime(c.duration) : formatTime(c.duration)) : '');
  const cueName = (c: CueRow) => c.name || c.type || '';
</script>

<div class="crew">
  <div class="split">
    <section class="now" style="flex-basis:{split * 100}%">
      <div class="label">Now</div>
      {#if isTmix}
        {#if tlive?.current}
          <div class="run tmix" style:border-left-color={CUE_COLOURS[tlive.current.colour] ?? 'transparent'}>
            <span class="rn">{tlive.current.number}</span>
            <span class="rname">{tlive.current.text}</span>
            <span class="rtime ago">{ago(tlive.current.at, now)}</span>
          </div>
        {:else}
          <p class="none">Waiting for a cue to fire.</p>
        {/if}
      {:else}
        {#each runningCues.slice(0, MAX_RUNNING) as c (c.id)}
          {@const t = timing(c)}
          {@const v = shown(c, t)}
          <button
            class="run"
            class:paused={t.paused}
            class:group={c.isGroup}
            class:flipped={!!flipped[c.id]}
            onclick={() => flip(c.id)}
            title={t.left ? 'Tap to see the other time' : ''}
            aria-label="Cue {c.number} {cueName(c)}: {t.played} played{t.left ? `, ${t.left.slice(1)} left` : ''}"
          >
            <span class="rn">{c.number}</span>
            <span class="rname">{cueName(c)}{t.paused ? ' (paused)' : ''}</span>
            <span class="rtime">
              {v.main}{#if v.label}<small>{v.label}</small>{/if}{#if v.extra}<span class="extra">{v.extra}</span>{/if}
            </span>
            {#if t.progress != null}<div class="bar"><div style:width="{t.progress * 100}%"></div></div>{/if}
          </button>
        {:else}
          {#if eosDone}
            <div class="run done">
              <span class="rn">{eosDone.number}</span>
              <span class="rname">{cueName(eosDone)}</span>
              <span class="rtime ago">complete</span>
            </div>
          {:else}
            <p class="none">Nothing running.</p>
          {/if}
        {/each}
        {#if runningCues.length > MAX_RUNNING}<div class="more">+{runningCues.length - MAX_RUNNING} more running</div>{/if}
      {/if}
    </section>

    <Splitter bind:value={split} fraction vertical={false} min={0.2} maxFraction={0.85} reset={0.6} label="Resize Now and Up next" />

    <section class="next">
      <div class="label">Up next</div>
      {#if isTmix}
        {#if (tlive?.history.length ?? 0) > 1}
          <div class="earlier">
            Before that:
            {#each tlive!.history.slice(1, 4) as c, i (c.at + ':' + i)}<span class="q">{c.number}</span>{/each}
          </div>
        {/if}
        <p class="none small">TheatreMix doesn't report its next cue.</p>
      {:else if standby}
        <div class="standby">
          <span class="sb">Standby</span>
          <span class="rn">{standby.number}</span>
          <span class="sname">{cueName(standby)}</span>
          <span class="len">{length(standby)}</span>
        </div>
        {#each after as c (c.id)}
          <div class="then">
            <span class="rn">{c.number}</span>
            <span class="sname">{cueName(c)}</span>
            <span class="len">{length(c)}</span>
          </div>
        {/each}
      {:else}
        <p class="none">Nothing on standby.</p>
      {/if}
    </section>
  </div>
</div>

<style>
  /* Sizes follow the panel (container query units), not the window. */
  .crew { height: 100%; display: flex; flex-direction: column; container-type: size; }
  .split { flex: 1; min-height: 0; display: flex; flex-direction: column; }
  section { min-height: 0; overflow-y: auto; padding: 1.5cqh 3cqw; display: flex; flex-direction: column; gap: 6px; }
  .now { flex-grow: 0; flex-shrink: 0; }
  .next { flex: 1 1 0; background: var(--s-card, #0c0c0e); }
  .label { font-size: calc(var(--s-scale, 1) * clamp(11px, min(2cqw, 3cqh), 16px)); text-transform: uppercase; letter-spacing: 0.08em; color: var(--dim); }
  .run { position: relative; display: flex; align-items: baseline; gap: 2cqw; padding: 8px 12px 12px; background: var(--running); border-radius: 8px; font-size: calc(var(--s-scale, 1) * clamp(16px, min(5cqw, 7cqh), 40px)); overflow: hidden; flex-shrink: 0; }
  .run.group { background: color-mix(in srgb, var(--running) 50%, var(--s-panel, #050506)); opacity: 0.75; font-size: calc(var(--s-scale, 1) * clamp(13px, min(3cqw, 4.5cqh), 26px)); }
  .run.paused { background: color-mix(in srgb, var(--warn) 20%, var(--s-panel, #050506)); }
  .run.done { background: var(--s-card, #111); }
  .run.tmix { background: var(--s-card, #111); border-left: 6px solid transparent; }
  .rn { color: var(--warn); min-width: 3ch; font-variant-numeric: tabular-nums; }
  .rname, .sname { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .rtime { font-variant-numeric: tabular-nums; font-weight: 600; color: var(--text); white-space: nowrap; }
  .rtime small { font-size: 0.45em; font-weight: 500; text-transform: uppercase; letter-spacing: 0.06em; margin-left: 0.35em; color: var(--dim); }
  .rtime .extra { margin-left: 0.6em; font-weight: 400; opacity: 0.75; }
  /* Running cues are buttons (tap to see the other time), drawn like the other rows. */
  button.run { width: 100%; font-family: inherit; color: inherit; text-align: left; border: none; cursor: pointer; -webkit-tap-highlight-color: transparent; }
  button.run.flipped { box-shadow: inset 0 0 0 2px var(--accent); }
  /* Keep the row colours under the app-wide button:hover. */
  .crew button.run { background: var(--running); }
  .crew button.run.group { background: color-mix(in srgb, var(--running) 50%, var(--s-panel, #050506)); }
  .crew button.run.paused { background: color-mix(in srgb, var(--warn) 20%, var(--s-panel, #050506)); }
  .rtime.ago { font-weight: 400; color: var(--dim); font-size: 0.6em; }
  .run.paused .rtime { color: var(--warn); }
  .bar { position: absolute; left: 0; right: 0; bottom: 0; height: 4px; background: var(--s-line, rgba(255, 255, 255, 0.08)); }
  .bar div { height: 100%; background: var(--live); }
  .more { color: var(--dim); font-size: calc(var(--s-scale, 1) * 13px); padding-left: 12px; }
  .standby { display: flex; align-items: baseline; gap: 2cqw; font-size: calc(var(--s-scale, 1) * clamp(15px, min(4.4cqw, 6cqh), 34px)); color: color-mix(in srgb, var(--accent) 55%, var(--text)); padding: 6px 12px; background: var(--playhead); border-radius: 8px; }
  .sb { font-size: 0.5em; text-transform: uppercase; letter-spacing: 0.08em; border: 1px solid color-mix(in srgb, var(--accent) 60%, transparent); border-radius: 4px; padding: 1px 6px; align-self: center; }
  .then { display: flex; align-items: baseline; gap: 2cqw; font-size: calc(var(--s-scale, 1) * clamp(13px, min(3.2cqw, 4.5cqh), 24px)); color: var(--text); opacity: 0.85; padding: 2px 12px; }
  .len { color: var(--dim); font-variant-numeric: tabular-nums; font-size: 0.8em; }
  .earlier { color: var(--dim); font-size: calc(var(--s-scale, 1) * clamp(13px, min(3cqw, 4.5cqh), 22px)); display: flex; gap: 10px; align-items: baseline; }
  .q { color: var(--warn); }
  .none { color: var(--dim); margin: 0; font-size: calc(var(--s-scale, 1) * clamp(14px, min(3.6cqw, 5cqh), 28px)); }
  .none.small { font-size: calc(var(--s-scale, 1) * clamp(12px, min(2.6cqw, 3.6cqh), 18px)); }
</style>
