<!--
  A script, set out as a book: headings, speakers, lyrics, stage directions,
  side-by-side sections as two columns, and cue marks in the text where each
  cue is called. Follows the show: the mark whose cue fired last is lit, and
  marks whose cue is on standby are flagged. The line the script follower is
  on is lit too, and while this app follows, tapping a line moves there. Cues
  with a Deck Crew note show ✎.
  Used by the script view (where marks can be placed and changed) and by the
  Stage view's Script panel (read-only).
-->
<script lang="ts">
  import { tick } from 'svelte';
  import { app, crewOf, crewTitle, markText } from './store.svelte';
  import type { CueMark, Script, ScriptBlock, ScriptLive } from './types';

  let {
    script,
    marks,
    live,
    follow = true,
    marking = false,
    character = '',
    compact = false,
    flash = null,
    line = null,
    following = false,
    online,
    onpick,
    onmark,
  }: {
    script: Script;
    marks: CueMark[];
    live: ScriptLive;
    /** Keep the current place in view. */
    follow?: boolean;
    /** Clicking the text places a mark (`onpick`); clicking a mark changes it (`onmark`). */
    marking?: boolean;
    /** Dim lines not spoken or sung by this speaker. */
    character?: string;
    /** Stage view: smaller headings, no page numbers. */
    compact?: boolean;
    /** A block to point out briefly (a Find result). */
    flash?: number | null;
    /** The line the show is on (block id). */
    line?: number | null;
    /** This app follows the script: tapping a line moves there (`online`). */
    following?: boolean;
    online?: (blockId: number) => void;
    onpick?: (blockId: number, at: number, x: number, y: number) => void;
    onmark?: (mark: CueMark, x: number, y: number) => void;
  } = $props();

  let el: HTMLElement | undefined = $state();

  type Unit = { pair: false; block: ScriptBlock } | { pair: true; id: number; left: ScriptBlock[]; right: ScriptBlock[] };

  /** Blocks in order, with each side-by-side group gathered into two columns. */
  const units = $derived.by(() => {
    const out: Unit[] = [];
    for (const b of script.blocks) {
      const last = out[out.length - 1];
      if (b.parallel) {
        if (last?.pair && last.id === b.parallel) (b.column ? last.right : last.left).push(b);
        else out.push({ pair: true, id: b.parallel, left: b.column ? [] : [b], right: b.column ? [b] : [] });
      } else out.push({ pair: false, block: b });
    }
    return out;
  });

  /** Blocks whose speaker is shown: where the speaker changes (each column on its own). */
  const labelled = $derived.by(() => {
    const ids = new Set<number>();
    const walk = (blocks: ScriptBlock[]) => {
      let prev: string | undefined;
      for (const b of blocks) {
        const speaks = b.kind === 'dialogue' || b.kind === 'lyric';
        if (speaks && b.speaker && b.speaker !== prev) ids.add(b.id);
        prev = speaks ? b.speaker : undefined;
      }
    };
    walk(script.blocks.filter((b) => !b.parallel));
    for (const u of units) if (u.pair) (walk(u.left), walk(u.right));
    return ids;
  });

  /** The first block of each PDF page, for page numbers in the margin. */
  const pageStarts = $derived.by(() => {
    const m = new Map<number, number>();
    let page = 0;
    for (const b of script.blocks) {
      if (b.page && b.page !== page) {
        m.set(b.id, b.page);
        page = b.page;
      }
    }
    return m;
  });

  const byBlock = $derived.by(() => {
    const m = new Map<number, CueMark[]>();
    for (const k of marks) {
      const list = m.get(k.blockId) ?? [];
      list.push(k);
      m.set(k.blockId, list);
    }
    for (const list of m.values()) list.sort((a, b) => a.at - b.at);
    return m;
  });

  const current = $derived(marks.find((m) => m.id === live.current));
  const standby = (m: CueMark) => live.standby[m.scope] === m.cueId && m.id !== live.current;

  type Piece = { text: string; start: number } | { mark: CueMark };
  function pieces(b: ScriptBlock): Piece[] {
    const out: Piece[] = [];
    let pos = 0;
    for (const m of byBlock.get(b.id) ?? []) {
      const at = Math.min(m.at, b.text.length);
      if (at > pos) out.push({ text: b.text.slice(pos, at), start: pos });
      out.push({ mark: m });
      pos = Math.max(pos, at);
    }
    if (pos < b.text.length) out.push({ text: b.text.slice(pos), start: pos });
    return out;
  }

  const who = (s: string) => s.toLowerCase();
  const speaks = (b: ScriptBlock) => !character || (!!b.speaker && who(b.speaker).includes(who(character)));

  // Keep the current place in view as the show moves on.
  // One scroll, and only when the place really moves: every live update is a
  // new object, and a second smooth scroll to the last fired cue's mark would
  // win over the line's in Safari's engine (Mac, iPad), losing the line.
  let shownLine: number | null = null;
  let shownMark: string | null = null;
  $effect(() => {
    const id = line;
    const mark = live.current;
    if (!follow || !el) return;
    const lineMoved = id != null && id !== shownLine;
    const markMoved = !!mark && mark !== shownMark;
    shownLine = id;
    shownMark = mark;
    // A fired cue moves the line to its mark too, so the line comes first.
    const target = lineMoved ? `[data-block="${id}"]` : markMoved ? `[data-mark="${CSS.escape(mark)}"]` : null;
    if (target) tick().then(() => el?.querySelector(target)?.scrollIntoView({ block: 'center', behavior: 'smooth' }));
  });
  /** Cues that have a Deck Crew note (show and cue id). */
  const noted = $derived(new Set(app.notes.map((n) => `${n.scope}\u0000${n.cueId}`)));
  $effect(() => {
    if (flash == null || !el) return;
    el.querySelector(`[data-block="${flash}"]`)?.scrollIntoView({ block: 'center', behavior: 'smooth' });
  });

  /** Where in the text a click landed: the block, and the start of the word. */
  function caret(e: MouseEvent): { blockId: number; at: number } | null {
    const d = document as Document & {
      caretPositionFromPoint?: (x: number, y: number) => { offsetNode: Node; offset: number } | null;
      caretRangeFromPoint?: (x: number, y: number) => Range | null;
    };
    let node: Node | null = null;
    let offset = 0;
    if (d.caretPositionFromPoint) {
      const p = d.caretPositionFromPoint(e.clientX, e.clientY);
      node = p?.offsetNode ?? null;
      offset = p?.offset ?? 0;
    } else if (d.caretRangeFromPoint) {
      const r = d.caretRangeFromPoint(e.clientX, e.clientY);
      node = r?.startContainer ?? null;
      offset = r?.startOffset ?? 0;
    }
    const target = e.target as Element;
    const blockEl = target.closest<HTMLElement>('[data-block]');
    if (!blockEl) return null;
    const blockId = Number(blockEl.dataset.block);
    const block = script.blocks.find((b) => b.id === blockId);
    if (!block) return null;
    const span = (node?.nodeType === Node.TEXT_NODE ? node.parentElement : (node as Element | null))?.closest<HTMLElement>('[data-start]');
    if (!span || !blockEl.contains(span)) return { blockId, at: 0 };
    let at = Number(span.dataset.start) + (node?.nodeType === Node.TEXT_NODE ? offset : 0);
    // Snap to the start of the word clicked.
    while (at > 0 && !/\s/.test(block.text[at - 1])) at--;
    return { blockId, at };
  }

  function click(e: MouseEvent) {
    if (!marking) {
      const b = following ? (e.target as Element).closest<HTMLElement>('[data-block]') : null;
      if (b) online?.(Number(b.dataset.block));
      return;
    }
    const chip = (e.target as Element).closest<HTMLElement>('[data-mark]');
    if (chip) {
      const m = marks.find((k) => k.id === chip.dataset.mark);
      if (m) onmark?.(m, e.clientX, e.clientY);
      return;
    }
    const c = caret(e);
    if (c) onpick?.(c.blockId, c.at, e.clientX, e.clientY);
  }
</script>

{#snippet blockView(b: ScriptBlock)}
  {@const page = compact ? undefined : pageStarts.get(b.id)}
  <div
    class="b {b.kind}"
    class:here={current?.blockId === b.id}
    class:line={line === b.id}
    class:faded={character && (b.kind === 'dialogue' || b.kind === 'lyric') && !speaks(b)}
    class:flash={flash === b.id}
    data-block={b.id}
  >
    {#if page}<span class="page" title="Page {page} of the PDF">p. {page}</span>{/if}
    {#if labelled.has(b.id) && b.speaker}<div class="who">{b.speaker}</div>{/if}
    <div class="t">{#each pieces(b) as p, i (i)}{#if 'mark' in p}<button
          type="button"
          class="cue {p.mark.deviceKind}"
          class:unlinked={p.mark.deviceKind !== 'crew' && !p.mark.cueId}
          style:--crew={p.mark.deviceKind === 'crew' ? crewOf(p.mark.crew).colour : undefined}
          class:now={p.mark.id === live.current || p.mark.id === live.crew}
          class:sb={standby(p.mark)}
          class:noted={noted.has(`${p.mark.scope}\u0000${p.mark.cueId}`) || !!p.mark.note}
          data-mark={p.mark.id}
          tabindex={marking ? 0 : -1}
          title="{p.mark.cueName || 'Cue ' + p.mark.cueNumber}{p.mark.deviceKind === 'crew' ? ` · ${crewTitle(crewOf(p.mark.crew))}` : p.mark.scopeName ? ` · ${p.mark.scopeName}` : ''}{p.mark.deviceKind !== 'crew' && !p.mark.cueId ? ' · not linked to a cue yet: click it (Mark cues) to link it' : ''}{noted.has(`${p.mark.scope}\u0000${p.mark.cueId}`) || p.mark.note ? ' · has a Deck Crew note' : ''}"
        >{markText(p.mark)}</button>{:else}<span data-start={p.start}>{p.text}</span>{/if}{/each}</div>
  </div>
{/snippet}

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div class="script" class:compact class:marking class:following bind:this={el} onclick={click}>
  {#each units as u (u.pair ? `p${u.id}` : u.block.id)}
    {#if u.pair}
      <div class="pair" title="Sung or spoken at the same time">
        <div class="col">{#each u.left as b (b.id)}{@render blockView(b)}{/each}</div>
        <div class="col">{#each u.right as b (b.id)}{@render blockView(b)}{/each}</div>
      </div>
    {:else}
      {@render blockView(u.block)}
    {/if}
  {/each}
</div>

<style>
  .script { padding: 16px 24px 40vh; max-width: 48em; margin: 0 auto; line-height: 1.45; font-size: 1em; }
  .script.compact { padding: 8px 12px 50%; max-width: none; }
  .script.marking { cursor: text; }
  .b { position: relative; margin: 0 0 0.7em; padding: 2px 6px; border-radius: 6px; scroll-margin: 30vh; }
  .b.here { background: rgba(97, 198, 80, 0.14); box-shadow: inset 3px 0 0 var(--live); }
  .b.line { background: rgba(74, 158, 255, 0.14); box-shadow: inset 3px 0 0 #4a9eff; }
  .b.here.line { background: rgba(97, 198, 80, 0.16); box-shadow: inset 3px 0 0 var(--live), inset 6px 0 0 #4a9eff; }
  .following:not(.marking) .b { cursor: pointer; }
  .b.faded { opacity: 0.35; }
  .b.flash { animation: flash 1.6s ease-out; }
  @keyframes flash { from { background: rgba(74, 158, 255, 0.45); } to { background: transparent; } }
  .t { white-space: pre-line; overflow-wrap: anywhere; }
  .who { font-weight: 700; text-transform: uppercase; letter-spacing: 0.04em; font-size: 0.85em; color: #e8e2d0; }
  .title .t { text-align: center; font-weight: 700; font-size: 1.15em; }
  .act .t { text-align: center; font-weight: 800; font-size: 1.5em; margin-top: 1.2em; text-transform: uppercase; letter-spacing: 0.08em; }
  .scene .t { font-weight: 800; font-size: 1.2em; margin-top: 0.8em; border-bottom: 1px solid #3a3a3e; padding-bottom: 2px; }
  .song .t, .underscore .t { font-weight: 700; color: #c9b6ff; }
  .song .t::before, .underscore .t::before { content: '♪ '; }
  .underscore .t { font-weight: 600; font-style: italic; }
  .transition .t { text-align: center; font-weight: 700; text-transform: uppercase; font-size: 0.9em; letter-spacing: 0.05em; color: #f3d9a4; }
  .direction .t { font-style: italic; color: var(--dim); padding-left: 1.5em; }
  .lyric .t { padding-left: 1em; }
  .compact .act .t { font-size: 1.2em; margin-top: 0.4em; }
  .compact .scene .t { font-size: 1.05em; margin-top: 0.4em; }
  .pair { display: grid; grid-template-columns: 1fr 1fr; gap: 0 14px; margin: 0 0 0.7em; padding-left: 6px; border-left: 2px solid #3a3a5e; }
  .page { position: absolute; left: -54px; top: 3px; font-size: 11px; color: #6a686c; width: 44px; text-align: right; }
  .compact .page { display: none; }
  @media (max-width: 900px) { .page { position: static; float: right; width: auto; margin-left: 8px; } }
  .cue {
    display: inline-block; vertical-align: 0.1em; margin: 0 4px 0 2px; padding: 0 6px; border-radius: 4px; font-size: 0.72em; font-weight: 700;
    line-height: 1.5; font-style: normal; text-transform: none; letter-spacing: 0; white-space: nowrap; cursor: default;
    background: #3a3a40; color: #fff; border: 1px solid transparent;
  }
  .cue.eos { background: #6b5410; color: #ffe9a8; }
  .cue.qlab { background: #1f3f6b; color: #cfe3ff; }
  .cue.theatremix { background: #1d4d3a; color: #c6f2dc; }
  /* A Deck Crew cue in its crew's colour. */
  .cue.crew { background: color-mix(in srgb, var(--crew, #b98ad0) 32%, #141416); color: color-mix(in srgb, var(--crew, #b98ad0) 30%, #ffffff); border-color: color-mix(in srgb, var(--crew, #b98ad0) 70%, transparent); }
  /* Placed from a tag before its device's cue was known. */
  .cue.unlinked { opacity: 0.55; border-style: dashed; border-color: currentColor; }
  .marking .cue { cursor: pointer; }
  .marking .cue:hover { border-color: #fff; }
  .cue.sb { border-color: var(--warn); box-shadow: 0 0 0 2px rgba(230, 177, 60, 0.35); }
  .cue.noted::after { content: ' ✎'; font-weight: 400; }
  .cue.now { background: var(--live); color: #0d1f0a; box-shadow: 0 0 0 2px rgba(97, 198, 80, 0.4); }
</style>
