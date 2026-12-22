<!--
  Check a script before using it (after reading a PDF or Word file), or correct
  it later: the title, what was found (acts, scenes, songs), speaker names
  (rename one to fix or merge spellings), and any line's type, speaker or text.
  Block ids are kept, so cue marks stay on their lines.
-->
<script lang="ts">
  import { app, finishScriptReview } from './store.svelte';
  import type { BlockKind, Script, ScriptBlock } from './types';

  const review = app.scriptReview!;
  let script = $state<Script>($state.snapshot(review.script) as Script);
  const importing = review.mode === 'import';

  const KINDS: { kind: BlockKind; label: string }[] = [
    { kind: 'title', label: 'Title page' },
    { kind: 'act', label: 'Act' },
    { kind: 'scene', label: 'Scene' },
    { kind: 'song', label: 'Song' },
    { kind: 'underscore', label: 'Underscore' },
    { kind: 'transition', label: 'Transition' },
    { kind: 'direction', label: 'Stage direction' },
    { kind: 'dialogue', label: 'Dialogue' },
    { kind: 'lyric', label: 'Lyric' },
  ];
  const kindName = (k: BlockKind) => KINDS.find((o) => o.kind === k)?.label ?? k;

  const counts = $derived.by(() => {
    const c: Partial<Record<BlockKind, number>> = {};
    for (const b of script.blocks) c[b.kind] = (c[b.kind] ?? 0) + 1;
    return c;
  });

  /** Song numbers: gaps and repeats are worth a look. */
  const songs = $derived.by(() => {
    const nums = script.blocks.filter((b) => (b.kind === 'song' || b.kind === 'underscore') && b.number != null).map((b) => b.number!);
    const seen = new Map<number, number>();
    for (const n of nums) seen.set(n, (seen.get(n) ?? 0) + 1);
    const max = Math.max(0, ...nums);
    const missing: number[] = [];
    for (let n = 1; n <= max; n++) if (!seen.has(n)) missing.push(n);
    const repeated = [...seen.entries()].filter(([, k]) => k > 1).map(([n]) => n);
    return { count: nums.length, missing, repeated };
  });

  /** Speaker labels as written, most used first. */
  const speakers = $derived.by(() => {
    const n = new Map<string, number>();
    for (const b of script.blocks) if (b.speaker) n.set(b.speaker, (n.get(b.speaker) ?? 0) + 1);
    return [...n.entries()].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]));
  });

  /** Rename a speaker label everywhere; an existing name merges the two. */
  function rename(from: string, to: string) {
    to = to.trim();
    if (!to || to === from) return;
    for (const b of script.blocks) if (b.speaker === from) b.speaker = to;
    if (who === from) who = to;
  }

  let query = $state('');
  let kindFilter = $state<BlockKind | ''>('');
  let who = $state('');
  let open = $state<number | null>(null);

  const shown = $derived.by(() => {
    const q = query.trim().toLowerCase();
    return script.blocks.filter(
      (b) =>
        (!kindFilter || b.kind === kindFilter) &&
        (!who || b.speaker === who) &&
        (!q || b.text.toLowerCase().includes(q) || b.speaker?.toLowerCase().includes(q)),
    );
  });
  /** Long scripts: list a few hundred lines at a time. */
  let limit = $state(300);
  $effect(() => {
    void [query, kindFilter, who];
    limit = 300;
  });

  function remove(b: ScriptBlock) {
    script.blocks = script.blocks.filter((o) => o.id !== b.id);
    open = null;
  }

  function setKind(b: ScriptBlock, k: BlockKind) {
    b.kind = k;
    if (k !== 'dialogue' && k !== 'lyric') delete b.speaker;
  }

  let busy = $state(false);
  async function finish() {
    busy = true;
    await finishScriptReview($state.snapshot(script) as Script);
    busy = false;
  }

  const first = (t: string) => t.split('\n')[0];
</script>

<div class="backdrop">
  <div class="sheet" role="dialog" aria-label={importing ? 'Check the script' : 'Edit the script'}>
    <header>
      <h2>{importing ? 'Check the script' : 'Edit the script'}</h2>
      <span class="dim">{script.source}</span>
    </header>
    <div class="body">
      <aside>
        <label>Title <input bind:value={script.title} /></label>
        <div class="found">
          <div><b>{counts.act ?? 0}</b> acts</div>
          <div><b>{counts.scene ?? 0}</b> scenes</div>
          <div><b>{songs.count}</b> songs</div>
          <div><b>{(counts.dialogue ?? 0) + (counts.lyric ?? 0)}</b> speeches</div>
          <div><b>{counts.direction ?? 0}</b> directions</div>
          <div><b>{counts.transition ?? 0}</b> transitions</div>
          {#if script.tags?.length}<div><b>{script.tags.length}</b> cue tags</div>{/if}
        </div>
        {#if importing && script.tags?.length}
          <p class="note small">
            Cue tags in the file ({[...new Set(script.tags.map((t) => t.label))].join(', ')}) are placed as cues when you import:
            device cues are linked by number where their device is connected, Deck Crew cues ({'{'}DA 3{'}'}…) go to their crew.
          </p>
        {/if}
        {#if songs.missing.length || songs.repeated.length}
          <p class="warn small">
            {#if songs.missing.length}No song numbered {songs.missing.join(', ')}. {/if}
            {#if songs.repeated.length}More than one song numbered {songs.repeated.join(', ')}.{/if}
            Check the headings in the file, or change them here.
          </p>
        {/if}
        {#if importing && app.script}
          <p class="note small">
            This replaces the current script. {app.marks.length ? 'Cue marks move to the same lines in this one where they can.' : ''}
          </p>
        {/if}
        <h3>Speakers <span class="dim">({speakers.length})</span></h3>
        <p class="dim small">Rename to fix a spelling. Giving one the name of another merges them.</p>
        <ul class="speakers">
          {#each speakers as [name, n] (name)}
            <li class:on={who === name}>
              <input value={name} aria-label="Speaker name" onchange={(e) => rename(name, e.currentTarget.value)} />
              <button class="count" title="Show only {name}'s lines" onclick={() => (who = who === name ? '' : name)}>{n}</button>
            </li>
          {/each}
        </ul>
      </aside>
      <section>
        <div class="filters">
          <input type="search" bind:value={query} placeholder="Find text or a speaker" />
          <select bind:value={kindFilter} aria-label="Line type">
            <option value="">Every line</option>
            {#each KINDS as k (k.kind)}<option value={k.kind}>{k.label} ({counts[k.kind] ?? 0})</option>{/each}
          </select>
          {#if who}<button onclick={() => (who = '')}>{who} ✕</button>{/if}
          <span class="dim small">{shown.length} of {script.blocks.length} lines</span>
        </div>
        <div class="lines">
          {#each shown.slice(0, limit) as b (b.id)}
            <div class="line {b.kind}" class:open={open === b.id}>
              <button class="sum" onclick={() => (open = open === b.id ? null : b.id)}>
                <span class="kind">{kindName(b.kind)}{b.parallel ? ' ‖' : ''}</span>
                {#if b.speaker}<span class="who">{b.speaker}</span>{/if}
                <span class="txt">{first(b.text)}</span>
                {#if b.page}<span class="pg">p. {b.page}</span>{/if}
              </button>
              {#if open === b.id}
                <div class="edit">
                  <select value={b.kind} onchange={(e) => setKind(b, e.currentTarget.value as BlockKind)} aria-label="Line type">
                    {#each KINDS as k (k.kind)}<option value={k.kind}>{k.label}</option>{/each}
                  </select>
                  {#if b.kind === 'dialogue' || b.kind === 'lyric'}
                    <input bind:value={b.speaker} list="review-speakers" placeholder="Speaker" aria-label="Speaker" />
                  {/if}
                  {#if b.kind === 'song' || b.kind === 'underscore'}
                    <input
                      type="number"
                      class="num"
                      value={b.number ?? ''}
                      aria-label="Song number"
                      placeholder="#"
                      onchange={(e) => (b.number = e.currentTarget.value ? Number(e.currentTarget.value) : undefined)}
                    />
                  {/if}
                  <button class="del" onclick={() => remove(b)}>Delete line</button>
                  <textarea bind:value={b.text} rows={Math.min(8, b.text.split('\n').length + 1)} aria-label="Text"></textarea>
                </div>
              {/if}
            </div>
          {/each}
          {#if shown.length > limit}
            <button class="more" onclick={() => (limit += 300)}>Show more ({shown.length - limit} left)</button>
          {/if}
        </div>
        <datalist id="review-speakers">
          {#each speakers as [name] (name)}<option value={name}></option>{/each}
        </datalist>
      </section>
    </div>
    <footer>
      <span class="dim small">{importing ? 'Nothing is saved until you use this script.' : 'Cue marks stay on their lines.'}</span>
      <span class="grow"></span>
      <button onclick={() => (app.scriptReview = null)}>Cancel</button>
      <button class="primary" disabled={busy || script.blocks.length === 0} onclick={finish}>{importing ? 'Use this script' : 'Save changes'}</button>
    </footer>
  </div>
</div>

<style>
  .backdrop { position: fixed; inset: 0; z-index: 25; background: rgba(0, 0, 0, 0.6); display: flex; padding: 3vh 3vw; }
  .sheet { flex: 1; display: flex; flex-direction: column; min-width: 0; background: var(--bg); border: 1px solid #3a3a3e; border-radius: 12px; overflow: hidden; }
  header { display: flex; align-items: baseline; gap: 12px; padding: 12px 16px; border-bottom: 1px solid #2a2a2e; }
  h2 { margin: 0; font-size: 18px; }
  .body { flex: 1; display: flex; min-height: 0; }
  aside { width: 280px; flex: none; overflow-y: auto; padding: 12px 16px; border-right: 1px solid #2a2a2e; display: flex; flex-direction: column; gap: 8px; }
  aside label { display: flex; flex-direction: column; gap: 3px; font-size: 13px; color: var(--dim); }
  aside label input { color: var(--text); }
  .found { display: grid; grid-template-columns: 1fr 1fr; gap: 4px 12px; font-size: 13px; }
  .found b { font-size: 16px; }
  h3 { margin: 8px 0 0; font-size: 14px; }
  .speakers { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 3px; }
  .speakers li { display: flex; gap: 4px; }
  .speakers li.on input { border-color: var(--accent); }
  .speakers input { flex: 1; min-width: 0; padding: 3px 6px; }
  .count { min-width: 40px; padding: 2px 6px; font-size: 12px; }
  section { flex: 1; min-width: 0; display: flex; flex-direction: column; }
  .filters { display: flex; flex-wrap: wrap; align-items: center; gap: 8px; padding: 8px 12px; border-bottom: 1px solid #2a2a2e; }
  .lines { flex: 1; overflow-y: auto; padding: 4px 0; }
  .line { border-bottom: 1px solid #222; }
  .sum { display: flex; align-items: baseline; gap: 10px; width: 100%; text-align: left; background: none; border: none; border-radius: 0; padding: 4px 12px; }
  .sum:hover { background: #1e1e22; }
  .line.open .sum { background: #232830; }
  .kind { flex: none; width: 108px; font-size: 11px; text-transform: uppercase; letter-spacing: 0.04em; color: var(--dim); }
  .who { flex: none; font-weight: 700; font-size: 13px; max-width: 200px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .txt { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .pg { flex: none; font-size: 11px; color: #6a686c; }
  .act .txt, .scene .txt { font-weight: 700; }
  .song .txt, .underscore .txt { color: #c9b6ff; }
  .direction .txt { font-style: italic; color: var(--dim); }
  .transition .txt { color: #f3d9a4; }
  .edit { display: flex; flex-wrap: wrap; gap: 6px; padding: 6px 12px 10px 130px; background: #1b1f26; }
  .edit textarea { width: 100%; font: inherit; color: var(--text); background: var(--bg); border: 1px solid #3a3a3e; border-radius: 6px; padding: 6px; }
  .edit .num { width: 70px; }
  .edit .del { margin-left: auto; }
  .more { margin: 8px 12px; }
  footer { display: flex; align-items: center; gap: 8px; padding: 10px 16px; border-top: 1px solid #2a2a2e; }
  .grow { flex: 1; }
  .small { font-size: 12px; margin: 0; }
  .warn { color: var(--warn); }
  .note { color: #b9cde6; }
  @media (max-width: 700px) {
    .body { flex-direction: column; }
    aside { width: auto; max-height: 40%; border-right: none; border-bottom: 1px solid #2a2a2e; }
    .edit { padding-left: 12px; }
    .kind { width: 70px; }
  }
</style>
