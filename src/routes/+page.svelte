<script lang="ts">
  import { onMount } from 'svelte';
  import { app, start } from '$lib/store.svelte';
  import Sidebar from '$lib/Sidebar.svelte';
  import DeviceView from '$lib/DeviceView.svelte';
  import NotesPanel from '$lib/NotesPanel.svelte';
  import StageView from '$lib/StageView.svelte';
  import NoteEditor from '$lib/NoteEditor.svelte';
  import Settings from '$lib/Settings.svelte';
  import ConnectPanel from '$lib/ConnectPanel.svelte';

  let sidebar = $state(true);
  let notesOpen = $state(true);
  let failed = $state('');

  onMount(() => {
    start().catch((e) => (failed = String(e)));
    const key = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key === 'b') { sidebar = !sidebar; e.preventDefault(); }
      if (e.key === 'Escape' && app.stageMode) app.stageMode = false;
    };
    window.addEventListener('keydown', key);
    return () => window.removeEventListener('keydown', key);
  });

  const device = $derived(app.selectedId ? app.devices[app.selectedId] : undefined);
</script>

{#if failed}
  <div class="fatal">Cue View could not start: {failed}</div>
{:else if app.stageMode && device}
  <StageView {device} />
{:else}
  <main class:no-sidebar={!sidebar} class:no-notes={!notesOpen || !device}>
    {#if sidebar}<Sidebar />{/if}
    <section class="center">
      {#if app.status?.settings.mode === 'client' && (!app.status.settings.serverAddress || (!device && app.status.remote?.state !== 'live'))}
        <ConnectPanel />
      {:else if device}
        <DeviceView {device} bind:sidebar bind:notesOpen />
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
    {#if device && notesOpen}<NotesPanel {device} />{/if}
  </main>
{/if}
{#if app.settingsOpen && app.status}
  <Settings />
{/if}
{#if app.editing}
  {#key app.editing}<NoteEditor note={app.editing} />{/key}
{/if}
{#if app.error}
  <button class="toast" onclick={() => (app.error = '')}>{app.error}</button>
{/if}

<style>
  main {
    display: grid; height: 100vh;
    grid-template-columns: 260px minmax(0, 1fr) 340px;
  }
  main.no-sidebar { grid-template-columns: minmax(0, 1fr) 340px; }
  main.no-notes { grid-template-columns: 260px minmax(0, 1fr); }
  main.no-sidebar.no-notes { grid-template-columns: minmax(0, 1fr); }
  .center { min-width: 0; overflow: hidden; display: flex; flex-direction: column; }
  .empty { margin: auto; text-align: center; }
  .fatal { padding: 40px; color: var(--bad); }
  .toast {
    position: fixed; bottom: 16px; left: 50%; transform: translateX(-50%);
    background: #5a2420; border-color: var(--bad); max-width: 80vw;
  }
  @media (max-width: 900px) {
    main, main.no-notes { grid-template-columns: 220px minmax(0, 1fr); }
    main.no-sidebar, main.no-sidebar.no-notes { grid-template-columns: minmax(0, 1fr); }
    main > :global(.notes) { display: none; }
  }
</style>
