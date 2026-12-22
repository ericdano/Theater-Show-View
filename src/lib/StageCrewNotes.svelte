<!--
  Stage view panel "Deck Crew notes": the notes of every device (or the ones
  chosen in Arrange mode) in one place.
  - Now & next: one card per device, the note in effect large, the next note
    below it (flagged "Get ready" when crew must act before the GO, "Next GO"
    when its cue is on standby), or "No upcoming note".
  - Every note: all notes, grouped by show, the current one highlighted.
  Every note on the cue goes up together, under faint lines. The script's
  Deck Crew cues (no device) get a card of their own; while the script is
  followed it says how many lines away its next notes are.
  In "Every note", a faint line tagged with the cue separates each cue's notes.
-->
<script lang="ts">
  import { CREW_SCOPE, app, crewOf, crewTitle, currentScope, displayName, formatCueTime, kindLabel, noteCue, notesFor, standbyIds } from './store.svelte';
  import type { Panel } from './stage.svelte';
  import type { ActiveNote, Device, Note, QlabLive } from './types';

  let { panel, devices }: { panel: Panel; devices: Device[] } = $props();

  const shown = $derived(devices.filter((d) => !panel.include || panel.include.includes(d.config.id)));

  interface Row {
    key: string;
    /** Absent for the script's Deck Crew cues. */
    d?: Device;
    name: string;
    kind: string;
    dot: string;
    notes: Note[];
    active?: ActiveNote;
    current?: Note;
    next?: Note;
    /** Deck Crews: the notes after the next one (with lines to go while the script is followed). */
    later: Note[];
    /** A Deck Crew's colour. */
    colour?: string;
    onStandby: boolean;
    getReady: boolean;
  }

  /** Per device (and the script's Deck Crew cues): name, notes, and the notes in effect and next. */
  const rows = $derived.by(() => {
    const list: Row[] = shown.map((d) => {
      const scope = currentScope(d);
      const notes = scope ? notesFor(scope) : [];
      const active = scope ? app.active[scope.id] : undefined;
      const next = app.notes.find((n) => n.id === active?.nextNoteId);
      const onStandby = !!next && !!scope && standbyIds(d, scope.id).includes(next.cueId);
      return {
        key: d.config.id, d, name: scope?.name || displayName(d), kind: kindLabel(d.config.kind), dot: d.status.state, notes, active,
        current: app.notes.find((n) => n.id === active?.noteId), next, later: [], onStandby,
        getReady: onStandby && next?.trigger === 'standby',
      };
    });
    if (!panel.hideCrewCues) {
      // One card per Deck Crew, worked out from the show's line: the note in
      // effect is the crew's last note at or before it, the next one after it.
      const marks = new Map(app.marks.filter((m) => m.deviceKind === 'crew').map((m) => [m.cueId, m]));
      const lineAt = (n: Note) => {
        const m = marks.get(n.cueId);
        return m ? (place.get(m.blockId) ?? Infinity) : Infinity;
      };
      const order = (n: Note) => {
        const m = marks.get(n.cueId);
        return m ? lineAt(n) * 1e6 + m.at : Infinity;
      };
      const here = app.scriptLive.line == null ? undefined : place.get(app.scriptLive.line);
      const reached = (n: Note) => here != null && lineAt(n) <= here;
      const all = app.notes.filter((n) => n.scope === CREW_SCOPE);
      for (const c of app.crews) {
        if (panel.crews && !panel.crews.includes(c.letter)) continue;
        const notes = all.filter((n) => crewOf(marks.get(n.cueId)?.crew).letter === c.letter).sort((a, b) => order(a) - order(b));
        if (!notes.length) continue;
        const last = notes.filter(reached).at(-1);
        // The first note on that cue (the others go up with it).
        const current = last && notes.find((n) => n.cueId === last.cueId);
        const next = notes.find((n) => !reached(n));
        // On standby: the crew's very next cue in the script has this note.
        const nextCue = [...marks.values()]
          .filter((m) => crewOf(m.crew).letter === c.letter && (here == null || (place.get(m.blockId) ?? -1) > here))
          .sort((a, b) => (place.get(a.blockId) ?? 0) - (place.get(b.blockId) ?? 0) || a.at - b.at)[0];
        const onStandby = !!next && next.cueId === nextCue?.cueId;
        const active: ActiveNote = { noteId: current?.id ?? null, cueId: current?.cueId ?? null, inferred: false, manual: false, nextNoteId: next?.id ?? null };
        list.push({
          key: `crew:${c.letter}`, name: crewTitle(c), kind: '', dot: '', colour: c.colour, notes, active, current, next,
          later: laterThan(notes, next), onStandby, getReady: onStandby && next?.trigger === 'standby',
        });
      }
    }
    return list.filter((r) => r.notes.length > 0);
  });

  /** How many notes after the next one a card lists. */
  const LATER = 2;

  /** The script's notes on the crew cues after `next`'s, to list below it. */
  function laterThan(notes: Note[], next: Note | undefined): Note[] {
    const i = next ? notes.indexOf(next) : -1;
    if (i < 0) return [];
    return notes
      .slice(i + 1)
      .filter((n) => n.cueId !== next?.cueId)
      .filter((n) => {
        const k = linesTo(n);
        return k == null || k > 0;
      })
      .slice(0, LATER);
  }

  /** The other notes on the same cue that go up with `n` (untimed ones, as `n` is). */
  const alsoOn = (r: Row, n: Note) => (n.at ? [] : r.notes.filter((o) => o.id !== n.id && o.cueId === n.cueId && !o.at));

  /** Each line's place in the script (block id → index). */
  const place = $derived(new Map((app.script?.blocks ?? []).map((b, i) => [b.id, i])));

  /** Lines from the show's line to a script note's crew cue (presses of the follower's next key), or null when not known. */
  function linesTo(n: Note): number | null {
    const here = app.scriptLive.line == null ? undefined : place.get(app.scriptLive.line);
    if (here == null || n.scope !== CREW_SCOPE) return null;
    const at = app.marks
      .filter((m) => m.scope === n.scope && m.cueId === n.cueId)
      .map((m) => place.get(m.blockId))
      .filter((p): p is number => p != null);
    if (!at.length) return null;
    return (at.find((p) => p >= here) ?? at[0]) - here;
  }

  const lines = (k: number) => (k <= 0 ? 'this line' : k === 1 ? 'in 1 line' : `in ${k} lines`);

  /** "Every note": a separator goes above a note whose cue differs from the one before. */
  const newCue = (notes: Note[], i: number) => i === 0 || notes[i - 1].cueId !== notes[i].cueId;

  /** Seconds until a timed note goes up, while its cue is running (QLab). */
  function untilDue(d: Device | undefined, n: Note): number | null {
    if (!n.at || d?.config.kind !== 'qlab') return null;
    const el = (d.live as QlabLive | null)?.workspaces?.[n.scope]?.elapsed?.[n.cueId];
    return el == null ? null : Math.max(0, n.at - el);
  }

  let body: HTMLElement | undefined = $state();
  // "Every note": keep each show's current note in view, scrolling only when
  // one changes (the rows change on every script line; a scroll each time
  // would cut short the script's own scroll in Safari's engine).
  let shownNotes = '';
  $effect(() => {
    if (panel.notesMode !== 'all' || !body) return;
    const ids = rows.map((r) => r.active?.noteId).filter((id): id is string => !!id);
    if (ids.join() === shownNotes) return;
    shownNotes = ids.join();
    for (const id of ids) body.querySelector(`[data-id="${CSS.escape(id)}"]`)?.scrollIntoView({ block: 'nearest', behavior: 'smooth' });
  });
</script>

<div class="cn" bind:this={body}>
  {#if rows.length === 0}
    <p class="empty">No Deck Crew notes {shown.length < devices.length ? 'for the devices chosen' : 'yet'}.</p>
  {:else if panel.notesMode === 'all'}
    {#each rows as r (r.key)}
      <section class="show">
        <h3><span class="dot {r.dot}" style:background={r.colour}></span> {r.name}{#if r.kind}<span class="kind">{r.kind}</span>{/if}</h3>
        {#each r.notes as n, i (n.id)}
          {#if newCue(r.notes, i)}
            <div class="sep" class:first={i === 0}><span>{noteCue({ ...n, at: null })}{n.cueName && n.cueNumber ? ` · ${n.cueName}` : ''}</span></div>
          {/if}
          <div class="n" data-id={n.id} class:cur={n.id === r.active?.noteId} class:nxt={n.id === r.active?.nextNoteId}>
            {#if n.id === r.active?.noteId || n.id === r.active?.nextNoteId || n.trigger === 'standby' || n.at}
            <div class="q">
              {#if n.id === r.active?.noteId}<span class="tag now">now</span>{:else if n.id === r.active?.nextNoteId}<span class="tag">next</span>{/if}
              {#if n.at}<span class="tag">{formatCueTime(n.at)} in</span>{/if}
              {#if n.trigger === 'standby'}<span class="tag">before the GO</span>{/if}
            </div>
            {/if}
            {#if n.title}<div class="title">{n.title}</div>{/if}
            {#if n.body}<div class="body">{n.body}</div>{/if}
          </div>
        {/each}
      </section>
    {/each}
  {:else}
    <div class="cards">
      {#each rows as r (r.key)}
        <article class:ready={r.getReady} class:crewcard={!!r.colour} style:--crew={r.colour}>
          <h3><span class="dot {r.dot}" style:background={r.colour}></span> {r.name}{#if r.kind}<span class="kind">{r.kind}</span>{/if}</h3>
          {#if r.current}
            <div class="since">{noteCue(r.current)}{r.current.cueName && r.current.cueNumber ? ` · ${r.current.cueName}` : ''}{r.active?.inferred ? (r.d ? ' · from playhead' : ' · from the script') : ''}</div>
            {#if r.current.title}<div class="ntitle">{r.current.title}</div>{/if}
            {#if r.current.body}<p class="nbody">{r.current.body}</p>{/if}
            {#each alsoOn(r, r.current) as n (n.id)}
              <div class="also">
                {#if n.title}<div class="ntitle">{n.title}</div>{/if}
                {#if n.body}<p class="nbody">{n.body}</p>{/if}
              </div>
            {/each}
          {:else}
            <p class="none">No note right now.</p>
          {/if}
          {#if r.next}
            {@const due = untilDue(r.d, r.next)}
            {@const away = linesTo(r.next)}
            <div class="next">
              <div class="nl">
                Up next · {noteCue(r.next)}{r.next.cueName && r.next.cueNumber ? ` · ${r.next.cueName}` : ''}
                {#if due != null}<span class="go-tag">in {formatCueTime(due) || '0:00'}</span>
                {:else if r.getReady}<span class="ready-tag">Get ready: before the GO</span>
                {:else if r.onStandby}<span class="go-tag">{r.d ? 'Next GO' : 'Next in the script'}</span>{/if}
                {#if away != null}<span class="lines" class:soon={away <= 3}>{lines(away)}</span>{/if}
              </div>
              {#if r.next.title}<div class="nt">{r.next.title}</div>{/if}
              {#if r.next.body}<p class="nb">{r.next.body}</p>{/if}
              {#each alsoOn(r, r.next) as n (n.id)}
                <div class="also">
                  {#if n.title}<div class="nt">{n.title}</div>{/if}
                  {#if n.body}<p class="nb">{n.body}</p>{/if}
                </div>
              {/each}
            </div>
            {#each r.later as n (n.id)}
              {@const k = linesTo(n)}
              <div class="later">
                <span class="lq">{noteCue(n)}</span>
                <span class="lt">{n.title || n.body.split('\n')[0]}</span>
                {#if k != null}<span class="lines">{lines(k)}</span>{/if}
              </div>
            {/each}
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
  .dot.crewcues { background: #b98ad0; }
  /* A Deck Crew's card: its colour down the left edge. */
  article.crewcard { box-shadow: inset 4px 0 0 var(--crew); }
  article.crewcard.ready { box-shadow: inset 4px 0 0 var(--warn); }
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
  /* Another note on the same cue: under a faint line. */
  .also { border-top: 1px solid var(--s-line, #2c2c30); margin-top: 4px; padding-top: 6px; display: flex; flex-direction: column; gap: 3px; }
  .next .also { border-top-color: color-mix(in srgb, var(--warn) 22%, var(--s-panel, #050506)); }
  .lines { text-transform: none; letter-spacing: 0; color: var(--dim); border: 1px solid var(--s-line, #3a3a3e); border-radius: 4px; padding: 0 6px; font-size: 0.8em; font-variant-numeric: tabular-nums; }
  .lines.soon { color: var(--warn); border-color: var(--warn); }
  .later { display: flex; align-items: baseline; gap: 8px; padding: 4px 10px 0; color: var(--dim); font-size: calc(var(--s-scale, 1) * clamp(12px, 2cqw, 20px)); min-width: 0; }
  .later .lq { color: var(--warn); opacity: 0.75; white-space: nowrap; }
  .later .lt { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; color: var(--s-note, #cfcfcf); }
  .later .lines { font-size: 0.85em; white-space: nowrap; }
  /* Every note */
  .show { margin-bottom: 12px; }
  /* A faint line between cues, with the cue in a small box on it. */
  .sep { display: flex; align-items: center; gap: 6px; margin: 10px 0 5px; font-size: calc(var(--s-scale, 1) * clamp(10px, 1.8cqw, 16px)); color: var(--warn); }
  .sep.first { margin-top: 2px; }
  .sep::before { content: ''; width: 10px; border-top: 1px solid var(--s-line, #2c2c30); }
  .sep::after { content: ''; flex: 1; border-top: 1px solid var(--s-line, #2c2c30); }
  .sep span { border: 1px solid var(--s-line, #2c2c30); border-radius: 4px; padding: 0 6px; background: var(--s-panel, #050506); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; max-width: 80%; }
  .n { padding: 0.45em 0.7em; margin-bottom: 6px; border-radius: 8px; background: var(--s-card, #111); border: 1px solid transparent; font-size: calc(var(--s-scale, 1) * clamp(13px, 2.4cqw, 22px)); }
  .n.cur { border-color: var(--accent); background: var(--playhead, #16202e); }
  .n.nxt { border-color: var(--s-line, #3a3a3e); }
  .q { color: var(--warn); font-size: 0.75em; display: flex; gap: 6px; align-items: center; flex-wrap: wrap; }
  .tag { font-size: 0.9em; color: var(--dim); border: 1px solid var(--s-line, #3a3a3e); border-radius: 4px; padding: 0 5px; }
  .tag.now { color: #000; background: var(--accent); border-color: var(--accent); }
  .title { font-weight: 600; font-size: 1.1em; margin-top: 2px; }
  .body { white-space: pre-wrap; color: var(--s-note, #d6d6d6); margin-top: 2px; line-height: 1.3; }
</style>
