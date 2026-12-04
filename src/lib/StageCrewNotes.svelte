<!--
  Stage view panel "Stage Crew notes": the notes of every device (or the ones
  chosen in Arrange mode) in one place.
  - Now & next: one card per device, the note in effect large, the next note
    below it (flagged "Get ready" when crew must act before the GO, "Next GO"
    when its cue is on standby), or "No upcoming note".
  - Every note: all notes, grouped by show, the current one highlighted.
-->
<script lang="ts">
  import { app, currentScope, displayName, formatCueTime, kindLabel, noteCue, notesFor, standbyIds } from './store.svelte';
  import type { Panel } from './stage.svelte';
  import type { Device, Note, QlabLive } from './types';

  let { panel, devices }: { panel: Panel; devices: Device[] } = $props();

  const shown = $derived(devices.filter((d) => !panel.include || panel.include.includes(d.config.id)));

  /** Per device: its show, notes, and the notes in effect and next. */
  const rows = $derived(
    shown
      .map((d) => {
        const scope = currentScope(d);
        const notes = scope ? notesFor(scope) : [];
        const active = scope ? app.active[scope.id] : undefined;
        const current = app.notes.find((n) => n.id === active?.noteId);
        const next = app.notes.find((n) => n.id === active?.nextNoteId);
        const onStandby = !!next && !!scope && standbyIds(d, scope.id).includes(next.cueId);
        return { d, scope, notes, active, current, next, onStandby, getReady: onStandby && next?.trigger === 'standby' };
      })
      .filter((r) => r.notes.length > 0),
  );

  /** Seconds until a timed note goes up, while its cue is running (QLab). */
  function untilDue(d: Device, n: Note): number | null {
    if (!n.at || d.config.kind !== 'qlab') return null;
    const el = (d.live as QlabLive | null)?.workspaces?.[n.scope]?.elapsed?.[n.cueId];
    return el == null ? null : Math.max(0, n.at - el);
  }

  let body: HTMLElement | undefined = $state();
  // "Every note": keep each show's current note in view.
  $effect(() => {
    if (panel.notesMode !== 'all' || !body) return;
    for (const r of rows) {
      const id = r.active?.noteId;
      if (id) body.querySelector(`[data-id="${CSS.escape(id)}"]`)?.scrollIntoView({ block: 'nearest', behavior: 'smooth' });
    }
  });
</script>

<div class="cn" bind:this={body}>
  {#if rows.length === 0}
    <p class="empty">No Stage Crew notes {shown.length < devices.length ? 'for the devices chosen' : 'yet'}.</p>
  {:else if panel.notesMode === 'all'}
    {#each rows as r (r.d.config.id)}
      <section class="show">
        <h3><span class="dot {r.d.status.state}"></span> {r.scope?.name || displayName(r.d)} <span class="kind">{kindLabel(r.d.config.kind)}</span></h3>
        {#each r.notes as n (n.id)}
          <div class="n" data-id={n.id} class:cur={n.id === r.active?.noteId} class:nxt={n.id === r.active?.nextNoteId}>
            <div class="q">
              {noteCue(n)}
              {#if n.id === r.active?.noteId}<span class="tag now">now</span>{:else if n.id === r.active?.nextNoteId}<span class="tag">next</span>{/if}
              {#if n.trigger === 'standby'}<span class="tag">before the GO</span>{/if}
            </div>
            {#if n.title}<div class="title">{n.title}</div>{/if}
            {#if n.body}<div class="body">{n.body}</div>{/if}
          </div>
        {/each}
      </section>
    {/each}
  {:else}
    <div class="cards">
      {#each rows as r (r.d.config.id)}
        <article class:ready={r.getReady}>
          <h3><span class="dot {r.d.status.state}"></span> {r.scope?.name || displayName(r.d)} <span class="kind">{kindLabel(r.d.config.kind)}</span></h3>
          {#if r.current}
            <div class="since">{noteCue(r.current)}{r.current.cueName ? ` · ${r.current.cueName}` : ''}{r.active?.inferred ? ' · from playhead' : ''}</div>
            {#if r.current.title}<div class="ntitle">{r.current.title}</div>{/if}
            {#if r.current.body}<p class="nbody">{r.current.body}</p>{/if}
          {:else}
            <p class="none">No note right now.</p>
          {/if}
          {#if r.next}
            {@const due = untilDue(r.d, r.next)}
            <div class="next">
              <div class="nl">
                Up next · {noteCue(r.next)}{r.next.cueName ? ` · ${r.next.cueName}` : ''}
                {#if due != null}<span class="go-tag">in {formatCueTime(due) || '0:00'}</span>
                {:else if r.getReady}<span class="ready-tag">Get ready: before the GO</span>
                {:else if r.onStandby}<span class="go-tag">Next GO</span>{/if}
              </div>
              {#if r.next.title}<div class="nt">{r.next.title}</div>{/if}
              {#if r.next.body}<p class="nb">{r.next.body}</p>{/if}
            </div>
          {:else}
            <div class="next empty-next">No upcoming note</div>
          {/if}
        </article>
      {/each}
    </div>
  {/if}
</div>

<style>
  .cn { height: 100%; overflow-y: auto; container-type: inline-size; padding: 8px; box-sizing: border-box; }
  .empty { color: var(--dim); padding: 12px; margin: 0; }
  h3 { margin: 0 0 6px; font-size: calc(var(--s-scale, 1) * clamp(12px, 2.2cqw, 18px)); font-weight: 500; color: var(--dim); display: flex; align-items: center; gap: 8px; }
  .kind { font-size: 0.75em; text-transform: uppercase; letter-spacing: 0.06em; opacity: 0.7; }
  /* Now & next: cards side by side when there's room. */
  .cards { display: grid; gap: 8px; grid-template-columns: repeat(auto-fit, minmax(min(100%, 280px), 1fr)); }
  article { background: var(--s-card, #0d0d10); border: 1px solid var(--s-line, #222226); border-radius: 10px; padding: 10px 14px; display: flex; flex-direction: column; gap: 4px; min-width: 0; }
  article.ready { border-color: var(--warn); box-shadow: inset 4px 0 0 var(--warn); }
  .since { color: var(--accent); font-size: calc(var(--s-scale, 1) * clamp(13px, 2.2cqw, 22px)); }
  .ntitle { font-size: calc(var(--s-scale, 1) * clamp(20px, 4.4cqw, 56px)); font-weight: 600; line-height: 1.1; }
  .nbody { margin: 0; font-size: calc(var(--s-scale, 1) * clamp(16px, 3.2cqw, 40px)); line-height: 1.3; white-space: pre-wrap; color: var(--s-note, #f0f0f0); }
  .none { color: var(--dim); margin: 0; font-size: calc(var(--s-scale, 1) * clamp(14px, 2.6cqw, 28px)); }
  .next { margin-top: 8px; padding: 8px 10px; border-radius: 8px; background: color-mix(in srgb, var(--warn) 7%, var(--s-panel, #050506)); border: 1px solid color-mix(in srgb, var(--warn) 22%, var(--s-panel, #050506)); display: flex; flex-direction: column; gap: 3px; color: var(--s-note, #cfcfcf); }
  .nl { color: var(--warn); font-size: calc(var(--s-scale, 1) * clamp(12px, 2cqw, 20px)); text-transform: uppercase; letter-spacing: 0.05em; display: flex; flex-wrap: wrap; gap: 8px; align-items: center; }
  .nt { font-size: calc(var(--s-scale, 1) * clamp(16px, 3cqw, 36px)); font-weight: 600; line-height: 1.15; color: var(--s-note, #e6e6e6); }
  .nb { margin: 0; font-size: calc(var(--s-scale, 1) * clamp(13px, 2.4cqw, 28px)); line-height: 1.3; white-space: pre-wrap; }
  .ready-tag { text-transform: none; letter-spacing: 0; color: #000; background: var(--warn); border-radius: 4px; padding: 0 6px; font-weight: 700; font-size: 0.8em; }
  .go-tag { text-transform: none; letter-spacing: 0; color: var(--warn); border: 1px solid var(--warn); border-radius: 4px; padding: 0 6px; font-size: 0.8em; }
  .next.empty-next { color: var(--dim); background: none; border-style: dashed; border-color: var(--s-line, #2a2a2e); font-size: calc(var(--s-scale, 1) * clamp(12px, 2cqw, 20px)); }
  /* Every note */
  .show { margin-bottom: 12px; }
  .n { padding: 0.45em 0.7em; margin-bottom: 6px; border-radius: 8px; background: var(--s-card, #111); border: 1px solid transparent; font-size: calc(var(--s-scale, 1) * clamp(13px, 2.4cqw, 22px)); }
  .n.cur { border-color: var(--accent); background: var(--playhead, #16202e); }
  .n.nxt { border-color: var(--s-line, #3a3a3e); }
  .q { color: var(--warn); font-size: 0.75em; display: flex; gap: 6px; align-items: center; flex-wrap: wrap; }
  .tag { font-size: 0.9em; color: var(--dim); border: 1px solid var(--s-line, #3a3a3e); border-radius: 4px; padding: 0 5px; }
  .tag.now { color: #000; background: var(--accent); border-color: var(--accent); }
  .title { font-weight: 600; font-size: 1.1em; margin-top: 2px; }
  .body { white-space: pre-wrap; color: var(--s-note, #d6d6d6); margin-top: 2px; line-height: 1.3; }
</style>
