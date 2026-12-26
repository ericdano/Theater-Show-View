<script lang="ts">
  import {
    app, canEdit, confirmRemoveDevice, kindLabel, currentScope, deviceGroups, displayName, editDevice, networkHint, reconnectDevice, scopesOf,
    setDeviceEnabled, setField, updateDevice,
  } from './store.svelte';
  import CueTable from './CueTable.svelte';
  import TmixView from './TmixView.svelte';
  import NowPlaying from './NowPlaying.svelte';
  import type { Device } from './types';

  import { layout } from './layout.svelte';

  let { device }: { device: Device } = $props();

  let name = $state('');
  let group = $state('');
  let host = $state('');
  let port = $state(0);
  let passcode = $state('');

  const id = $derived(device.config.id);
  const music = $derived(device.config.kind === 'music');
  const settings = $derived(app.editingDeviceId === id);
  const hint = $derived(device.status.state !== 'live' ? networkHint(device.status.detail) : '');

  // Fill the form whenever it opens (from here or from the device list).
  $effect(() => {
    if (!settings) return;
    const c = device.config;
    name = c.name;
    group = c.group ?? '';
    host = c.host;
    port = c.port;
    passcode = c.fields.passcode ?? '';
  });
  const scopes = $derived(scopesOf(device));
  const scope = $derived(currentScope(device));
  const view = $derived(app.view[id] ?? {});
  const list = $derived(scope?.lists.find((l) => l.id === view.list) ?? scope?.lists[0]);
  const qlabWs = $derived(
    device.structure?.kind === 'qlab' ? device.structure.workspaces.find((w) => w.id === scope?.id) : undefined,
  );

  async function save(e: Event) {
    e.preventDefault();
    app.error = '';
    await updateDevice({ ...device.config, name, group: group.trim(), host: host.trim(), port: Number(port) || device.config.port });
    if (app.error) return; // e.g. an incomplete address: keep the form open
    if (device.config.kind === 'qlab' && passcode !== (device.config.fields.passcode ?? '')) {
      await setField(id, 'passcode', passcode);
    }
    app.editingDeviceId = null;
  }

  function pick(key: 'workspace' | 'list', value: string) {
    app.view[id] = { ...view, [key]: value, ...(key === 'workspace' ? { list: undefined } : {}) };
  }

  async function sendPasscode(e: Event) {
    e.preventDefault();
    await setField(id, 'passcode', passcode);
  }
</script>

<header>
  <button class="icon" title="Collapse or expand the device list (⌘B)" onclick={() => (layout.sidebarCollapsed = !layout.sidebarCollapsed)}>☰</button>
  <div class="title">
    <h1>{displayName(device)}</h1>
    <span class="dim">
      {#if qlabWs?.access === 'view'}<span class="ro" title="Theater Show View only reads from QLab, so view access is all it needs. Changes are checked several times a second.">read-only</span>{/if}
      {kindLabel(device.config.kind)}
      {device.structure?.version ? ` ${device.structure.version}` : ''} · {app.status?.demo ? 'simulated' : music ? 'on the show computer' : `${device.config.host}:${device.config.port}`}
    </span>
  </div>
  <span class="dot {device.status.state}" title={device.status.detail}></span>
  {#if canEdit() && !app.status?.demo}
    {#if device.config.enabled}
      <button onclick={() => setDeviceEnabled(device, false)} title={music ? 'Stop reading the music player (Music stays in the list)' : 'Close the connection to this device (it stays in the list)'}>{music ? 'Turn off' : 'Disconnect'}</button>
    {:else}
      <button class="primary" onclick={() => setDeviceEnabled(device, true)}>{music ? 'Turn on' : 'Connect'}</button>
    {/if}
  {/if}
  <button onclick={() => (app.stageMode = true)} title="Full-screen view for the deck crew: every device, arranged as crew like">Stage view</button>
  {#if !music}<button class:on={layout.notesVisible} title="Show or hide Deck Crew notes (⇧⌘N)" onclick={() => (layout.notesVisible = !layout.notesVisible)}>Notes</button>{/if}
  {#if canEdit() && !app.status?.demo}<button class="icon" title="Device settings" onclick={() => editDevice(id)}>⚙</button>{/if}
</header>

{#if settings}
  <form class="settings" onsubmit={save}>
    <label>Name <input bind:value={name} placeholder={device.defaultName} /></label>
    <label>Group <input bind:value={group} placeholder="none, e.g. Main Stage" list="device-groups-edit" /></label>
    <datalist id="device-groups-edit">
      {#each deviceGroups() as g (g)}<option value={g}></option>{/each}
    </datalist>
    {#if !music}
      <label>Address <input bind:value={host} /></label>
      <label>Port <input type="number" bind:value={port} /></label>
    {/if}
    {#if device.config.kind === 'qlab'}
      <label>QLab passcode (optional) <input bind:value={passcode} placeholder="not needed for view access" /></label>
    {/if}
    <div class="row">
      <button type="button" class="danger" onclick={() => confirmRemoveDevice(device)}>Remove</button>
      <button type="button" onclick={() => reconnectDevice(id)}>Reconnect now</button>
      <span class="grow"></span>
      <button type="button" onclick={() => (app.editingDeviceId = null)}>Cancel</button>
      <button class="primary" type="submit">Save</button>
    </div>
  </form>
{/if}

{#if device.status.state === 'off'}
  <div class="banner off">
    {music ? 'Turned off. Theater Show View is not reading the music player' : `Disconnected. Theater Show View is not talking to this device${device.structure ? '; showing the last known cues' : ''}`}.
    {#if canEdit()}<button class="primary" onclick={() => setDeviceEnabled(device, true)}>Connect</button>{/if}
  </div>
{:else if device.status.state !== 'live'}
  <div class="banner">
    {device.status.state === 'connecting' ? 'Connecting…' : `Connection lost: ${device.status.detail}. Retrying in ${Math.ceil(device.status.retryInMs / 1000)}s.`}
    {#if canEdit()}<button onclick={() => reconnectDevice(id)}>Retry now</button>{/if}
  </div>
  {#if hint}<div class="banner hint">{hint}</div>{/if}
{/if}

{#if scopes.length > 1 && device.config.kind !== 'theatremix'}
  <div class="tabs pad">
    {#each scopes as s (s.id)}
      <button class:on={s.id === scope?.id} onclick={() => pick('workspace', s.id)}>{s.name}</button>
    {/each}
  </div>
{/if}


{#if canEdit() && qlabWs && (qlabWs.permission === 'badpass' || qlabWs.permission === 'denied')}
  <form class="banner" onsubmit={sendPasscode}>
    {qlabWs.permission === 'badpass' ? 'Wrong passcode for' : 'A passcode is needed for'} “{qlabWs.name}”.
    <input bind:value={passcode} placeholder="Passcode" />
    <button class="primary" type="submit">Connect</button>
  </form>
{/if}

{#if scope && scope.lists.length > 1 && device.config.kind !== 'theatremix'}
  <div class="tabs pad">
    {#each scope.lists as l (l.id)}
      <button class:on={l.id === list?.id} onclick={() => pick('list', l.id)}>{l.name || 'Untitled list'}</button>
    {/each}
  </div>
{/if}

{#if music}
  <NowPlaying {device} big />
  <p class="music-hint dim">
    What the music player on the show computer is playing{app.status?.settings.mode === 'client' ? ' (the computer this app is connected to)' : ''}: Apple Music on a Mac; on Windows, Apple Music, iTunes, Spotify or any player Windows shows as playing.
    Add it to Stage view or a TV screen with <b>Arrange ▸ ＋ Panel</b>. Theater Show View only reads it: it never plays, pauses or skips.
  </p>
{:else if device.config.kind === 'theatremix'}
  <TmixView {device} />
{:else if scope && list}
  <CueTable {device} {scope} {list} />
{:else if device.status.state === 'live'}
  <div class="empty dim">
    {#if device.config.kind === 'qlab' && device.structure?.kind === 'qlab' && device.structure.workspaces.length === 0}
      QLab is running but has no workspace open.
    {:else}
      Loading cues…
    {/if}
  </div>
{/if}

<style>
  .music-hint { padding: 0 40px; max-width: 760px; line-height: 1.5; font-size: 14px; }
  header { display: flex; align-items: center; gap: 10px; padding: 8px 12px; background: #111; border-bottom: 1px solid var(--line); }
  .title { flex: 1; min-width: 0; display: flex; align-items: baseline; gap: 12px; }
  h1 { font-size: 18px; font-weight: 500; margin: 0; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .title span { font-size: 13px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  /* Phone: the device's name matters; its version and address don't fit. */
  @media (max-width: 700px) { .title > span.dim { display: none; } }
  button.on { background: #343438; }
  .settings { display: flex; flex-wrap: wrap; gap: 10px; padding: 12px; background: var(--bg2); border-bottom: 1px solid var(--line); }
  .settings label { display: flex; flex-direction: column; gap: 3px; }
  .row { display: flex; gap: 8px; width: 100%; }
  .grow { flex: 1; }
  .banner { display: flex; align-items: center; gap: 10px; padding: 8px 12px; background: #3a2a14; color: #f3d9a4; }
  .banner.off { background: #26262a; color: var(--dim); }
  .banner.hint { background: #2a2410; font-size: 13px; }
  .ro { font-size: 11px; border: 1px solid #3a3a3e; border-radius: 4px; padding: 0 5px; margin-right: 6px; }
  .info { padding: 6px 12px; background: #1d2633; color: #b9cde6; font-size: 13px; }
  .pad { padding: 8px 12px 0; border-bottom: 1px solid #3a3a3e; }
  .empty { margin: auto; padding: 40px; }
</style>
