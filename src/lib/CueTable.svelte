<script lang="ts">
  import { app, canEdit, editNoteForCue, formatQlabTime, formatTime, standbyIds } from './store.svelte';
  import type { CueList, CueRow, Device, EosLive, QlabLive, Scope } from './types';

  let { device, scope, list }: { device: Device; scope: Scope; list: CueList } = $props();

  const isQlab = $derived(device.config.kind === 'qlab');
  const qlive = $derived(isQlab ? (device.live as QlabLive | null)?.workspaces?.[scope.id] : undefined);
  const elive = $derived(!isQlab ? (device.live as EosLive | null) : undefined);
  const standby = $derived(new Set(standbyIds(device, scope.id)));
  const running = $derived(new Set(qlive?.running ?? []));
  const paused = $derived(new Set(qlive?.paused ?? []));
  const noted = $derived(new Set(app.notes.filter((n) => n.scope === scope.id).map((n) => n.cueId)));
  const activeNoteCue = $derived.by(() => {
    const id = app.active[scope.id]?.noteId;
    return app.notes.find((n) => n.id === id)?.cueId;
  });

  let body: HTMLElement | undefined = $state();
  let lastScrolled = '';

  // Keep the standby cue in view as the show runs.
  $effect(() => {
    const target = [...standby].find((id) => list.cues.some((c) => c.id === id)) ?? '';
    if (target && target !== lastScrolled && body) {
      lastScrolled = target;
      body.querySelector(`[data-id="${CSS.escape(target)}"]`)?.scrollIntoView({ block: 'center', behavior: 'smooth' });
    }
  });

  // Smooth countdown: QLab's elapsed time arrives roughly every 100 ms, so
  // between readings we advance it on the local clock. Each new reading
  // re-anchors it; extrapolation is capped so a stalled feed can't run ahead.
  const MAX_EXTRAPOLATE = 0.4;
  const anchors = new Map<string, { e: number; t: number }>();
  let clock = $state(performance.now());

  $effect(() => {
    const el = qlive?.elapsed ?? {};
    const t = performance.now();
    for (const [id, e] of Object.entries(el)) {
      const a = anchors.get(id);
      if (!a || a.e !== e) anchors.set(id, { e, t });
    }
    for (const id of [...anchors.keys()]) if (!(id in el)) anchors.delete(id);
  });

  // Redraw every frame only while something is running.
  $effect(() => {
    if (running.size === 0) return;
    let raf = requestAnimationFrame(function frame() {
      clock = performance.now();
      raf = requestAnimationFrame(frame);
    });
    return () => cancelAnimationFrame(raf);
  });

  function elapsedNow(id: string): number | undefined {
    const e = qlive?.elapsed[id];
    if (e == null) return undefined;
    const a = anchors.get(id);
    if (!a || paused.has(id) || !running.has(id)) return e;
    return a.e + Math.min(Math.max(0, (clock - a.t) / 1000), MAX_EXTRAPOLATE);
  }

  function progress(c: CueRow): number | null {
    if (isQlab) {
      const el = elapsedNow(c.id);
      if (el == null || !c.duration) return null;
      return Math.min(1, el / c.duration);
    }
    if (elive?.active?.id === c.id) return Math.min(1, elive.active.percent);
    return null;
  }

  function remaining(c: CueRow): string {
    const el = elapsedNow(c.id);
    if (el == null || !c.duration) return formatQlabTime(c.duration ?? 0);
    return '-' + formatQlabTime(Math.max(0, c.duration - el));
  }

  const colorMap: Record<string, string> = {
    red: '#a8322b', orange: '#b8651a', yellow: '#b09a17', green: '#3c8a2e', blue: '#2a5fa8',
    purple: '#6e3ba0', none: 'transparent',
  };
</script>

<div class="wrap" bind:this={body}>
  <table>
    <thead>
      <tr>
        <th class="n"></th>
        <th class="num">#</th>
        <th>Name</th>
        {#if isQlab}
          <th class="t">Pre</th><th class="t">Action</th><th class="t">Post</th>
        {:else}
          <th class="t">Time</th><th class="t">Follow</th><th class="t">Hang</th><th class="f">Flags</th>
        {/if}
      </tr>
    </thead>
    <tbody>
      {#each list.cues as c (c.id)}
        {@const p = progress(c)}
        <tr
          data-id={c.id}
          class:standby={standby.has(c.id)}
          class:running={running.has(c.id) || (elive?.active?.id === c.id && (elive.active.percent ?? 0) < 1)}
          class:active={elive?.active?.id === c.id}
          class:paused={paused.has(c.id)}
          class:disarmed={c.armed === false}
          class:broken={c.broken}
          class:group={c.isGroup}
        >
          <td class="n">
            <button
              class="note-btn"
              disabled={!canEdit()}
              class:has={noted.has(c.id)}
              class:current={activeNoteCue === c.id}
              title={!canEdit() ? (noted.has(c.id) ? 'Has a Stage Crew note' : '') : noted.has(c.id) ? 'Edit Stage Crew note' : 'Add a Stage Crew note starting at this cue'}
              onclick={() => editNoteForCue(scope, c)}>{noted.has(c.id) ? '◆' : '◇'}</button>
          </td>
          <td class="num">
            {#if c.color && c.color !== 'none'}<span class="swatch" style:background={colorMap[c.color] ?? c.color}></span>{/if}
            {c.number}
          </td>
          <td class="name" style:padding-left="{8 + c.depth * 18}px">
            {c.name || (isQlab ? c.type : '')}
            {#if c.notes}<div class="cue-notes">{c.notes}</div>{/if}
            {#if p != null}<div class="bar"><div style:width="{p * 100}%"></div></div>{/if}
          </td>
          {#if isQlab}
            <td class="t" class:zero={!c.preWait}>{formatQlabTime(c.preWait ?? 0)}</td>
            <td class="t" class:zero={!c.duration && !qlive?.elapsed[c.id]}>{remaining(c)}</td>
            <td class="t" class:zero={!c.postWait}>{formatQlabTime(c.postWait ?? 0)}{c.continueMode === 1 ? ' ↓' : c.continueMode === 2 ? ' ↘' : ''}</td>
          {:else}
            <td class="t">{formatTime(c.duration)}</td>
            <td class="t">{c.follow != null && c.follow >= 0 ? formatTime(c.follow) : ''}</td>
            <td class="t">{c.hang != null && c.hang >= 0 ? formatTime(c.hang) : ''}</td>
            <td class="f">{[c.mark && 'M', c.block && 'B', c.assert && 'A', (c.parts ?? 0) > 1 && 'P'].filter(Boolean).join(' ')}</td>
          {/if}
        </tr>
      {:else}
        <tr><td colspan="7" class="dim empty">This list is empty.</td></tr>
      {/each}
    </tbody>
  </table>
</div>

<style>
  .wrap { overflow: auto; flex: 1; }
  table { width: 100%; border-collapse: collapse; table-layout: fixed; font-size: 15px; }
  thead th { position: sticky; top: 0; background: var(--bg2); color: var(--dim); font-weight: 500; font-size: 12px; text-align: left; padding: 6px 8px; border-bottom: 1px solid #3a3a3e; z-index: 1; }
  td { padding: 6px 8px; border-bottom: 1px solid #242427; vertical-align: top; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .n { width: 34px; padding: 4px; text-align: center; }
  .num { width: 80px; }
  .t { width: 100px; text-align: right; font-variant-numeric: tabular-nums; }
  .t.zero { color: #55555a; }
  .f { width: 70px; color: var(--dim); }
  .name { position: relative; }
  .cue-notes { font-size: 12px; color: var(--dim); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .swatch { display: inline-block; width: 8px; height: 8px; border-radius: 2px; margin-right: 4px; }
  tr.group td { font-weight: 600; }
  tr.standby td { background: var(--playhead); }
  tr.running td { background: var(--running); }
  tr.paused td { background: #4a3d16; }
  tr.disarmed td { opacity: 0.45; }
  tr.broken .name { color: var(--bad); }
  .bar { position: absolute; left: 0; right: 0; bottom: 0; height: 3px; background: rgba(255, 255, 255, 0.08); }
  .bar div { height: 100%; background: var(--live); }
  .note-btn:disabled { cursor: default; }
  .note-btn:disabled:not(.has):not(.current) { visibility: hidden; }
  .note-btn { background: none; border: none; padding: 0 4px; color: #4a4a4f; font-size: 14px; }
  tr:hover .note-btn { color: var(--dim); }
  .note-btn.has { color: var(--warn); }
  .note-btn.current { color: var(--accent); }
  .empty { text-align: center; padding: 30px; }
</style>
