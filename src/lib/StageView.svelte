<!--
  Full-screen view for the stage crew: a board of panels, each showing one
  device ("Now & next", "Cue list" or "Notes"). In Arrange mode, panels can be
  moved (drag the title bar), resized (drag the corner), added and removed.
  The arrangement is saved on this device, so each crew member keeps their own.
-->
<script lang="ts">
  import { app, currentScope, displayName } from './store.svelte';
  import {
    COLS, MIN_H, MIN_W, PANEL_KINDS, ROWS, addPanel, board, defaultPanels, ensurePanels, includeNewDevices, raise, removePanel, resetBoard,
    saveBoard, type Panel, type PanelKind,
  } from './stage.svelte';
  import StageCrew from './StageCrew.svelte';
  import StageCues from './StageCues.svelte';
  import StageNotes from './StageNotes.svelte';

  const devices = $derived(Object.values(app.devices).sort((a, b) => displayName(a).localeCompare(displayName(b))));
  // Until crew arrange something, show one "Now & next" panel per device.
  const fallback = $derived(defaultPanels(devices));
  const panels = $derived(board.panels ?? fallback);

  let boardEl: HTMLElement | undefined = $state();
  /** Panel being moved or resized, for highlighting. */
  let dragging = $state<string | null>(null);
  let addDevice = $state('');
  let addKind = $state<PanelKind>('crew');

  $effect(() => {
    void JSON.stringify(board.panels);
    void board.known.length;
    saveBoard();
  });

  // Devices added after the board was arranged still show up.
  $effect(() => {
    includeNewDevices(devices);
  });

  /** Devices with no panel on the board, offered in Arrange mode. */
  const missing = $derived(devices.filter((d) => !panels.some((p) => p.deviceId === d.config.id)));

  function startArranging() {
    ensurePanels(devices);
    board.arranging = true;
  }

  function add() {
    const id = addDevice || devices[0]?.config.id;
    if (id) addPanel(devices, id, addKind);
  }

  const clamp = (v: number, lo: number, hi: number) => Math.max(lo, Math.min(hi, v));

  /** Drag a panel's title bar (move) or corner (size), snapping to the grid. */
  /** move: title bar; w: right edge; h: bottom edge; wh: corner. */
  function drag(e: PointerEvent, p: Panel, mode: 'move' | 'w' | 'h' | 'wh') {
    if (!board.arranging || !boardEl || e.button !== 0) return;
    if ((e.target as HTMLElement).closest('button, select')) return;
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

<div class="stage">
  <header>
    <strong>Stage view</strong>
    <span class="grow"></span>
    {#if board.arranging}
      <span class="addbar">
        <select bind:value={addDevice} aria-label="Device for the new panel">
          {#each devices as d (d.config.id)}<option value={d.config.id}>{displayName(d)}</option>{/each}
        </select>
        <select bind:value={addKind} aria-label="What the new panel shows">
          {#each PANEL_KINDS as k (k.kind)}<option value={k.kind} title={k.hint}>{k.label}</option>{/each}
        </select>
        <button onclick={add} disabled={devices.length === 0}>＋ Add panel</button>
      </span>
      {#each missing as d (d.config.id)}
        <button class="missing" title="Add a Now & next panel for {displayName(d)}" onclick={() => addPanel(devices, d.config.id, 'crew')}>＋ {displayName(d)}</button>
      {/each}
      <button onclick={resetBoard} title="One Now & next panel per device">Reset</button>
      <button class="primary" onclick={() => (board.arranging = false)}>Done</button>
    {:else}
      <button onclick={startArranging} title="Move, resize, add and remove panels">Arrange</button>
    {/if}
    <button onclick={() => (app.stageMode = false)}>Exit (Esc)</button>
  </header>

  <div class="board" class:arranging={board.arranging} bind:this={boardEl}>
    {#each panels as p (p.id)}
      {@const d = app.devices[p.deviceId]}
      <section
        class="panel"
        class:dragging={dragging === p.id}
        style:z-index={p.z ?? 0}
        style:left="{(p.x / COLS) * 100}%"
        style:top="{(p.y / ROWS) * 100}%"
        style:width="{(p.w / COLS) * 100}%"
        style:height="{(p.h / ROWS) * 100}%"
        aria-label="{d ? displayName(d) : 'Missing device'}: {kindLabel(p.kind)}"
      >
        <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_static_element_interactions -->
        <div
          class="ptitle"
          tabindex={board.arranging ? 0 : -1}
          onpointerdown={(e) => drag(e, p, 'move')}
          onkeydown={(e) => key(e, p)}
          title={board.arranging ? 'Drag to move; arrow keys move, Shift+arrows resize' : ''}
        >
          {#if d}
            <span class="dot {d.status.state}" title={d.status.state === 'live' ? 'Connected' : d.status.detail || d.status.state}></span>
            <span class="pname">{displayName(d)}{currentScope(d) && currentScope(d)?.name !== displayName(d) ? ` · ${currentScope(d)?.name}` : ''}</span>
          {:else}
            <span class="pname dim">Device no longer available</span>
          {/if}
          {#if board.arranging}
            <select bind:value={p.kind} aria-label="What this panel shows">
              {#each PANEL_KINDS as k (k.kind)}<option value={k.kind}>{k.label}</option>{/each}
            </select>
            <select bind:value={p.deviceId} aria-label="Device shown">
              {#each devices as o (o.config.id)}<option value={o.config.id}>{displayName(o)}</option>{/each}
            </select>
            <button class="icon" title="Remove panel" aria-label="Remove panel" onclick={() => removePanel(p.id)}>✕</button>
          {:else}
            <span class="kind">{kindLabel(p.kind)}</span>
          {/if}
        </div>
        {#if d && d.status.state !== 'live' && d.status.state !== 'off'}
          <div class="lost">Connection lost: showing the last known state.</div>
        {/if}
        <div class="pbody">
          {#if d}
            {#if p.kind === 'crew'}<StageCrew device={d} bind:split={() => p.split, (v) => setSplit(p, v)} />
            {:else if p.kind === 'cues'}<StageCues device={d} />
            {:else}<StageNotes device={d} />{/if}
          {/if}
        </div>
        {#if board.arranging}
          <!-- Resize grips. Keyboard alternative: Shift+arrows on the title bar. -->
          <!-- svelte-ignore a11y_no_static_element_interactions -->
          <div class="edge right" title="Drag to change the width" onpointerdown={(e) => drag(e, p, 'w')}></div>
          <!-- svelte-ignore a11y_no_static_element_interactions -->
          <div class="edge bottom" title="Drag to change the height" onpointerdown={(e) => drag(e, p, 'h')}></div>
          <!-- svelte-ignore a11y_no_static_element_interactions -->
          <div class="resize" title="Drag to resize" onpointerdown={(e) => drag(e, p, 'wh')}><span>◢</span></div>
        {/if}
      </section>
    {:else}
      <p class="empty dim">No devices yet. Add a device, then come back to Stage view.</p>
    {/each}
  </div>
</div>

<style>
  .stage { height: 100%; display: flex; flex-direction: column; background: #000; }
  header { display: flex; align-items: center; gap: 8px; padding: 8px 12px; color: var(--dim); font-size: 14px; flex-wrap: wrap; }
  header strong { color: var(--text); font-weight: 500; }
  .grow { flex: 1; }
  .addbar { display: flex; gap: 6px; align-items: center; }
  .missing { border-style: dashed; }
  .board { position: relative; flex: 1; min-height: 0; margin: 0 4px 4px; }
  .board.arranging {
    background-image:
      linear-gradient(to right, #1a1a1d 1px, transparent 1px),
      linear-gradient(to bottom, #1a1a1d 1px, transparent 1px);
    background-size: calc(100% / 24) calc(100% / 24);
  }
  .panel { position: absolute; box-sizing: border-box; padding: 3px; display: flex; flex-direction: column; }
  .panel > .ptitle, .panel > .pbody, .panel > .lost { background: #050506; }
  .ptitle { display: flex; align-items: center; gap: 8px; padding: 5px 10px; border: 1px solid #222226; border-bottom: none; border-radius: 8px 8px 0 0; font-size: 13px; color: var(--dim); min-width: 0; }
  .arranging .ptitle { cursor: move; background: #16161a; touch-action: none; color: var(--text); min-height: 32px; }
  /* While arranging, touches move panels instead of scrolling or selecting text. */
  .board.arranging { touch-action: none; -webkit-user-select: none; user-select: none; -webkit-touch-callout: none; }
  .panel.dragging .ptitle, .panel.dragging .pbody { border-color: var(--accent); }
  .arranging .ptitle:focus-visible { outline: 2px solid var(--accent); }
  .pname { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .kind { font-size: 11px; text-transform: uppercase; letter-spacing: 0.06em; }
  .ptitle select { font-size: 12px; max-width: 30%; }
  .lost { background: #5a2420 !important; color: #ffd0cb; padding: 4px 10px; font-size: 13px; }
  .pbody { flex: 1; min-height: 0; border: 1px solid #222226; border-top: none; border-radius: 0 0 8px 8px; overflow: hidden; }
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
</style>
