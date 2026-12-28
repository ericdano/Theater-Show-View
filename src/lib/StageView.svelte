<!--
  Full-screen view for the deck crew: a board of panels, each showing one
  device ("Now & next", "Cue list"), the Deck Crew notes of every device, or
  live video from a camera.
  In Arrange mode, panels can be moved (drag the title bar), resized (drag an
  edge or the corner), added and removed. Display sets colours and text size.
  Both are saved on this device, so each crew member keeps their own.
  TV screens saves the board on the server by name, for TV screens (kiosks:
  see Kiosk.svelte), which show it with `kiosk` set: no controls, nothing saved.
-->
<script lang="ts">
  import { app, cameraName, canEdit, confirmAction, crewTitle, currentScope, displayName, removeServerBoard, saveServerBoard } from './store.svelte';
  import {
    COLS, DEFAULT_UPCOMING, MIN_H, MIN_W, PANEL_KINDS, coversDevices, isCamera, isListen, isScript, isTalk, ROWS, addPanel, board, boardLayout, defaultPanels, ensureNotesPanel, ensurePanels, includeNewDevices,
    parseBoardLayout, raise, removePanel, resetBoard, saveBoard, sameLayout, useBoardLayout, type Panel, type PanelKind,
  } from './stage.svelte';
  import { COLOUR_LABELS, PRESETS, TIME_MODES, look, lookStyle, resetLook, saveLook, setColour, useLook, usePreset } from './stageLook.svelte';
  import type { ServerBoard } from './types';
  import StageCrew from './StageCrew.svelte';
  import StageCues from './StageCues.svelte';
  import StageCrewNotes from './StageCrewNotes.svelte';
  import NowPlaying from './NowPlaying.svelte';
  import CameraView from './CameraView.svelte';
  import ListenView from './ListenView.svelte';
  import StageTalk from './StageTalk.svelte';
  import ScriptText from './ScriptText.svelte';

  /** A TV screen: the board only, no controls, nothing saved on this device. */
  let { kiosk = false }: { kiosk?: boolean } = $props();

  const devices = $derived(Object.values(app.devices).sort((a, b) => displayName(a).localeCompare(displayName(b))));
  /** Devices with cues, for the Deck Crew notes panel. */
  const cueDevs = $derived(devices.filter((d) => d.config.kind !== 'music'));
  // Until crew arrange something, show one "Now & next" panel per device.
  const fallback = $derived(defaultPanels(devices));
  const panels = $derived(board.panels ?? fallback);

  let boardEl: HTMLElement | undefined = $state();

  // Phones: panels stack full width, top to bottom, instead of a grid.
  let narrow = $state(false);
  $effect(() => {
    const mq = window.matchMedia('(max-width: 700px)');
    narrow = mq.matches;
    const on = (e: MediaQueryListEvent) => (narrow = e.matches);
    mq.addEventListener('change', on);
    return () => mq.removeEventListener('change', on);
  });
  /** Board order, top to bottom then left to right: the stacking order on a phone. */
  const ordered = $derived(narrow ? [...panels].sort((a, b) => a.y - b.y || a.x - b.x) : panels);

  /** Phone Arrange: move a panel up or down the stack by swapping places with its neighbour. */
  function shift(p: Panel, dir: -1 | 1) {
    const i = ordered.findIndex((o) => o.id === p.id);
    const o = ordered[i + dir];
    if (!o) return;
    [p.x, p.y, o.x, o.y] = [o.x, o.y, p.x, p.y];
    if (p.x === o.x && p.y === o.y) p.y += dir; // same spot: nudge so the order changes
  }
  /** Phone Arrange: drag a panel's bottom edge to set its height in the stack. */
  const STACK_MIN = 15;
  const STACK_MAX = 95;
  function stackResize(e: PointerEvent, p: Panel) {
    if (!board.arranging || !narrow) return;
    e.preventDefault();
    const sec = (e.currentTarget as HTMLElement).closest('section');
    if (!sec) return;
    const vh = window.innerHeight / 100;
    const start = { y: e.clientY, h: sec.getBoundingClientRect().height / vh };
    const id = e.pointerId;
    try {
      (e.currentTarget as HTMLElement).setPointerCapture(id);
    } catch {
      /* the window listeners below still follow the pointer */
    }
    dragging = p.id;
    const move = (ev: PointerEvent) => {
      if (ev.pointerId !== id) return;
      p.stackH = Math.round(clamp(start.h + (ev.clientY - start.y) / vh, STACK_MIN, STACK_MAX));
    };
    const up = (ev: PointerEvent) => {
      if (ev.pointerId !== id) return;
      dragging = null;
      window.removeEventListener('pointermove', move);
      window.removeEventListener('pointerup', up);
      window.removeEventListener('pointercancel', up);
    };
    window.addEventListener('pointermove', move);
    window.addEventListener('pointerup', up);
    window.addEventListener('pointercancel', up);
  }
  /** Keyboard alternative on the phone grip: up/down arrows change the height. */
  function stackKey(e: KeyboardEvent, p: Panel) {
    const d = { ArrowUp: -5, ArrowDown: 5 }[e.key];
    if (!d) return;
    e.preventDefault();
    const sec = (e.currentTarget as HTMLElement).closest('section');
    const cur = p.stackH ?? (sec ? sec.getBoundingClientRect().height / (window.innerHeight / 100) : 40);
    p.stackH = Math.round(clamp(cur + d, STACK_MIN, STACK_MAX));
  }
  const stackHeight = (p: Panel) => {
    if (p.stackH) return `${p.stackH}svh`;
    // A camera's picture, full width, plus its title bar.
    const c = isCamera(p.kind) ? pictureSize(p) : null;
    if (c) return `min(95svh, calc((100vw - 8px) * ${(c.h / c.w).toFixed(4)} + 34px))`;
    return `max(${coversDevices(p.kind) ? 320 : 260}px, ${p.h * 3.2}svh)`;
  };

  /** A camera panel's picture size, once known. */
  function pictureSize(p: Panel) {
    const st = app.cameras.find((c) => c.id === p.cameraId)?.status;
    return st && st.width && st.height ? { w: st.width, h: st.height } : null;
  }

  /** Size a camera panel to its picture: same width, height to match (narrower if it won't fit below). */
  function fitPicture(p: Panel) {
    const pic = pictureSize(p);
    if (!pic || !boardEl) return;
    const rect = boardEl.getBoundingClientRect();
    const cw = rect.width / COLS;
    const ch = rect.height / ROWS;
    const chrome = 40; // title bar, borders and padding
    const want = (((p.w * cw - 8) * pic.h) / pic.w + chrome) / ch;
    if (Math.round(want) <= ROWS - p.y) {
      p.h = clamp(Math.round(want), MIN_H, ROWS - p.y);
    } else {
      p.h = ROWS - p.y;
      p.w = clamp(Math.round((((p.h * ch - chrome) * pic.w) / pic.h + 8) / cw), MIN_W, COLS - p.x);
    }
  }

  /** Panel being moved or resized, for highlighting. */
  let dragging = $state<string | null>(null);
  /** A panel just added, highlighted for a moment so it's easy to spot. */
  let fresh = $state<string | null>(null);
  let addOpen = $state(false);
  let displayOpen = $state(false);

  $effect(() => {
    void JSON.stringify(board.panels);
    void board.known.length;
    void board.notesRemoved;
    void board.from;
    if (!kiosk) saveBoard();
  });

  $effect(() => {
    void JSON.stringify(look);
    if (!kiosk) saveLook();
  });

  // Devices added after the board was arranged still show up, and so does the notes panel.
  // (Not on a TV screen: it shows its board exactly as saved.)
  $effect(() => {
    if (kiosk) return;
    includeNewDevices(devices);
    ensureNotesPanel(devices);
  });

  // TV screens: boards saved on the server by name.
  let tvOpen = $state(false);
  let newBoardName = $state('');
  const editable = $derived(canEdit());

  /** The address a TV opens to show a board, or null when no server is sharing this app's boards. */
  const tvBase = $derived.by(() => {
    const st = app.status;
    if (!st || st.demo) return null;
    if (st.settings.mode === 'client') {
      const a = st.settings.serverAddress.trim();
      if (!a) return null;
      return `http://${/:\d+$/.test(a) ? a : `${a}:47100`}`;
    }
    if (st.share?.running && st.addresses.length) return `http://${st.addresses[0].address}:${st.share.port ?? 47100}`;
    return null;
  });
  const tvUrl = (name: string) => `${tvBase}/?board=${encodeURIComponent(name)}`;

  /** The server board open here, if it is still on the server. */
  const openOnServer = $derived(board.from ? app.boards.find((b) => b.name === board.from) : undefined);
  /** What's on screen here differs from what TVs showing the open board have. */
  const tvBehind = $derived(!!openOnServer && !sameLayout(boardLayout(devices), openOnServer.layout));
  let updated = $state(false);

  async function saveAsBoard(name: string) {
    name = name.trim();
    if (!name) return;
    const existing = app.boards.find((b) => b.name.trim().toLowerCase() === name.toLowerCase());
    if (
      existing &&
      existing.name !== board.from &&
      !(await confirmAction(`Update the board “${existing.name}” with what's on screen here? TVs showing it change to this layout.`, 'Update'))
    )
      return;
    const saved = await saveServerBoard(name, boardLayout(devices));
    if (saved) {
      board.from = saved.name;
      newBoardName = '';
      updated = true;
      setTimeout(() => (updated = false), 2000);
    }
  }

  async function openBoard(b: ServerBoard) {
    const l = parseBoardLayout(b.layout);
    if (!l) return;
    if (!(await confirmAction(`Open “${b.name}” here to change it? It replaces your own Stage view layout and colours on this device.`, 'Open'))) return;
    useBoardLayout(l, b.name);
    useLook(l.look);
    tvOpen = false;
  }

  async function deleteBoard(b: ServerBoard) {
    if (!(await confirmAction(`Delete the board “${b.name}”? TVs showing it keep it on screen until they restart.`, 'Delete'))) return;
    await removeServerBoard(b.name);
    if (board.from === b.name) board.from = undefined;
  }

  let copied = $state('');
  async function copyUrl(name: string) {
    try {
      await navigator.clipboard.writeText(tvUrl(name));
      copied = name;
      setTimeout(() => (copied = ''), 1500);
    } catch {
      /* the address is shown to copy by hand */
    }
  }

  /** Devices with no panel on the board, marked in the Add panel menu. */
  const onBoard = (id: string) => panels.some((p) => p.deviceId === id);

  function startArranging() {
    ensurePanels(devices);
    board.arranging = true;
  }

  let freshTimer: ReturnType<typeof setTimeout> | undefined;
  function add(kind: PanelKind, deviceId = '', cameraId?: string, audioId?: string) {
    fresh = addPanel(devices, deviceId, kind, cameraId, audioId);
    if (cameraId) {
      const p = board.panels?.find((o) => o.id === fresh);
      if (p) fitPicture(p);
    }
    addOpen = false;
    clearTimeout(freshTimer);
    freshTimer = setTimeout(() => (fresh = null), 2000);
  }

  /** Switching a panel between a device view, the all-devices notes view and a camera. */
  function setKind(p: Panel, k: PanelKind) {
    p.kind = k;
    if (isCamera(k)) {
      if (!app.cameras.some((c) => c.id === p.cameraId)) p.cameraId = app.cameras[0]?.id;
    } else if (isListen(k)) {
      if (!app.audio.some((a) => a.id === p.audioId)) p.audioId = app.audio[0]?.id;
    } else if (!coversDevices(k) && !isScript(k) && !app.devices[p.deviceId]) p.deviceId = devices[0]?.config.id ?? '';
  }
  /** Panel kinds offered for a panel: Camera only when there are cameras, Script only with a script. */
  const kindsFor = (p: Panel) =>
    PANEL_KINDS.filter(
      (k) =>
        (!k.camera || app.cameras.length || isCamera(p.kind)) &&
        (!k.script || app.script || isScript(p.kind)) &&
        (!k.audio || app.audio.length || isListen(p.kind)) &&
        (!k.talk || app.intercom?.running || isTalk(p.kind)),
    );

  /** Notes panel device choice: absent `include` means every device, including later ones. */
  function toggleInclude(p: Panel, id: string, on: boolean) {
    const all = cueDevs.map((d) => d.config.id);
    const cur = new Set(p.include ?? all);
    if (on) cur.add(id);
    else cur.delete(id);
    p.include = all.every((i) => cur.has(i)) ? undefined : [...cur];
  }

  /** Notes panel Deck Crew choice: absent `crews` means every crew; none = hide the script's crew cues. */
  function toggleCrew(p: Panel, letter: string, on: boolean) {
    const all = app.crews.map((c) => c.letter);
    const cur = new Set(p.hideCrewCues ? [] : (p.crews ?? all));
    if (on) cur.add(letter);
    else cur.delete(letter);
    p.hideCrewCues = cur.size === 0 || undefined;
    p.crews = cur.size === 0 || all.every((l) => cur.has(l)) ? undefined : all.filter((l) => cur.has(l));
  }

  const clamp = (v: number, lo: number, hi: number) => Math.max(lo, Math.min(hi, v));

  /** Drag a panel's title bar (move) or corner (size), snapping to the grid. */
  /** move: title bar; w: right edge; h: bottom edge; wh: corner. */
  function drag(e: PointerEvent, p: Panel, mode: 'move' | 'w' | 'h' | 'wh') {
    if (!board.arranging || narrow || !boardEl || e.button !== 0) return;
    if ((e.target as HTMLElement).closest('button, select, input, label, summary, details')) return;
    e.preventDefault();
    raise(p.id);
    const rect = boardEl.getBoundingClientRect();
    const cw = rect.width / COLS;
    const ch = rect.height / ROWS;
    const start = { x: e.clientX, y: e.clientY, px: p.x, py: p.y, pw: p.w, ph: p.h };
    const id = e.pointerId;
    try {
      (e.currentTarget as HTMLElement).setPointerCapture(id);
    } catch {
      /* the window listeners below still follow the pointer */
    }
    dragging = p.id;
    const move = (ev: PointerEvent) => {
      if (ev.pointerId !== id) return;
      const dx = Math.round((ev.clientX - start.x) / cw);
      const dy = Math.round((ev.clientY - start.y) / ch);
      if (mode === 'move') {
        p.x = clamp(start.px + dx, 0, COLS - p.w);
        p.y = clamp(start.py + dy, 0, ROWS - p.h);
      } else {
        if (mode !== 'h') p.w = clamp(start.pw + dx, MIN_W, COLS - p.x);
        if (mode !== 'w') p.h = clamp(start.ph + dy, MIN_H, ROWS - p.y);
      }
    };
    const up = (ev: PointerEvent) => {
      if (ev.pointerId !== id) return;
      dragging = null;
      window.removeEventListener('pointermove', move);
      window.removeEventListener('pointerup', up);
      window.removeEventListener('pointercancel', up);
    };
    // On the window, so the drag can't be lost if the pointer outruns the handle.
    window.addEventListener('pointermove', move);
    window.addEventListener('pointerup', up);
    window.addEventListener('pointercancel', up);
  }

  /** Keyboard arranging: arrows move the panel, Shift+arrows resize it. */
  function key(e: KeyboardEvent, p: Panel) {
    if (!board.arranging) return;
    const d = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[e.key];
    if (!d) return;
    e.preventDefault();
    if (e.shiftKey) {
      p.w = clamp(p.w + d[0], MIN_W, COLS - p.x);
      p.h = clamp(p.h + d[1], MIN_H, ROWS - p.y);
    } else {
      p.x = clamp(p.x + d[0], 0, COLS - p.w);
      p.y = clamp(p.y + d[1], 0, ROWS - p.h);
    }
  }

  /** Moving a divider in the automatic layout keeps that layout as the crew's own. */
  function setSplit(p: Panel, v: number) {
    const own = ensurePanels(devices).find((o) => o.id === p.id);
    if (own) own.split = v;
  }

  const kindLabel = (k: PanelKind) => PANEL_KINDS.find((o) => o.kind === k)?.label ?? k;
</script>

<div class="stage" class:narrow style:background={look.colours.bg}>
  {#if !kiosk}
  <header>
    {#if !narrow}<strong>Stage view</strong>{/if}
    <span class="grow"></span>
    {#if board.arranging}
      <details class="menu" bind:open={addOpen}>
        <summary class="btn">＋ Add panel</summary>
        <div class="menubody addmenu">
          <button onclick={() => add('crewnotes')}>
            <strong>Deck Crew notes</strong><span class="dim">Notes from every device</span>
          </button>
          {#each devices as d (d.config.id)}
            <div class="mdev">{displayName(d)}{onBoard(d.config.id) ? '' : ' · not on the board'}</div>
            {#if d.config.kind === 'music'}
              <button onclick={() => add('crew', d.config.id)}><strong>Now playing</strong><span class="dim">The track, artist and time left</span></button>
            {:else}
              <button onclick={() => add('crew', d.config.id)}><strong>Now &amp; next</strong><span class="dim">Running, standby and the cues after</span></button>
              <button onclick={() => add('cues', d.config.id)}><strong>Cue list</strong><span class="dim">The whole list, following standby</span></button>
            {/if}
          {/each}
          {#if app.script}
            <button onclick={() => add('script')}><strong>Script</strong><span class="dim">Follows the show to the last cue</span></button>
          {/if}
          {#if app.intercom?.running}
            <button onclick={() => add('talk')}><strong>Talk</strong><span class="dim">Who is talking on each channel, and hold to talk</span></button>
          {/if}
          {#if app.audio.length}
            <div class="mdev">Audio</div>
            {#each app.audio as a (a.id)}
              <button onclick={() => add('listen', '', undefined, a.id)}><strong>Listen: {a.name}</strong><span class="dim">Sound, with a volume control</span></button>
            {/each}
          {:else if app.audioSupported}
            <div class="mdev">Audio</div>
            <p class="mhint dim">
              To listen here, first add an audio source under <strong>Audio</strong> in the device list (＋, edit passcode): an input from the
              sound desk, or an app such as Music or QLab.
            </p>
          {/if}
          {#if app.cameras.length}
            <div class="mdev">Cameras</div>
            {#each app.cameras as c (c.id)}
              <button onclick={() => add('camera', '', c.id)}><strong>{cameraName(c)}</strong><span class="dim">Live video</span></button>
            {/each}
          {/if}
        </div>
      </details>
      <button onclick={resetBoard} title="One Now & next panel per device">Reset</button>
      <button class="primary" onclick={() => (board.arranging = false)}>Done</button>
    {:else}
      <button onclick={startArranging} title="Move, resize, add and remove panels">Arrange</button>
    {/if}
    <details class="menu" bind:open={displayOpen}>
      <summary class="btn" title="Colours and text size">Display</summary>
      <div class="menubody display">
        <div class="presets">
          {#each PRESETS as pr (pr.id)}
            <button class:on={look.preset === pr.id} onclick={() => usePreset(pr.id)} style:background={pr.colours.panel} style:color={pr.colours.text} style:border-color={pr.colours.accent}>
              <span style:color={pr.colours.num}>12</span> {pr.label}
            </button>
          {/each}
        </div>
        <div class="colours">
          {#each COLOUR_LABELS as c (c.key)}
            <label><input type="color" value={look.colours[c.key]} oninput={(e) => setColour(c.key, e.currentTarget.value)} /> {c.label}</label>
          {/each}
        </div>
        <div class="timemode" role="radiogroup" aria-label="Running cues show">
          <span>Running cues show</span>
          {#each TIME_MODES as t (t.mode)}
            <button role="radio" aria-checked={look.time === t.mode} class:on={look.time === t.mode} onclick={() => (look.time = t.mode)}>{t.label}</button>
          {/each}
        </div>
        <p class="dim small tip">Tap a running cue to see the other time for a few seconds.</p>
        <label class="size">
          Text size
          <input type="range" min="0.7" max="1.6" step="0.05" bind:value={look.scale} />
          <span>{Math.round(look.scale * 100)}%</span>
        </label>
        <div class="row"><span class="dim small">Saved on this device.</span><span class="grow"></span><button onclick={resetLook}>Reset</button></div>
      </div>
    </details>
    <!-- TV screens are set up from a computer (the server, or a desktop app connected to it), not phones and tablets. -->
    {#if !app.status?.clientOnly}
    {#if editable && board.from && (tvBehind || updated)}
      <button class="primary" disabled={!tvBehind} onclick={() => saveAsBoard(board.from ?? '')} title="Send what's on screen here to every TV showing “{board.from}”">
        {tvBehind ? `Update TV “${board.from}”` : 'TVs updated'}
      </button>
    {/if}
    <details class="menu" bind:open={tvOpen}>
      <summary class="btn" title="Boards for TV screens, saved on the server">TV screens</summary>
      <div class="menubody tv">
        {#if editable && board.from}
          <button class="primary" disabled={!tvBehind} onclick={() => saveAsBoard(board.from ?? '')}>
            {tvBehind ? `Update TVs showing “${board.from}”` : `TVs showing “${board.from}” are up to date`}
          </button>
        {/if}
        {#if editable}
          <form class="newboard" onsubmit={(e) => { e.preventDefault(); saveAsBoard(newBoardName); }}>
            <input placeholder="Name, e.g. Backstage TV" maxlength="60" bind:value={newBoardName} aria-label="Board name" />
            <button type="submit" disabled={!newBoardName.trim()}>Save as a new board</button>
          </form>
        {/if}
        {#each app.boards as b (b.name)}
          <div class="brow">
            <span class="bname">{b.name}{board.from === b.name ? ' · open here' : ''}</span>
            <button onclick={() => openBoard(b)} title="Show this board here, to change it">Open</button>
            {#if editable && board.from !== b.name}<button onclick={() => saveAsBoard(b.name)} title="Send what's on screen here to every TV showing this board">Update</button>{/if}
            {#if tvBase}<button onclick={() => copyUrl(b.name)} title={tvUrl(b.name)}>{copied === b.name ? 'Copied' : 'Copy address'}</button>{/if}
            {#if editable}<button class="icon" title="Delete board" aria-label="Delete board {b.name}" onclick={() => deleteBoard(b)}>✕</button>{/if}
          </div>
          {#if tvBase}<div class="burl">{tvUrl(b.name)}</div>{/if}
        {:else}
          <p class="dim small">No boards saved yet.</p>
        {/each}
        <p class="dim small">
          A TV screen is a browser (on a Raspberry Pi, for example) opened at a board's address. It shows that board full screen, watch-only. Changes you make here reach the TVs when you press Update.
          {#if !tvBase && app.status?.settings.mode !== 'client'}TVs need a server: turn on <em>Act as a Theater Show View server</em> in Settings.{/if}
          {#if !editable}Saving boards needs the edit passcode.{/if}
          TVs are wide (16:9): arrange in a wide window for the closest match.
        </p>
      </div>
    </details>
    {/if}
    <button onclick={() => (app.stageMode = false)}>{narrow ? 'Exit' : 'Exit (Esc)'}</button>
  </header>
  {/if}

  <div class="board" class:arranging={board.arranging} class:stack={narrow} bind:this={boardEl} style={lookStyle(look)}>
    {#each ordered as p, i (p.id)}
      {@const all = coversDevices(p.kind)}
      {@const camPanel = isCamera(p.kind)}
      {@const cam = camPanel ? app.cameras.find((c) => c.id === p.cameraId) : undefined}
      {@const scriptPanel = isScript(p.kind)}
      {@const listenPanel = isListen(p.kind)}
      {@const talkPanel = isTalk(p.kind)}
      {@const src = listenPanel ? app.audio.find((a) => a.id === p.audioId) : undefined}
      {@const d = all || camPanel || scriptPanel || listenPanel || talkPanel ? undefined : app.devices[p.deviceId]}
      <section
        class="panel"
        class:dragging={dragging === p.id}
        class:fresh={fresh === p.id}
        style:z-index={narrow ? null : (p.z ?? 0)}
        style:left={narrow ? null : `${(p.x / COLS) * 100}%`}
        style:top={narrow ? null : `${(p.y / ROWS) * 100}%`}
        style:width={narrow ? null : `${(p.w / COLS) * 100}%`}
        style:height={narrow ? stackHeight(p) : `${(p.h / ROWS) * 100}%`}
        class:campanel={camPanel}
        aria-label={all ? 'Deck Crew notes' : scriptPanel ? 'Script' : talkPanel ? 'Talk' : listenPanel ? `Listen: ${src?.name ?? 'removed'}` : camPanel ? `Camera: ${cam ? cameraName(cam) : 'removed'}` : `${d ? displayName(d) : 'Missing device'}: ${d?.config.kind === 'music' ? 'Now playing' : kindLabel(p.kind)}`}
      >
        <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_static_element_interactions -->
        <div
          class="ptitle"
          tabindex={board.arranging ? 0 : -1}
          onpointerdown={(e) => drag(e, p, 'move')}
          onkeydown={(e) => key(e, p)}
          title={board.arranging ? 'Drag to move; arrow keys move, Shift+arrows resize' : ''}
        >
          {#if all}
            <span class="pname">Deck Crew notes{p.include ? ` · ${p.include.length} of ${cueDevs.length} devices` : ''}</span>
          {:else if scriptPanel}
            <span class="pname">{app.script?.title || 'Script'}</span>
          {:else if talkPanel}
            <span class="dot {app.intercom?.running ? 'live' : 'off'}"></span>
            <span class="pname">Talk</span>
          {:else if listenPanel}
            {#if src}
              <span class="dot {src.status.state === 'live' ? 'live' : src.status.state === 'waiting' ? 'waiting' : 'connecting'}" title={src.status.detail || src.status.state}></span>
              <span class="pname">{src.name}</span>
            {:else}
              <span class="pname dim">Audio source no longer available</span>
            {/if}
          {:else if camPanel}
            {#if cam}
              {@const st = cam.status.state}
              <span class="dot {st === 'live' ? 'live' : st === 'waiting' ? 'waiting' : 'connecting'}" title={st === 'live' ? 'Camera connected' : cam.status.detail || 'Connecting to the camera'}></span>
              <span class="pname">{cameraName(cam)}</span>
            {:else}
              <span class="pname dim">Camera no longer available</span>
            {/if}
          {:else if d}
            <span class="dot {d.status.state}" title={d.status.state === 'live' ? 'Connected' : d.status.detail || d.status.state}></span>
            <span class="pname">{displayName(d)}{currentScope(d) && currentScope(d)?.name !== displayName(d) ? ` · ${currentScope(d)?.name}` : ''}</span>
          {:else}
            <span class="pname dim">Device no longer available</span>
          {/if}
          {#if board.arranging}
            {#if d?.config.kind !== 'music'}
              <select bind:value={() => p.kind, (k) => setKind(p, k)} aria-label="What this panel shows">
                {#each kindsFor(p) as k (k.kind)}<option value={k.kind}>{k.label}</option>{/each}
              </select>
            {/if}
            {#if camPanel}
              <select bind:value={p.cameraId} aria-label="Camera shown">
                {#each app.cameras as c (c.id)}<option value={c.id}>{cameraName(c)}</option>{/each}
              </select>
              {#if !narrow}
                <button class="fit" disabled={!pictureSize(p)} title={pictureSize(p) ? "Make the panel the picture's shape" : 'Available once the picture has arrived'} onclick={() => fitPicture(p)}>Fit</button>
              {/if}
            {:else if listenPanel}
              <select bind:value={p.audioId} aria-label="Audio source played">
                {#each app.audio as a (a.id)}<option value={a.id}>{a.name}</option>{/each}
              </select>
            {:else if scriptPanel}
              <!-- Nothing to choose: there is one script. -->
            {:else if all}
              <select bind:value={() => p.notesMode ?? 'now', (v) => (p.notesMode = v)} aria-label="Which notes">
                <option value="now">Now &amp; next</option>
                <option value="all">Every note</option>
              </select>
              <details class="pick">
                <summary>Devices</summary>
                <div class="pickmenu">
                  {#each cueDevs as o (o.config.id)}
                    <label>
                      <input type="checkbox" checked={!p.include || p.include.includes(o.config.id)} onchange={(e) => toggleInclude(p, o.config.id, e.currentTarget.checked)} />
                      {displayName(o)}
                    </label>
                  {/each}
                  {#if app.marks.some((m) => m.deviceKind === 'crew')}
                    {#each app.crews as c (c.letter)}
                      <label>
                        <input type="checkbox" checked={!p.hideCrewCues && (!p.crews || p.crews.includes(c.letter))} onchange={(e) => toggleCrew(p, c.letter, e.currentTarget.checked)} />
                        <span class="crewdot" style:background={c.colour}></span>{crewTitle(c)}
                      </label>
                    {/each}
                  {/if}
                </div>
              </details>
            {:else}
              <select bind:value={p.deviceId} aria-label="Device shown">
                {#each devices as o (o.config.id)}<option value={o.config.id}>{displayName(o)}</option>{/each}
              </select>
              {#if p.kind === 'crew' && d?.config.kind !== 'music'}
                <select bind:value={() => p.upcoming ?? DEFAULT_UPCOMING, (v) => (p.upcoming = Number(v))} aria-label="Cues listed under Up next" title="Cues listed under Up next">
                  {#each [1, 2, 3, 4, 5, 6, 7, 8, 10] as n (n)}<option value={n}>Next {n}</option>{/each}
                </select>
              {/if}
            {/if}
            {#if narrow}
              <button class="icon" title="Move up" aria-label="Move panel up" disabled={i === 0} onclick={() => shift(p, -1)}>↑</button>
              <button class="icon" title="Move down" aria-label="Move panel down" disabled={i === ordered.length - 1} onclick={() => shift(p, 1)}>↓</button>
            {/if}
            <button class="icon" title="Remove panel" aria-label="Remove panel" onclick={() => removePanel(p.id)}>✕</button>
          {:else}
            <span class="kind">{d?.config.kind === 'music' ? 'Now playing' : kindLabel(p.kind)}</span>
          {/if}
        </div>
        {#if d && d.status.state !== 'live' && d.status.state !== 'off'}
          <div class="lost">Connection lost: showing the last known state.</div>
        {/if}
        <div class="pbody">
          {#if all}<StageCrewNotes panel={p} devices={cueDevs} />
          {:else if scriptPanel}
            {#if app.script}
              <ScriptText script={app.script} marks={app.marks} live={app.scriptLive} line={app.scriptLive.line ?? null} compact follow />
            {:else}
              <p class="dim empty">No script yet: import one on the computer running the show.</p>
            {/if}
          {:else if camPanel}
            {#if p.cameraId}<CameraView cameraId={p.cameraId} />{/if}
          {:else if talkPanel}
            <StageTalk {kiosk} />
          {:else if listenPanel}
            {#if p.audioId}<ListenView audioId={p.audioId} big autostart={kiosk} />{/if}
          {:else if d}
            {#if d.config.kind === 'music'}<NowPlaying device={d} />
            {:else if p.kind === 'cues'}<StageCues device={d} />
            {:else}<StageCrew device={d} upcoming={p.upcoming ?? DEFAULT_UPCOMING} bind:split={() => p.split, (v) => setSplit(p, v)} />{/if}
          {/if}
        </div>
        {#if board.arranging && !narrow}
          <!-- Resize grips. Keyboard alternative: Shift+arrows on the title bar. -->
          <!-- svelte-ignore a11y_no_static_element_interactions -->
          <div class="edge right" title="Drag to change the width" onpointerdown={(e) => drag(e, p, 'w')}></div>
          <!-- svelte-ignore a11y_no_static_element_interactions -->
          <div class="edge bottom" title="Drag to change the height" onpointerdown={(e) => drag(e, p, 'h')}></div>
          <!-- svelte-ignore a11y_no_static_element_interactions -->
          <div class="resize" title="Drag to resize" onpointerdown={(e) => drag(e, p, 'wh')}><span>◢</span></div>
        {/if}
        {#if board.arranging && narrow}
          <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
          <div
            class="stackgrip"
            role="separator"
            aria-orientation="horizontal"
            aria-label="Panel height: drag, or use the up and down arrow keys"
            tabindex="0"
            title="Drag to change the height"
            onpointerdown={(e) => stackResize(e, p)}
            onkeydown={(e) => stackKey(e, p)}
            ondblclick={() => (p.stackH = undefined)}
          ><span></span></div>
        {/if}
      </section>
    {:else}
      <p class="empty dim">
        {#if !devices.length}No devices yet. Add a device, then come back to Stage view.
        {:else if kiosk}No panels on this board.
        {:else if board.arranging}No panels on the board. Use Add panel to put some back, or Reset for one panel per device.
        {:else}No panels on the board. Tap Arrange, then Add panel, or Reset for one panel per device.{/if}
      </p>
    {/each}
  </div>
</div>

<style>
  .stage { height: 100%; display: flex; flex-direction: column; background: #000; }
  .menu { position: relative; }
  .menu summary { list-style: none; }
  .menu summary::-webkit-details-marker { display: none; }
  .btn { cursor: pointer; padding: 4px 10px; border: 1px solid #3a3a3e; border-radius: 6px; background: var(--bg3); color: var(--text); font-size: 14px; }
  .menubody { position: absolute; right: 0; top: calc(100% + 6px); z-index: 1000; background: #1b1b1f; border: 1px solid #3a3a3e; border-radius: 10px; padding: 8px; box-shadow: 0 8px 30px rgba(0, 0, 0, 0.6); color: var(--text); }
  .addmenu { display: grid; gap: 4px; min-width: 260px; max-height: 70vh; overflow-y: auto; }
  .addmenu button { display: flex; flex-direction: column; align-items: flex-start; gap: 1px; text-align: left; background: none; border-color: transparent; }
  .addmenu button:hover { background: var(--bg3); }
  .addmenu .dim { font-size: 12px; }
  .mhint { margin: 0; padding: 2px 8px 4px; font-size: 12px; max-width: 280px; }
  .mdev { margin-top: 6px; padding: 4px 8px 0; border-top: 1px solid #2c2c30; font-size: 12px; color: var(--dim); text-transform: uppercase; letter-spacing: 0.05em; }
  .display { width: min(340px, 90vw); display: grid; gap: 10px; }
  .tv { width: min(420px, 92vw); display: grid; gap: 8px; }
  .tv p { margin: 4px 0 0; }
  .newboard { display: flex; gap: 6px; }
  .newboard input { flex: 1; min-width: 0; }
  .brow { display: flex; align-items: center; gap: 6px; border-top: 1px solid #2c2c30; padding-top: 6px; }
  .bname { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .brow button { font-size: 13px; padding: 3px 8px; }
  .burl { font-size: 11px; color: var(--dim); user-select: all; -webkit-user-select: all; overflow-wrap: anywhere; margin-top: -4px; }
  .presets { display: grid; grid-template-columns: 1fr 1fr; gap: 6px; }
  .presets button { text-align: left; border-width: 1px; border-style: solid; opacity: 0.85; }
  .presets button.on { opacity: 1; box-shadow: 0 0 0 2px var(--accent); }
  .colours { display: grid; grid-template-columns: 1fr 1fr; gap: 6px 10px; }
  .colours label, .size { display: flex; align-items: center; gap: 8px; color: var(--text); font-size: 13px; }
  .colours input { width: 32px; height: 24px; padding: 0; border: none; background: none; }
  .size input { flex: 1; }
  .timemode { display: flex; align-items: center; gap: 4px; flex-wrap: wrap; font-size: 13px; color: var(--text); }
  .timemode span { margin-right: 6px; }
  .timemode button { padding: 3px 9px; font-size: 13px; }
  .timemode button.on { background: var(--accent); border-color: var(--accent); color: #fff; }
  .tip { margin: -4px 0 0; }
  .display .row { display: flex; align-items: center; gap: 8px; }
  .small { font-size: 12px; }
  header { display: flex; align-items: center; gap: 8px; padding: 8px 12px; color: var(--dim); font-size: 14px; flex-wrap: wrap; }
  header strong { color: var(--text); font-weight: 500; }
  .grow { flex: 1; }
  .pick { position: relative; font-size: 12px; }
  .pick summary { cursor: pointer; padding: 3px 8px; border: 1px solid #3a3a3e; border-radius: 6px; background: var(--bg3); list-style: none; }
  .pickmenu { position: absolute; right: 0; top: calc(100% + 4px); z-index: 10; background: #1b1b1f; border: 1px solid #3a3a3e; border-radius: 8px; padding: 8px 10px; display: grid; gap: 6px; min-width: 180px; }
  .pickmenu label { display: flex; gap: 8px; align-items: center; white-space: nowrap; color: var(--text); font-size: 14px; }
  .crewdot { width: 10px; height: 10px; border-radius: 50%; flex: none; margin-right: -2px; }
  .board { position: relative; flex: 1; min-height: 0; margin: 0 4px 4px; color: var(--text); }
  .board.arranging {
    background-image:
      linear-gradient(to right, var(--s-line) 1px, transparent 1px),
      linear-gradient(to bottom, var(--s-line) 1px, transparent 1px);
    background-size: calc(100% / 24) calc(100% / 24);
  }
  .panel { position: absolute; box-sizing: border-box; padding: 3px; display: flex; flex-direction: column; }
  .panel > .ptitle, .panel > .pbody, .panel > .lost { background: var(--s-panel); }
  .ptitle { display: flex; align-items: center; gap: 8px; padding: 5px 10px; border: 1px solid var(--s-line); border-bottom: none; border-radius: 8px 8px 0 0; font-size: 13px; color: var(--dim); min-width: 0; }
  .arranging .panel > .ptitle { cursor: move; background: #16161a; touch-action: none; color: var(--text); min-height: 32px; }
  /* While arranging, touches move panels instead of scrolling or selecting text. */
  .board.arranging { touch-action: none; -webkit-user-select: none; user-select: none; -webkit-touch-callout: none; }
  .panel.dragging .ptitle, .panel.dragging .pbody { border-color: var(--accent); }
  .arranging .ptitle:focus-visible { outline: 2px solid var(--accent); }
  .pname { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .kind { font-size: 11px; text-transform: uppercase; letter-spacing: 0.06em; }
  .ptitle select { font-size: 12px; max-width: 30%; }
  .ptitle .fit { font-size: 12px; padding: 2px 8px; }
  .panel.campanel .pbody { background: #000; }
  .lost { background: #5a2420 !important; color: #ffd0cb; padding: 4px 10px; font-size: 13px; }
  /* Arrange controls keep the app's own colours, whatever the display colours. */
  .ptitle :is(select, button), .pick summary, .pickmenu label { color: #dcdcdc; }
  .arranging .panel > .ptitle { color: #dcdcdc; }
  .panel.fresh .ptitle, .panel.fresh .pbody { border-color: var(--live); box-shadow: 0 0 0 2px var(--live); }
  .pbody { flex: 1; min-height: 0; border: 1px solid var(--s-line); border-top: none; border-radius: 0 0 8px 8px; overflow: hidden; }
  .arranging .panel .pbody { border-color: #2e3440; }
  /* Resize grips: the whole right and bottom edges, and a large corner. */
  .edge { position: absolute; z-index: 2; touch-action: none; }
  .edge.right { top: 40px; right: 0; bottom: 40px; width: 16px; cursor: ew-resize; }
  .edge.bottom { left: 0; right: 40px; bottom: 0; height: 16px; cursor: ns-resize; }
  .edge::after { content: ''; position: absolute; background: var(--accent); opacity: 0.35; border-radius: 3px; }
  .edge.right::after { top: 50%; right: 5px; width: 4px; height: 48px; transform: translateY(-50%); }
  .edge.bottom::after { left: 50%; bottom: 5px; height: 4px; width: 48px; transform: translateX(-50%); }
  .edge:hover::after, .panel.dragging .edge::after { opacity: 0.9; }
  .resize { z-index: 3; position: absolute; right: 0; bottom: 0; width: 40px; height: 40px; cursor: nwse-resize; touch-action: none; display: flex; align-items: flex-end; justify-content: flex-end; }
  .resize span { color: var(--accent); font-size: 22px; line-height: 1; padding: 0 5px 3px 0; opacity: 0.85; }
  @media (pointer: coarse) {
    .arranging .ptitle { min-height: 44px; }
    .edge.right { width: 32px; top: 56px; bottom: 64px; }
    .edge.bottom { height: 32px; right: 64px; }
    .resize { width: 64px; height: 64px; }
    .resize span { font-size: 30px; }
  }
  .empty { padding: 40px; text-align: center; }
  /* Phones: one scrolling column of full-width panels. */
  .board.stack { overflow-y: auto; display: flex; flex-direction: column; gap: 6px; background-image: none; touch-action: pan-y; -webkit-user-select: auto; user-select: auto; }
  .board.stack .panel { position: relative; flex: none; width: 100%; padding: 0; }
  .board.stack .ptitle { cursor: default; flex-wrap: wrap; row-gap: 4px; touch-action: pan-y; }
  .board.stack .ptitle select { max-width: none; }
  .stackgrip { position: absolute; left: 0; right: 0; bottom: 0; height: 36px; z-index: 2; touch-action: none; cursor: ns-resize; display: flex; align-items: flex-end; justify-content: center; }
  .stackgrip span { width: 64px; height: 6px; margin-bottom: 6px; border-radius: 3px; background: var(--accent); opacity: 0.6; }
  .panel.dragging .stackgrip span { opacity: 1; }
  .narrow header { padding: 6px 8px; gap: 6px; position: relative; }
  /* Phones: menus open full width under the header instead of off the left edge. */
  .narrow .menu { position: static; }
  .narrow .menubody { left: 8px; right: 8px; width: auto; min-width: 0; max-height: 75svh; overflow-y: auto; }
</style>
