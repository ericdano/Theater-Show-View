<script lang="ts">
  import { onMount } from 'svelte';
  import { app, applyZoom, cameraName, followKeys, isFollower, menuState, pushToTalk, runCommand, start, stepScript, talkKey, zoom } from '$lib/store.svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { listen } from '@tauri-apps/api/event';
  import Sidebar from '$lib/Sidebar.svelte';
  import DeviceView from '$lib/DeviceView.svelte';
  import NotesPanel from '$lib/NotesPanel.svelte';
  import StageView from '$lib/StageView.svelte';
  import { board } from '$lib/stage.svelte';
  import NoteEditor from '$lib/NoteEditor.svelte';
  import CsvImport from '$lib/CsvImport.svelte';
  import Settings from '$lib/Settings.svelte';
  import ConnectPanel from '$lib/ConnectPanel.svelte';
  import Splitter from '$lib/Splitter.svelte';
  import UpdateBanner from '$lib/UpdateBanner.svelte';
  import CallLight from '$lib/CallLight.svelte';
  import CameraView from '$lib/CameraView.svelte';
  import StageTalk from '$lib/StageTalk.svelte';
  import Kiosk from '$lib/Kiosk.svelte';
  import ScriptView from '$lib/ScriptView.svelte';
  import ScriptReview from '$lib/ScriptReview.svelte';
  import { listenForUpdates } from '$lib/updates.svelte';
  import { DEFAULT_LAYOUT, DEFAULT_WIDE_FRACTION, layout, saveLayout } from '$lib/layout.svelte';

  // Outside the app (a browser at the server's address), this is a TV screen.
  const kiosk = !('__TAURI_INTERNALS__' in window);

  let failed = $state('');
  // Narrow screens (phones): notes go below the cues whatever the saved dock.
  let narrow = $state(false);

  $effect(() => {
    // Remember the arrangement whenever it changes.
    void [layout.sidebarCollapsed, layout.sidebarWidth, layout.notesVisible, layout.notesDock, layout.notesFraction, layout.notesInnerSplit, layout.collapsedGroups.length];
    saveLayout();
  });

  onMount(() => {
    if (kiosk) return;
    start().catch((e) => (failed = String(e)));
    listenForUpdates().catch(() => {});
    const mq = window.matchMedia('(max-width: 700px)');
    narrow = mq.matches;
    // On a phone the device list opens over the page: start with it closed.
    if (narrow) layout.sidebarCollapsed = true;
    mq.addEventListener('change', (e) => (narrow = e.matches));
    if (zoom.scale !== 1) void applyZoom();
    // The menu bar (Mac, Windows) runs the same commands as the shortcuts below.
    const unlisten = listen<string>('menu', (e) => runCommand(e.payload));
    const key = (e: KeyboardEvent) => {
      const k = e.key.toLowerCase();
      if ((e.metaKey || e.ctrlKey) && !e.altKey) {
        // The same shortcuts as the menu bar, for iPads with a keyboard too.
        const cmd = e.shiftKey
          ? { n: 'view_notes', s: 'save_show_as', p: 'view_script', f: 'view_stage', l: 'follow_script', '+': 'zoom_in' }[k]
          : { b: 'view_sidebar', s: 'save_show', o: 'open_show', n: 'new_show', i: 'import_script', ',': 'settings', '=': 'zoom_in', '+': 'zoom_in', '-': 'zoom_out', '0': 'zoom_reset' }[k];
        if (cmd) {
          runCommand(cmd);
          e.preventDefault();
          return;
        }
      }
      // Hold the talk key to talk (not while typing).
      if (e.key === talkKey.key && app.talk.state === 'connected' && !e.metaKey && !e.ctrlKey && !busyTyping(e)) {
        if (!e.repeat) pushToTalk(true);
        e.preventDefault();
        return;
      }
      if (isFollower() && !e.metaKey && !e.ctrlKey && !e.altKey && (e.key === followKeys.next || e.key === followKeys.back) && !busyTyping(e)) {
        void stepScript(e.key === followKeys.next ? 1 : -1);
        e.preventDefault();
        return;
      }
      if (e.key === 'Escape' && app.stageMode) {
        // In Arrange mode, Esc finishes arranging first.
        if (board.arranging) board.arranging = false;
        else app.stageMode = false;
      }
    };
    const keyUp = (e: KeyboardEvent) => {
      if (e.key === talkKey.key) pushToTalk(false);
    };
    // Never left talking: switching away from the window lets go.
    const letGo = () => pushToTalk(false);
    window.addEventListener('keydown', key);
    window.addEventListener('keyup', keyUp);
    window.addEventListener('blur', letGo);
    return () => {
      window.removeEventListener('keydown', key);
      window.removeEventListener('keyup', keyUp);
      window.removeEventListener('blur', letGo);
      void unlisten.then((f) => f());
    };
  });

  /** Keys meant for a text field, a dialog or arranging Stage view, not for following the script. */
  function busyTyping(e: KeyboardEvent) {
    const t = e.target instanceof Element ? e.target : null;
    if (t?.closest('input, textarea, select, [contenteditable="true"], [role="dialog"]')) return true;
    return !!(app.editing || app.settingsOpen || app.scriptReview || app.csvImportOpen || board.arranging);
  }

  // Tell the menu bar what can be done now (greyed out otherwise).
  $effect(() => {
    if (kiosk || !app.status || app.status.clientOnly) return;
    void invoke('menu_state', { state: menuState() }).catch(() => {});
  });

  const device = $derived(app.selectedId && !app.panel ? app.devices[app.selectedId] : undefined);
  const panelCamera = $derived(app.panel?.kind === 'camera' ? app.cameras.find((c) => c.id === (app.panel as { id: string }).id) : undefined);

  // Phone: picking a device from the open list closes it.
  let lastSelected: string | null = null;
  $effect(() => {
    const id = app.scriptOpen ? '\u0000script' : app.panel ? `\u0000${app.panel.kind}${'id' in app.panel ? app.panel.id : ''}` : app.selectedId;
    if (narrow && id !== lastSelected && lastSelected !== null) layout.sidebarCollapsed = true;
    lastSelected = id;
  });
  const dock = $derived(narrow ? 'bottom' : layout.notesDock);
  const side = $derived(dock === 'left' || dock === 'right');
  const notesFirst = $derived(dock === 'left' || dock === 'top');
  // Music has no cues, so no notes.
  const showNotes = $derived(!!device && device.config.kind !== 'music' && layout.notesVisible);
</script>

{#snippet notes()}
  <div class="notes-pane" style="flex-basis:{layout.notesFraction * 100}%">
    <NotesPanel device={device!} {dock} />
  </div>
{/snippet}

{#snippet notesSplit()}
  <Splitter
    bind:value={layout.notesFraction}
    fraction
    vertical={side}
    invert={!notesFirst}
    min={0.15}
    maxFraction={0.8}
    reset={side ? DEFAULT_LAYOUT.notesFraction : DEFAULT_WIDE_FRACTION}
  />
{/snippet}

{#if kiosk}
  <Kiosk />
{:else if failed}
  <div class="fatal">Theater Show View could not start: {failed}</div>
{:else if app.stageMode}
  <StageView />
{:else}
  <main>
    {#if narrow}
      <!-- Phone: the slim device strip stays; the full list opens over the page. -->
      <Sidebar collapsed />
      {#if !layout.sidebarCollapsed}
        <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
        <div class="drawer-backdrop" onclick={() => (layout.sidebarCollapsed = true)}></div>
        <div class="drawer"><Sidebar /></div>
      {/if}
    {:else if layout.sidebarCollapsed}
      <Sidebar collapsed />
    {:else}
      <div class="side-pane" style="width:{layout.sidebarWidth}px"><Sidebar /></div>
      <Splitter bind:value={layout.sidebarWidth} min={180} maxFraction={0.4} reset={DEFAULT_LAYOUT.sidebarWidth} />
    {/if}
    <div class="work" class:column={!side}>
    {#if showNotes && notesFirst}{@render notes()}{@render notesSplit()}{/if}
    <section class="center">
      {#if app.status?.settings.mode === 'client' && (!app.status.settings.serverAddress || (!device && app.status.remote?.state !== 'live'))}
        <ConnectPanel />
      {:else if app.scriptOpen}
        <ScriptView />
      {:else if app.panel?.kind === 'talk'}
        <div class="bigpanel"><h2>Talk</h2><div class="bigbody"><StageTalk /></div></div>
      {:else if app.panel?.kind === 'camera'}
        <div class="bigpanel">
          {#if panelCamera}
            <h2>{cameraName(panelCamera)}</h2>
            <div class="bigbody cam"><CameraView cameraId={panelCamera.id} /></div>
          {:else}
            <div class="empty"><h2>Camera no longer available</h2></div>
          {/if}
        </div>
      {:else if device}
        <DeviceView {device} />
      {:else}
        <div class="empty">
          {#if app.status?.settings.mode === 'client'}
            <h2>No devices on the server yet</h2>
            <p class="dim">Devices added on the server (by someone with the edit passcode) appear here.</p>
          {:else}
            <h2>No device selected</h2>
            <p class="dim">Devices found on the network appear on the left. Add one to start.</p>
          {/if}
        </div>
      {/if}
    </section>
    {#if showNotes && !notesFirst}{@render notesSplit()}{@render notes()}{/if}
    </div>
  </main>
{/if}
{#if !failed && !kiosk}
  <UpdateBanner />
{/if}
{#if app.settingsOpen && app.status}
  <Settings />
{/if}
{#if app.csvImportOpen && !app.status?.clientOnly}
  <CsvImport />
{/if}
{#if app.scriptReview}
  <ScriptReview />
{/if}
{#if app.editing}
  {#key app.editing}<NoteEditor note={app.editing} />{/key}
{/if}
{#if !kiosk}
  <CallLight />
{/if}
{#if app.error}
  <button class="toast" onclick={() => (app.error = '')}>{app.error}</button>
{/if}

<style>
  main { display: flex; height: 100%; }
  .side-pane { flex: none; display: flex; min-width: 0; }
  .side-pane > :global(nav) { flex: 1; }
  .drawer-backdrop { position: fixed; inset: 0; background: rgba(0, 0, 0, 0.5); z-index: 15; }
  .drawer {
    position: fixed; z-index: 16; top: 0; bottom: 0; left: 0; width: min(320px, 86vw); display: flex;
    padding-top: env(safe-area-inset-top); padding-left: env(safe-area-inset-left); background: var(--bg2);
    box-shadow: 4px 0 24px rgba(0, 0, 0, 0.5);
  }
  .drawer > :global(nav) { flex: 1; }
  .work { flex: 1; min-width: 0; display: flex; }
  .work.column { flex-direction: column; }
  /* Sized as a share of the window, so it scales when the window is resized. */
  .notes-pane { flex-grow: 0; flex-shrink: 0; display: flex; min-width: 0; min-height: 0; overflow: hidden; }
  .center { flex: 1; min-width: 0; min-height: 0; overflow: hidden; display: flex; flex-direction: column; }
  .empty { margin: auto; text-align: center; }
  .bigpanel { flex: 1; min-height: 0; display: flex; flex-direction: column; padding: 12px 16px; gap: 10px; }
  .bigpanel h2 { margin: 0; font-size: 18px; }
  .bigbody { flex: 1; min-height: 0; font-size: 1.25em; }
  .bigbody.cam { display: flex; align-items: center; justify-content: center; background: #000; border-radius: 8px; overflow: hidden; }
  .fatal { padding: 40px; color: var(--bad); }
  .toast {
    position: fixed; bottom: 16px; left: 50%; transform: translateX(-50%);
    background: #5a2420; border-color: var(--bad); max-width: 80vw;
  }
</style>
