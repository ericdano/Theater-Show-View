<!--
  Stage view panel "Cue list" for one device: a read-only list that keeps the
  cue on standby in view, with running cues counting down and ◆ on cues that
  have a Stage Crew note.
-->
<script lang="ts">
  import { app, CUE_COLOURS, currentScope, formatQlabTime, formatTime, standbyIds } from './store.svelte';
  import type { TmixLive } from './types';
  import { smoothElapsed } from './countdown.svelte';
  import type { CueRow, Device, EosLive, QlabLive } from './types';

  let { device }: { device: Device } = $props();

  const scope = $derived(currentScope(device));
  const list = $derived(scope?.lists.find((l) => l.id === app.view[device.config.id]?.list) ?? scope?.lists[0]);
  const isQlab = $derived(device.config.kind === 'qlab');
  const qlive = $derived(isQlab && scope ? (device.live as QlabLive | null)?.workspaces?.[scope.id] : undefined);
  const elive = $derived(!isQlab ? (device.live as EosLive | null) : undefined);
  const elapsedNow = smoothElapsed(() => qlive);
  const standby = $derived(new Set(scope ? standbyIds(device, scope.id) : []));
  const running = $derived(new Set(isQlab ? [...(qlive?.running ?? []), ...(qlive?.paused ?? [])] : elive?.active && elive.active.percent < 1 ? [elive.active.id] : []));
  const noted = $derived(new Set(app.notes.filter((n) => n.scope === scope?.id).map((n) => n.cueId)));
  const currentNoteCue = $derived(app.notes.find((n) => n.id === (scope ? app.active[scope.id]?.noteId : undefined))?.cueId);

  function time(c: CueRow): string {
    if (isQlab) {
      const el = elapsedNow(c.id);
      if (el == null || !c.duration) return c.duration ? formatQlabTime(c.duration) : '';
      return '-' + formatQlabTime(Math.max(0, c.duration - el));
    }
    if (elive?.active?.id === c.id && c.duration) return '-' + formatTime(Math.max(0, c.duration * (1 - elive.active.percent)));
    return formatTime(c.duration);
  }

  // TheatreMix has no cue list: show the cues that fired, latest first.
  const tmixHistory = $derived(device.config.kind === 'theatremix' ? ((device.live as TmixLive | null)?.history ?? []) : null);
  const clock = (ms: number) => new Date(ms).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });

  let body: HTMLElement | undefined = $state();
  let last = '';
  $effect(() => {
    const target = list?.cues.find((c) => standby.has(c.id))?.id ?? '';
    if (target && target !== last && body) {
      last = target;
      body.querySelector(`[data-id="${CSS.escape(target)}"]`)?.scrollIntoView({ block: 'center', behavior: 'smooth' });
    }
  });
</script>

<div class="cues" bind:this={body}>
  {#if tmixHistory}
    <div class="lname">Fired, latest first</div>
    {#each tmixHistory as c, i (c.at + ':' + i)}
      <div class="row" class:running={i === 0}>
        <span class="mark" class:cur={currentNoteCue === c.number}>{noted.has(c.number) ? '◆' : ''}</span>
        <span class="num" style:border-left="4px solid {CUE_COLOURS[c.colour] ?? 'transparent'}" style:padding-left="4px">{c.number}</span>
        <span class="name">{c.text}</span>
        <span class="t">{clock(c.at)}</span>
      </div>
    {:else}
      <p class="dim pad">No cues have fired since Cue View connected.</p>
    {/each}
  {:else if !list}
    <p class="dim pad">No cues yet.</p>
  {:else}
    {#if scope && scope.lists.length > 1}<div class="lname">{list.name || 'Untitled list'}</div>{/if}
    {#each list.cues as c (c.id)}
      <div class="row" data-id={c.id} class:standby={standby.has(c.id)} class:running={running.has(c.id)} class:group={c.isGroup} class:off={c.armed === false}>
        <span class="mark" class:cur={currentNoteCue === c.id}>{noted.has(c.id) ? '◆' : ''}</span>
        <span class="num">{c.number}</span>
        <span class="name" style:padding-left="{c.depth * 1.2}em">{c.name || (isQlab ? c.type : '')}</span>
        <span class="t">{time(c)}</span>
      </div>
    {:else}
      <p class="dim pad">This list is empty.</p>
    {/each}
  {/if}
</div>

<style>
  .cues { height: 100%; overflow-y: auto; container-type: inline-size; font-size: clamp(13px, 3.2cqw, 26px); }
  .lname { padding: 4px 10px; color: var(--dim); font-size: 0.7em; text-transform: uppercase; letter-spacing: 0.06em; }
  .row { display: flex; gap: 0.6em; align-items: baseline; padding: 0.25em 0.6em; border-bottom: 1px solid #1c1c1f; }
  .row.standby { background: var(--playhead); }
  .row.running { background: var(--running); }
  .row.group { font-weight: 600; }
  .row.off { opacity: 0.45; }
  .mark { width: 1em; color: var(--warn); font-size: 0.8em; }
  .mark.cur { color: var(--accent); }
  .num { min-width: 3ch; color: var(--warn); font-variant-numeric: tabular-nums; }
  .name { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .t { font-variant-numeric: tabular-nums; color: var(--dim); }
  .row.running .t { color: #e8ffe4; font-weight: 600; }
  .pad { padding: 10px; }
</style>
