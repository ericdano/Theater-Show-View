<script lang="ts">
  import { app, currentScope, displayName, formatQlabTime, formatTime, standbyIds } from './store.svelte';
  import { smoothElapsed } from './countdown.svelte';
  import type { CueRow, Device, EosLive, QlabLive } from './types';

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

  // Running cues with their time left, in cue-list order.
  const isQlab = $derived(device.config.kind === 'qlab');
  const qlive = $derived(isQlab && scope ? (device.live as QlabLive | null)?.workspaces?.[scope.id] : undefined);
  const elive = $derived(!isQlab ? (device.live as EosLive | null) : undefined);
  const elapsedNow = smoothElapsed(() => qlive);
  const MAX_SHOWN = 4;

  const runningCues = $derived.by(() => {
    if (!scope) return [] as CueRow[];
    const ids = new Set(isQlab ? [...(qlive?.running ?? []), ...(qlive?.paused ?? [])] : elive?.active && elive.active.percent < 1 ? [elive.active.id] : []);
    if (ids.size === 0) return [];
    const out: CueRow[] = [];
    const seen = new Set<string>();
    for (const l of scope.lists)
      for (const c of l.cues)
        if (ids.has(c.id) && !seen.has(c.id)) {
          seen.add(c.id);
          out.push(c);
        }
    // Groups run as long as their children; show the cues doing the work first.
    return out.sort((a, b) => Number(!!a.isGroup) - Number(!!b.isGroup));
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

  {#if runningCues.length}
    <section class="running" aria-label="Running cues">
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
    </section>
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
  .running { display: grid; gap: 6px; padding: 8px 5vw 0; }
  .run { position: relative; display: flex; align-items: baseline; gap: 16px; padding: 8px 14px 12px; background: #0f1f12; border-radius: 8px; font-size: clamp(16px, 2.2vw, 30px); overflow: hidden; }
  .run.group { background: #121512; opacity: 0.75; font-size: clamp(14px, 1.6vw, 22px); }
  .run.paused { background: #2a2410; }
  .rn { color: var(--warn); min-width: 3ch; font-variant-numeric: tabular-nums; }
  .rname { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .rtime { font-variant-numeric: tabular-nums; font-weight: 600; color: #e8ffe4; }
  .run.paused .rtime { color: #f3d9a4; }
  .bar { position: absolute; left: 0; right: 0; bottom: 0; height: 4px; background: rgba(255, 255, 255, 0.08); }
  .bar div { height: 100%; background: var(--live); }
  .more { color: var(--dim); font-size: 14px; padding-left: 14px; }
  footer { display: flex; gap: 16px; align-items: baseline; padding: 14px 5vw; background: #111; font-size: clamp(16px, 2.2vw, 28px); }
  .label { color: var(--warn); white-space: nowrap; }
</style>
