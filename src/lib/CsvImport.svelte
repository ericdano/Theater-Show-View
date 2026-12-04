<!--
  Load Stage Crew notes from a CSV file (Mac and Windows). Each row names its
  app (QLab, EOS, TheatreMix), the cue number, an optional time into the cue
  (QLab) and the note. Rows go to the show chosen for their app type; cues are
  matched by number. A preview shows what matched before anything changes.
-->
<script lang="ts">
  import { app, canEdit, currentScope, displayName, formatCueTime, kindLabel, importNotesRequest, scopesOf } from './store.svelte';
  import { readCsvNotes, type CsvNote, type CsvProblem } from './csvNotes';
  import type { DeviceKind, Note, Scope } from './types';

  let fileName = $state('');
  let rows = $state<CsvNote[]>([]);
  let problems = $state<CsvProblem[]>([]);
  /** Target show per app type. */
  let targets = $state<Partial<Record<DeviceKind, string>>>({});
  let replace = $state(false);
  let busy = $state(false);
  let result = $state<string[] | null>(null);

  /** Shows a CSV app type can go to: every show of every device of that kind. */
  function choices(kind: DeviceKind): { scope: Scope; device: string }[] {
    return Object.values(app.devices)
      .filter((d) => d.config.kind === kind)
      .flatMap((d) => scopesOf(d).map((scope) => ({ scope, device: displayName(d) })));
  }

  const kinds = $derived([...new Set(rows.map((r) => r.kind))]);

  async function pick(e: Event) {
    const file = (e.currentTarget as HTMLInputElement).files?.[0];
    if (!file) return;
    fileName = file.name;
    result = null;
    const read = readCsvNotes(await file.text());
    rows = read.notes;
    problems = read.problems;
    // Default target: the show on screen for that kind, else the first.
    const sel = app.selectedId ? app.devices[app.selectedId] : undefined;
    const t: Partial<Record<DeviceKind, string>> = {};
    for (const k of new Set(rows.map((r) => r.kind))) {
      const onScreen = sel?.config.kind === k ? currentScope(sel)?.id : undefined;
      t[k] = onScreen ?? choices(k)[0]?.scope.id;
    }
    targets = t;
  }

  const scopeFor = (k: DeviceKind) => {
    const id = targets[k];
    return id ? choices(k).find((c) => c.scope.id === id)?.scope : undefined;
  };

  /** Eos "1/10" names the list; plain "10" is the first cue numbered 10. */
  function match(r: CsvNote): string | null {
    const s = scopeFor(r.kind);
    if (!s) return null;
    if (r.kind === 'theatremix') return Number.isNaN(parseFloat(r.cue)) ? null : `cue ${r.cue}`;
    for (const l of s.lists)
      for (const c of l.cues) if (c.id === r.cue || c.number === r.cue) return c.name || `cue ${c.number}`;
    return null;
  }

  const counts = $derived(
    kinds.map((k) => {
      const of = rows.filter((r) => r.kind === k);
      return { kind: k, total: of.length, matched: of.filter((r) => match(r) !== null).length };
    }),
  );
  const ready = $derived(rows.some((r) => scopeFor(r.kind)));
  const existing = $derived(kinds.reduce((n, k) => n + app.notes.filter((x) => x.scope === targets[k]).length, 0));

  function toNote(r: CsvNote, scope: Scope): Note {
    const listed = r.kind === 'eos' && r.cue.includes('/');
    return {
      id: '',
      scope: scope.id,
      scopeName: scope.name,
      cueId: listed || r.kind === 'theatremix' ? r.cue : '',
      cueNumber: listed ? r.cue.split('/')[1] : r.cue,
      cueName: '',
      trigger: 'go',
      title: '',
      body: r.text,
      at: r.kind === 'qlab' ? r.at : null,
      updatedAt: 0,
    };
  }

  async function load() {
    busy = true;
    const lines: string[] = [];
    for (const k of kinds) {
      const scope = scopeFor(k);
      const of = rows.filter((r) => r.kind === k);
      if (!scope) {
        lines.push(`${kindLabel(k)}: ${of.length} note${of.length === 1 ? '' : 's'} not loaded (no ${kindLabel(k)} show to load them into).`);
        continue;
      }
      const r = await importNotesRequest(of.map((row) => toNote(row, scope)), scope, replace);
      if (!r) continue;
      let line = `${kindLabel(k)} · “${scope.name}”: loaded ${r.imported}`;
      if (r.removed) line += `, replaced ${r.removed}`;
      if (r.skipped) line += `, ${r.skipped} already there`;
      lines.push(line + '.');
      if (r.unmatched.length) lines.push(`   No cue ${r.unmatched.join(', ')} in “${scope.name}”: those notes show “?” until attached to a cue.`);
    }
    result = lines;
    busy = false;
  }

  const close = () => (app.csvImportOpen = false);
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div class="backdrop" onclick={(e) => e.target === e.currentTarget && close()}>
  <div class="dialog" role="dialog" aria-label="Load notes from CSV">
    <h3>Load Stage Crew notes from a CSV file</h3>
    <p class="dim small">
      One note per row: <code>App type, Cue number, Time into the cue, Note</code>. App type is QLab, EOS or
      TheatreMix. The time (like <code>1:23</code>) is for QLab and can be blank. A header row is fine.
    </p>
    <label class="file">
      <input type="file" accept=".csv,.txt,text/csv" onchange={pick} />
      <span class="btn">Choose CSV file…</span>
      <span class="dim">{fileName}</span>
    </label>

    {#if fileName}
      {#if rows.length === 0}
        <p class="warn">No notes found in this file.</p>
      {:else}
        <div class="targets">
          {#each counts as c (c.kind)}
            {@const opts = choices(c.kind)}
            <div class="target">
              <strong>{kindLabel(c.kind)}</strong>
              <span class="dim">{c.total} note{c.total === 1 ? '' : 's'}{opts.length ? `, ${c.matched} matched to cues` : ''}</span>
              {#if opts.length}
                <select bind:value={targets[c.kind]} aria-label="{kindLabel(c.kind)} show to load into">
                  {#each opts as o (o.scope.id)}<option value={o.scope.id}>{o.scope.name}{o.device !== o.scope.name ? ` (${o.device})` : ''}</option>{/each}
                </select>
              {:else}
                <span class="warn">No {kindLabel(c.kind)} connected: these won’t load. Add and connect it first.</span>
              {/if}
            </div>
          {/each}
        </div>

        <div class="preview">
          <table>
            <thead><tr><th>Line</th><th>App</th><th>Cue</th><th>Time</th><th>Note</th><th>Matches</th></tr></thead>
            <tbody>
              {#each rows as r (r.line)}
                {@const m = match(r)}
                <tr class:miss={!m}>
                  <td class="dim">{r.line}</td>
                  <td>{kindLabel(r.kind)}</td>
                  <td>{r.cue}</td>
                  <td>{r.at ? formatCueTime(r.at) : ''}{#if r.at && r.kind !== 'qlab'}<span class="dim" title="Only QLab reports time into a cue"> (ignored)</span>{/if}</td>
                  <td class="text">{r.text || '(empty: clears the note)'}</td>
                  <td>{m ? `✓ ${m}` : scopeFor(r.kind) ? 'no such cue' : '—'}</td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      {/if}
      {#if problems.length}
        <details class="problems">
          <summary class="warn">{problems.length} row{problems.length === 1 ? '' : 's'} skipped</summary>
          <ul>{#each problems as p (p.line)}<li>Line {p.line}: {p.text}</li>{/each}</ul>
        </details>
      {/if}
    {/if}

    {#if result}
      <div class="result">{#each result as l, i (i)}<div>{l}</div>{/each}</div>
    {/if}

    <div class="row">
      {#if rows.length && !result}
        <label class="rep"><input type="checkbox" bind:checked={replace} /> Replace the notes already in {kinds.length > 1 ? 'these shows' : 'this show'}{existing ? ` (${existing})` : ''}</label>
      {/if}
      <span class="grow"></span>
      <button onclick={close}>{result ? 'Done' : 'Cancel'}</button>
      {#if !result}
        <button class="primary" disabled={!ready || busy || !canEdit()} onclick={load}>{busy ? 'Loading…' : `Load ${rows.length || ''} notes`}</button>
      {/if}
    </div>
  </div>
</div>

<style>
  .backdrop { position: fixed; inset: 0; background: rgba(0, 0, 0, 0.6); display: grid; place-items: center; z-index: 20; }
  .dialog { background: var(--bg2); border: 1px solid #3a3a3e; border-radius: 12px; padding: 18px 20px; width: min(860px, 96vw); max-height: 90vh; display: flex; flex-direction: column; gap: 12px; }
  h3 { margin: 0; font-weight: 500; }
  .small { font-size: 13px; margin: 0; }
  code { background: #111; padding: 1px 5px; border-radius: 4px; }
  .file { display: flex; align-items: center; gap: 10px; }
  .file input { position: absolute; opacity: 0; width: 1px; height: 1px; }
  .btn { padding: 4px 12px; border: 1px solid #3a3a3e; border-radius: 6px; background: var(--bg3); color: var(--text); cursor: pointer; }
  .file input:focus-visible + .btn { outline: 2px solid var(--accent); }
  .targets { display: grid; gap: 6px; }
  .target { display: flex; align-items: center; gap: 10px; flex-wrap: wrap; }
  .preview { flex: 1; min-height: 80px; overflow: auto; border: 1px solid #2c2c30; border-radius: 8px; }
  table { width: 100%; border-collapse: collapse; font-size: 13px; }
  th { position: sticky; top: 0; background: var(--bg3); text-align: left; font-weight: 500; color: var(--dim); }
  th, td { padding: 4px 8px; border-bottom: 1px solid #242427; vertical-align: top; }
  td.text { white-space: pre-wrap; max-width: 380px; }
  tr.miss td:last-child { color: var(--warn); }
  .warn { color: var(--warn); }
  .problems ul { margin: 6px 0 0; padding-left: 20px; font-size: 13px; color: var(--dim); }
  .result { background: #111; border-radius: 8px; padding: 8px 12px; font-size: 14px; white-space: pre-wrap; }
  .row { display: flex; align-items: center; gap: 8px; }
  .rep { display: flex; align-items: center; gap: 6px; color: var(--text); }
  .grow { flex: 1; }
</style>
