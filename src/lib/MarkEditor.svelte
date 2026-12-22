<!--
  Clicking a line places a Deck Crew note there. First choose what it links
  to: + QLab, + Lightboard, + TheatreMix or + Deck Crew. A device link asks
  for the device's cue: the cue is placed in the script at that spot, and the
  note goes on the device's cue, so it goes up when that cue fires. Deck Crew
  makes a cue with no device, for one of the show's crews (A, B…, each with a
  colour): its notes go up when the followed line reaches it. The note itself is optional, so the same steps place just a
  cue. QLab and Eos cues come from their cue lists; TheatreMix doesn't share
  its list, so its cue is typed (cues seen firing are suggested). A new cue
  suggests the one after the previous mark's cue.
  Clicking a cue already in the script changes it: its device and cue, what
  the book calls it (LX, SQ…), and its notes (listed, to open in the note editor).
  A cue placed from a tag in the script file whose device wasn't connected
  is unlinked: changing it links it (its cue is picked by number), and the
  note it was holding goes on the device's cue.
-->
<script lang="ts">
  import { onMount, tick, untrack } from 'svelte';
  import {
    CREW_SCOPE, DEFAULT_CUE_LABEL, app, confirmAction, crewOf, crewTitle, deleteCueMark, displayName, kindLabel, saveCueMark, saveNote, scopesOf,
  } from './store.svelte';
  import type { CueMark, Device, Note, Trigger } from './types';

  let {
    draft,
    x,
    y,
    onclose,
    onmove,
  }: { draft: CueMark; x: number; y: number; onclose: () => void; onmove: (m: CueMark) => void } = $props();

  const DEVICE_KEY = 'cueview.markDevice';
  const CREW_KEY = 'cueview.markCrew';
  /** The "device" choice for a Deck Crew cue. */
  const CREW = '__crew';
  const LABEL_KEY = 'cueview.markLabels';
  const labels: Record<string, string> = JSON.parse(localStorage.getItem(LABEL_KEY) ?? '{}');

  // The editor is keyed on the mark it opens with: read its starting values once.
  const init = untrack(() => ({ draft, x, y }));
  const existing = !!init.draft.id;

  /** What a new note can link to, in the order offered. */
  type Kind = 'qlab' | 'eos' | 'theatremix' | 'crew';
  const KINDS: { kind: Kind; name: string; what: string }[] = [
    { kind: 'qlab', name: 'QLab', what: 'goes up when a QLab cue fires' },
    { kind: 'eos', name: 'Lightboard', what: 'goes up when a lighting cue fires' },
    { kind: 'theatremix', name: 'TheatreMix', what: 'goes up when a TheatreMix cue fires' },
    { kind: 'crew', name: 'Deck Crew', what: 'goes up when the followed script reaches this line (no device)' },
  ];
  /** A new note starts by choosing its link; changing a cue goes straight to the form. */
  let step = $state<'choose' | 'form'>(existing ? 'form' : 'choose');
  let chosen = $state<Kind | null>(null);
  const ofKind = (k: Kind) => Object.values(app.devices).filter((d) => d.config.kind === k).sort((a, b) => displayName(a).localeCompare(displayName(b)));
  const devices = $derived(
    Object.values(app.devices).sort((a, b) => displayName(a).localeCompare(displayName(b))),
  );

  /** The device a mark's cue belongs to. */
  function deviceFor(m: CueMark): Device | undefined {
    const all = Object.values(app.devices);
    return all.find((d) => scopesOf(d).some((s) => s.id === m.scope)) ?? all.find((d) => d.config.kind === m.deviceKind);
  }

  const remembered = localStorage.getItem(DEVICE_KEY) ?? '';
  const startCrew = existing ? init.draft.deviceKind === 'crew' : remembered === CREW || Object.keys(app.devices).length === 0;
  const start = startCrew ? undefined : existing ? deviceFor(init.draft) : app.devices[remembered];
  let deviceId = $state(startCrew ? CREW : (start?.config.id ?? Object.values(app.devices)[0]?.config.id ?? CREW));
  const crew = $derived(deviceId === CREW);
  const device = $derived(crew ? undefined : app.devices[deviceId]);
  const tmix = $derived(device?.config.kind === 'theatremix');
  let crewName = $state(startCrew ? init.draft.cueName : '');
  /** A Deck Crew cue's crew. */
  let crewLetter = $state(startCrew && init.draft.crew ? init.draft.crew : (localStorage.getItem(CREW_KEY) ?? 'A'));
  if (!app.crews.some((c) => c.letter === crewLetter)) crewLetter = app.crews[0]?.letter ?? 'A';
  /** Unlinked: placed from a tag in the script file, by number, before its device's cue was known. */
  const unlinked = existing && !startCrew && !init.draft.cueId;
  const scopes = $derived(scopesOf(device));
  let scopeId = $state(init.draft.scope);
  const scope = $derived(scopes.find((s) => s.id === scopeId) ?? scopes[0]);
  let listId = $state('');
  const list = $derived(scope?.lists.find((l) => l.id === listId) ?? scope?.lists.find((l) => l.cues.some((c) => c.id === cueId)) ?? scope?.lists[0]);
  let cueId = $state(init.draft.cueId);
  let number = $state(init.draft.deviceKind === 'theatremix' || startCrew ? init.draft.cueNumber : '');
  let label = $state(
    init.draft.label || labels[startCrew ? CREW : (start?.config.id ?? '')] || DEFAULT_CUE_LABEL[startCrew ? 'crew' : (start?.config.kind ?? '')] || '',
  );
  let filter = $state('');
  let el: HTMLElement | undefined = $state();

  const cues = $derived.by(() => {
    const f = filter.trim().toLowerCase();
    const all = list?.cues ?? [];
    return f ? all.filter((c) => c.number.toLowerCase().startsWith(f) || c.name.toLowerCase().includes(f)) : all;
  });

  function changeDevice(id: string) {
    deviceId = id;
    const d = app.devices[id];
    label = labels[id] || DEFAULT_CUE_LABEL[id === CREW ? 'crew' : (d?.config.kind ?? '')] || label;
    if (id === CREW) number = existing && init.draft.deviceKind === 'crew' ? init.draft.cueNumber : '';
    scopeId = '';
    listId = '';
    cueId = '';
  }

  /** Where a block is in the script, to find the mark before this one. */
  function position(m: Pick<CueMark, 'blockId' | 'at'>): number {
    const i = app.script?.blocks.findIndex((b) => b.id === m.blockId) ?? -1;
    return i * 100000 + m.at;
  }

  /** The crew cue after `n`: 3 → 4, B → C (nothing for other names). */
  function nextCrewNumber(n: string): string {
    const v = parseFloat(n);
    if (!Number.isNaN(v) && /^\d+(\.\d+)?$/.test(n.trim())) return String(Math.floor(v) + 1);
    if (/^[A-Ya-y]$/.test(n.trim())) return String.fromCharCode(n.trim().charCodeAt(0) + 1);
    return '';
  }

  /** Start a new note linked to `k`: its device, and the cue after the one marked before here. */
  async function choose(k: Kind) {
    chosen = k;
    if (k === 'crew') changeDevice(CREW);
    else {
      const list = ofKind(k);
      changeDevice((list.find((d) => d.config.id === remembered) ?? list[0]).config.id);
    }
    noteOpen = true;
    step = 'form';
    await suggest();
  }

  /** A Deck Crew cue's number: the one after this crew's cue before here. */
  function pickCrew(letter: string) {
    const wasDefault = !label || label === `D${crewLetter}` || label === DEFAULT_CUE_LABEL.crew;
    crewLetter = letter;
    if (wasDefault) label = `D${letter}`;
    if (!existing) {
      const here = position(draft);
      const before = app.marks.filter((m) => m.deviceKind === 'crew' && crewOf(m.crew).letter === letter && position(m) <= here).at(-1);
      number = before ? nextCrewNumber(before.cueNumber) : app.marks.some((m) => m.deviceKind === 'crew' && crewOf(m.crew).letter === letter) ? '' : '1';
    }
  }

  async function suggest() {
    if (!existing && crew) {
      pickCrew(crewLetter);
    } else if (unlinked && scope) {
      // Link it: the cue with its number, if this device has one.
      const want = init.draft.cueNumber;
      for (const l of scope.lists) {
        const c = l.cues.find((k) => k.number === want || k.number.split('/').pop() === want);
        if (c) {
          listId = l.id;
          cueId = c.id;
          break;
        }
      }
    } else if (!existing && scope) {
      // The cue after the one marked last before here, on this device.
      const here = position(draft);
      const before = app.marks.filter((m) => m.scope === scope.id && position(m) <= here).at(-1);
      if (before) {
        if (tmix) {
          const n = parseFloat(before.cueNumber);
          if (!Number.isNaN(n)) number = String(Math.floor(n) + 1);
        } else {
          for (const l of scope.lists) {
            const i = l.cues.findIndex((c) => c.id === before.cueId);
            if (i >= 0 && l.cues[i + 1]) {
              listId = l.id;
              cueId = l.cues[i + 1].id;
            }
          }
        }
      }
    }
    await tick();
    el?.querySelector('.cues .on')?.scrollIntoView({ block: 'center' });
    el?.querySelector<HTMLInputElement>('input.first')?.focus();
  }

  onMount(async () => {
    if (existing) await suggest();
    else el?.querySelector<HTMLButtonElement>('.kinds button:not(:disabled)')?.focus();
  });

  let busy = $state(false);
  let problem = $state('');

  /** The cue chosen now (show and cue id), for the Deck Crew notes already on it. */
  const target = $derived.by(() => {
    if (crew) return existing && init.draft.deviceKind === 'crew' ? { scope: CREW_SCOPE, cueId: init.draft.cueId } : null;
    const before = existing ? { scope: init.draft.scope, cueId: init.draft.cueId } : null;
    if (!scope) return before;
    if (tmix) return number.trim() ? { scope: scope.id, cueId: number.trim() } : null;
    const c = list?.cues.find((k) => k.id === cueId);
    return c ? { scope: scope.id, cueId: c.id } : before?.scope === scope.id ? before : null;
  });
  const cueNotes = $derived(target ? app.notes.filter((n) => n.scope === target.scope && n.cueId === target.cueId) : []);
  let noteOpen = $state(false);
  let noteTitle = $state('');
  let noteBody = $state('');
  let noteTrigger = $state<Trigger>('go');

  /** Open a note already on this cue in the note editor. */
  function editNote(n: Note) {
    onclose();
    app.editing = { ...n };
  }

  async function save() {
    problem = '';
    const d = device;
    let m: CueMark = { ...draft, label: label.trim() };
    if (crew) {
      // A script-only note names its cue when "what happens" is left empty.
      const what = crewName.trim() || (noteOpen ? noteTitle.trim() || noteBody.trim().split('\n')[0] : '').slice(0, 60);
      if (!number.trim() && !what) return void (problem = 'Give the Deck Crew cue a number, or write the note.');
      const keep = existing && init.draft.deviceKind === 'crew' ? init.draft.cueId : '';
      m = { ...m, scope: CREW_SCOPE, scopeName: 'Deck Crew', cueId: keep, cueNumber: number.trim(), cueName: what, deviceKind: 'crew', crew: crewLetter };
    } else if (d && scope) {
      if (tmix) {
        const n = number.trim();
        if (!n) return void (problem = 'Type the TheatreMix cue number.');
        const seen = scope.lists[0]?.cues.find((c) => c.number === n);
        m = { ...m, scope: scope.id, scopeName: scope.name, cueId: n, cueNumber: n, cueName: seen?.name ?? '', deviceKind: 'theatremix' };
      } else {
        const c = list?.cues.find((k) => k.id === cueId);
        if (!c) {
          if (!existing || draft.scope !== scope.id) return void (problem = 'Choose a cue.');
        } else m = { ...m, scope: scope.id, scopeName: scope.name, cueId: c.id, cueNumber: c.number, cueName: c.name, deviceKind: d.config.kind };
      }
    } else if (!existing) {
      return void (problem = 'That device isn\u2019t connected yet, so its cues aren\u2019t known.');
    }
    busy = true;
    const saved = await saveCueMark(m);
    const writing = noteOpen && (noteTitle.trim() || noteBody.trim());
    if (saved && writing) {
      // The note goes on the cue it links to: the device's cue, or the script's own Deck Crew cue.
      const note: Note = {
        id: '', scope: saved.scope, scopeName: saved.scopeName, cueId: saved.cueId, cueNumber: saved.cueNumber, cueName: saved.cueName,
        trigger: noteTrigger, title: noteTitle.trim(), body: noteBody.trim(), at: null, updatedAt: 0,
      };
      if (!(await saveNote(note))) {
        busy = false;
        return void (problem = `The cue is placed, but the note wasn't saved: ${app.error || 'try again'}.`);
      }
    }
    busy = false;
    if (!saved) return;
    const key = crew ? CREW : d?.config.id;
    if (crew) localStorage.setItem(CREW_KEY, crewLetter);
    if (key) {
      localStorage.setItem(DEVICE_KEY, key);
      labels[key] = m.label;
      localStorage.setItem(LABEL_KEY, JSON.stringify(labels));
    }
    onclose();
  }

  async function remove() {
    // A Deck Crew cue's notes go with it.
    if (init.draft.deviceKind === 'crew' && cueNotes.length) {
      const what = cueNotes.length === 1 ? 'its Deck Crew note' : `its ${cueNotes.length} Deck Crew notes`;
      if (!(await confirmAction(`Remove this Deck Crew cue and ${what}?`, 'Remove'))) return;
    }
    await deleteCueMark(draft.id);
    onclose();
  }

  function key(e: KeyboardEvent) {
    if (e.key === 'Escape') onclose();
    if (step === 'choose') return;
    if (e.key === 'Enter' && !(e.target instanceof HTMLButtonElement) && !(e.target instanceof HTMLTextAreaElement)) {
      e.preventDefault();
      save();
    }
  }

  const left = Math.max(8, Math.min(init.x - 20, window.innerWidth - 348));
  const top = Math.max(8, Math.min(init.y + 14, window.innerHeight - 470));
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div class="veil" onclick={onclose}></div>
<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div class="pop" role="dialog" tabindex="-1" aria-label={existing ? 'Change cue' : 'Place a Deck Crew note'} style:left="{left}px" style:top="{top}px" style:max-height="min(580px, calc(100vh - {top + 8}px))" bind:this={el} onkeydown={key}>
  <header>
    <strong>{existing ? (unlinked ? 'Link cue' : 'Change cue') : 'Place a Deck Crew note'}</strong>
    <button class="icon" aria-label="Close" onclick={onclose}>✕</button>
  </header>
  {#if step === 'choose'}
    <p class="dim small">Link it to:</p>
    <div class="kinds">
      {#each KINDS as k (k.kind)}
        {@const none = k.kind !== 'crew' && ofKind(k.kind).length === 0}
        <button type="button" disabled={none} onclick={() => choose(k.kind)}>
          <span class="kname">＋ {k.name}</span>
          <span class="kwhat">{none ? `No ${k.name === 'Lightboard' ? 'lightboard' : k.name} added` : `The note ${k.what}`}</span>
        </button>
      {/each}
    </div>
  {:else}
  {#if existing}
    <label>
      Cue from
      <select value={deviceId} onchange={(e) => changeDevice(e.currentTarget.value)}>
        <option value={CREW}>Deck Crew cue (no device)</option>
        {#each devices as d (d.config.id)}<option value={d.config.id}>{displayName(d)} ({kindLabel(d.config.kind)})</option>{/each}
      </select>
    </label>
  {:else if chosen}
    <div class="linked">
      <span>Linked to <b>{KINDS.find((k) => k.kind === chosen)?.name}</b></span>
      <button type="button" class="back" onclick={() => (step = 'choose')}>Change</button>
    </div>
    {#if chosen !== 'crew' && ofKind(chosen).length > 1}
      <label>
        {chosen === 'eos' ? 'Lightboard' : chosen === 'qlab' ? 'QLab computer' : 'TheatreMix'}
        <select value={deviceId} onchange={(e) => (changeDevice(e.currentTarget.value), suggest())}>
          {#each ofKind(chosen) as d (d.config.id)}<option value={d.config.id}>{displayName(d)}</option>{/each}
        </select>
      </label>
    {/if}
  {/if}
  {#if unlinked}
    <p class="dim small">
      Placed from <b>{init.draft.label} {init.draft.cueNumber}</b> in the script file, not linked to a cue yet. Choose its cue{init.draft.note
        ? `; its note (“${init.draft.note.title || init.draft.note.body}”) goes on that cue`
        : ''}.
    </p>
  {/if}
  {#if crew}
    <div class="crews" role="radiogroup" aria-label="Deck Crew">
      {#each app.crews as c (c.letter)}
        <button type="button" role="radio" aria-checked={c.letter === crewLetter} class:on={c.letter === crewLetter} style:--crew={c.colour} onclick={() => pickCrew(c.letter)} title={crewTitle(c)}>
          <span class="dot"></span>{c.letter}{#if c.name}<span class="cname">{c.name}</span>{/if}
        </button>
      {/each}
    </div>
    <label>
      Crew cue
      <input class="first" bind:value={number} maxlength="20" placeholder="e.g. 3, A, Shift 2" />
    </label>
    <label>
      What happens{existing ? '' : ' (optional: the note\u2019s title if empty)'}
      <input bind:value={crewName} placeholder="e.g. SL wagon off, fly out the drop" />
    </label>
    <p class="dim small">
      No device behind it: its notes go up when the show reaches this line (the script follower, or a marked cue
      firing); before that it's on standby.
    </p>
  {:else}
    {#if !tmix && scopes.length > 1}
      <label>
        Workspace
        <select value={scope?.id} onchange={(e) => ((scopeId = e.currentTarget.value), (listId = ''), (cueId = ''))}>
          {#each scopes as s (s.id)}<option value={s.id}>{s.name}</option>{/each}
        </select>
      </label>
    {/if}
    {#if !tmix && scope && scope.lists.length > 1}
      <label>
        Cue list
        <select value={list?.id} onchange={(e) => (listId = e.currentTarget.value)}>
          {#each scope.lists as l (l.id)}<option value={l.id}>{l.name || 'Untitled list'}</option>{/each}
        </select>
      </label>
    {/if}
    {#if !scope}
      <p class="dim">{device ? `${displayName(device)} isn't connected, so its cues aren't known yet.` : ''}</p>
    {:else if tmix}
      <label>
        Cue number
        <input class="first" bind:value={number} list="tmix-seen" inputmode="decimal" placeholder="e.g. 14" />
      </label>
      <datalist id="tmix-seen">
        {#each scope.lists[0]?.cues ?? [] as c (c.id)}<option value={c.number}>{c.name}</option>{/each}
      </datalist>
      <p class="dim small">TheatreMix doesn't share its cue list, so type the cue number. Cues fired since connecting are suggested.</p>
    {:else}
      <input class="first" bind:value={filter} placeholder="Find a cue by number or name" />
      <div class="cues" role="listbox" aria-label="Cues">
        {#each cues as c (c.id)}
          <button
            type="button"
            role="option"
            aria-selected={c.id === cueId}
            class:on={c.id === cueId}
            style:padding-left="{8 + c.depth * 12}px"
            onclick={() => (cueId = c.id)}
            ondblclick={() => ((cueId = c.id), save())}
          ><b>{c.number || '–'}</b> <span>{c.name}</span></button>
        {:else}
          <p class="dim small">{list?.cues.length ? 'No cue matches.' : 'This list has no cues.'}</p>
        {/each}
      </div>
    {/if}
  {/if}
    <label class="row">
      Called as
      <input bind:value={label} maxlength="12" placeholder={DEFAULT_CUE_LABEL[crew ? 'crew' : (device?.config.kind ?? '')] ?? 'Q'} />
    </label>
    <div class="crew">
      {#each cueNotes as n (n.id)}
        <button type="button" class="note" onclick={() => editNote(n)} title="Open this Deck Crew note">
          <span class="ntext">✎ {n.title || n.body.split('\n')[0] || 'Note that clears the screen'}</span>
          <span class="dim">Edit…</span>
        </button>
      {/each}
      {#if noteOpen}
        <span class="nlabel">Deck Crew note{existing ? ' on this cue' : ' (optional: leave empty to place just the cue)'}</span>
        <input bind:value={noteTitle} placeholder="Title, e.g. Scene 2 shift: SL wagon" aria-label="Note title" />
        <textarea rows="3" bind:value={noteBody} placeholder="What crew need to know or do from this cue" aria-label="Note"></textarea>
        <select bind:value={noteTrigger} aria-label="When crew act on the note">
          <option value="go">Crew act on the GO</option>
          <option value="standby">Flag it on standby, before the GO</option>
        </select>
      {:else}
        <button type="button" class="addnote" onclick={() => (noteOpen = true)}>
          ＋ {cueNotes.length ? 'Another Deck Crew note' : 'Deck Crew note'} on this cue
        </button>
      {/if}
    </div>
  {/if}
  {#if problem}<p class="problem">{problem}</p>{/if}
  <footer>
    {#if existing}
      <button onclick={remove} title="Take this cue out of the script">Remove</button>
      <button onclick={() => (onmove(draft), onclose())} title="Click somewhere else in the script to put it there">Move</button>
    {/if}
    <span class="grow"></span>
    <button onclick={onclose}>Cancel</button>
    {#if step === 'form'}<button class="primary" disabled={busy} onclick={save}>{existing ? 'Save' : 'Place'}</button>{/if}
  </footer>
</div>

<style>
  .veil { position: fixed; inset: 0; z-index: 30; }
  .kinds { display: flex; flex-direction: column; gap: 6px; }
  .kinds button { display: flex; flex-direction: column; align-items: flex-start; gap: 2px; text-align: left; padding: 8px 10px; }
  .kname { font-weight: 600; color: var(--accent); }
  .kinds button:disabled .kname { color: var(--dim); }
  .kwhat { font-size: 12px; color: var(--dim); }
  .linked { display: flex; align-items: center; justify-content: space-between; font-size: 13px; color: var(--dim); }
  .linked b { color: var(--text); font-weight: 600; }
  .back { font-size: 12px; padding: 2px 8px; }
  .crews { display: flex; flex-wrap: wrap; gap: 6px; }
  .crews button { display: flex; align-items: center; gap: 6px; padding: 4px 10px; border-radius: 14px; font-weight: 600; }
  .crews button.on { border-color: var(--crew); box-shadow: inset 0 0 0 1px var(--crew); background: color-mix(in srgb, var(--crew) 18%, transparent); }
  .crews .dot { width: 10px; height: 10px; border-radius: 50%; background: var(--crew); }
  .cname { font-weight: 400; color: var(--dim); font-size: 12px; }
  .crew { display: flex; flex-direction: column; gap: 5px; border-top: 1px solid #333; padding-top: 7px; }
  .crew textarea { resize: vertical; font: inherit; font-size: 13px; }
  .nlabel { font-size: 13px; color: var(--dim); }
  .note { display: flex; gap: 8px; justify-content: space-between; text-align: left; font-size: 13px; padding: 4px 8px; }
  .ntext { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .addnote { align-self: flex-start; font-size: 13px; background: none; border: none; color: var(--accent); padding: 2px 0; }
  .addnote:hover { color: var(--text); background: none; }
  .pop {
    position: fixed; z-index: 31; width: 330px; overflow-y: auto; display: flex; flex-direction: column; gap: 8px; padding: 10px 12px;
    background: var(--bg2); border: 1px solid #3a3a3e; border-radius: 10px; box-shadow: 0 12px 32px rgba(0, 0, 0, 0.6);
  }
  header, footer { display: flex; align-items: center; gap: 6px; }
  header strong { flex: 1; }
  label { display: flex; flex-direction: column; gap: 3px; font-size: 13px; color: var(--dim); }
  label.row { flex-direction: row; align-items: center; gap: 8px; }
  label.row input { width: 90px; }
  label select, label input { color: var(--text); }
  .cues { flex: 1; min-height: 120px; overflow-y: auto; border: 1px solid #333; border-radius: 6px; background: var(--bg); }
  .cues button { display: flex; gap: 8px; width: 100%; text-align: left; background: none; border: none; border-radius: 0; padding: 4px 8px; }
  .cues button span { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; color: var(--dim); }
  .cues button.on { background: var(--playhead); }
  .cues button.on span { color: var(--text); }
  .cues b { min-width: 40px; }
  .small { font-size: 12px; margin: 0; }
  .grow { flex: 1; }
  .problem { color: var(--bad); font-size: 13px; margin: 0; }
</style>
