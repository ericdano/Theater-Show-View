<script lang="ts">
  import { addDevice, app, canEdit, displayName, rescan, select } from './store.svelte';
  import type { DeviceKind } from './types';
  import { layout } from './layout.svelte';

  let { collapsed = false }: { collapsed?: boolean } = $props();

  let adding = $state(false);
  let kind = $state<DeviceKind>('qlab');
  let host = $state('');
  let port = $state<number | undefined>();

  const devices = $derived(
    Object.values(app.devices).sort((a, b) => displayName(a).localeCompare(displayName(b))),
  );
  // Discovered devices not added yet.
  const fresh = $derived(
    app.found.filter(
      (f) => !Object.values(app.devices).some((d) => d.config.kind === f.kind && d.config.host === f.host),
    ),
  );

  function statusText(s: (typeof devices)[number]['status']) {
    if (s.state === 'live') return 'Connected';
    if (s.state === 'off') return 'Disconnected';
    if (s.state === 'connecting') return s.attempt ? `Connecting (try ${s.attempt + 1})` : 'Connecting';
    return `Retrying in ${Math.ceil(s.retryInMs / 1000)}s`;
  }

  async function submit(e: Event) {
    e.preventDefault();
    await addDevice(kind, host, port);
    if (!app.error) {
      adding = false;
      host = '';
      port = undefined;
    }
  }
</script>

{#if collapsed}
<nav class="rail" aria-label="Devices">
  <button class="icon" title="Show the device list (⌘B)" onclick={() => (layout.sidebarCollapsed = false)}>»</button>
  {#if app.status?.settings.mode === 'client'}
    {@const r = app.status.remote}
    <span class="dot {r?.state === 'live' ? 'live' : r?.state === 'connecting' ? 'connecting' : 'waiting'} srv"
      title={r?.state === 'live' ? `Server: ${r.server || r.address}` : 'Not connected to the server'}></span>
  {/if}
  <div class="rail-list">
    {#each devices as d (d.config.id)}
      <button class="rail-dev" class:on={app.selectedId === d.config.id} title="{displayName(d)} · {statusText(d.status)}" onclick={() => select(d.config.id)}>
        <span class="dot {d.status.state}"></span>
        <span class="abbr">{displayName(d).slice(0, 2)}</span>
      </button>
    {/each}
  </div>
  <button class="icon" title="Settings" onclick={() => (app.settingsOpen = true)}>⚙</button>
</nav>
{:else}
<nav>
  <header>
    <strong>Cue View</strong>
    <span>
      <button class="icon" title="Collapse the device list (⌘B)" onclick={() => (layout.sidebarCollapsed = true)}>«</button>
      {#if canEdit()}<button class="icon" title="Add a device by address" onclick={() => (adding = !adding)}>＋</button>{/if}
      <button class="icon" title="Settings" onclick={() => (app.settingsOpen = true)}>⚙</button>
    </span>
  </header>

  {#if app.status?.settings.mode === 'client'}
    {@const r = app.status.remote}
    <button class="server {r?.state ?? 'waiting'}" onclick={() => (app.settingsOpen = true)}>
      {#if !r}
        Not connected: set the server address
      {:else if r.state === 'live'}
        <span class="dot live"></span> {r.server || r.address} · {r.role === 'edit' ? 'can edit' : 'view only'}
      {:else if r.state === 'rejected'}
        <span class="dot waiting"></span> Server refused: {r.detail}
      {:else}
        <span class="dot connecting"></span> {r.state === 'waiting' ? `Can't reach ${r.address}, retrying` : `Connecting to ${r.address}…`}
      {/if}
    </button>
  {:else if app.status?.share?.running}
    <button class="server live" onclick={() => (app.settingsOpen = true)}>
      Sharing · {app.status.share.clients} app{app.status.share.clients === 1 ? '' : 's'} connected
    </button>
  {:else if app.status?.share?.error}
    <button class="server rejected" onclick={() => (app.settingsOpen = true)}>Sharing failed: {app.status.share.error}</button>
  {/if}

  {#if adding}
    <form onsubmit={submit}>
      <select bind:value={kind}>
        <option value="qlab">QLab</option>
        <option value="eos">ETC Eos</option>
      </select>
      <input placeholder="IP address or hostname" bind:value={host} required />
      <input type="number" placeholder={kind === 'qlab' ? '53000' : '3037'} bind:value={port} />
      <div class="row">
        <button type="button" onclick={() => (adding = false)}>Cancel</button>
        <button class="primary" type="submit">Add</button>
      </div>
    </form>
  {/if}

  <ul>
    {#each devices as d (d.config.id)}
      <li>
        <button class="device" class:on={app.selectedId === d.config.id} onclick={() => select(d.config.id)}>
          <span class="dot {d.status.state}"></span>
          <span class="text">
            <span class="name">{displayName(d)}</span>
            <span class="sub">
              {d.config.kind === 'qlab' ? 'QLab' : 'Eos'} · {d.config.host} · {statusText(d.status)}
            </span>
            {#if d.status.state !== 'live' && d.status.detail}
              <span class="sub err">{d.status.detail}</span>
            {/if}
          </span>
        </button>
      </li>
    {:else}
      <li class="dim hint">No devices yet.</li>
    {/each}
  </ul>

  {#if canEdit()}
  <h4>
    On the network
    <button class="icon" title="Search again" onclick={rescan} disabled={app.scanning}>
      {app.scanning ? 'Searching…' : '↻'}
    </button>
  </h4>
  <ul>
    {#each fresh as f (f.kind + f.host)}
      <li class="found">
        <span class="text">
          <span class="name">{f.name}</span>
          <span class="sub">{f.kind === 'qlab' ? 'QLab' : 'Eos'} · {f.host}{f.via === 'bonjour' ? ' · Bonjour' : ''}</span>
        </span>
        <button onclick={() => addDevice(f.kind, f.host, f.port)}>Add</button>
      </li>
    {:else}
      <li class="dim hint">{app.scanning ? 'Searching…' : 'Nothing new found.'}</li>
    {/each}
  </ul>
  {/if}
</nav>
{/if}

<style>
  nav { background: var(--bg2); overflow-y: auto; padding-bottom: 20px; min-width: 0; }
  .rail { width: 46px; flex: none; border-right: 1px solid var(--line); display: flex; flex-direction: column; align-items: center; gap: 6px; padding: 8px 0; }
  .rail-list { flex: 1; display: flex; flex-direction: column; gap: 4px; overflow-y: auto; width: 100%; align-items: center; }
  .rail-dev { display: flex; flex-direction: column; align-items: center; gap: 2px; width: 38px; padding: 5px 0; background: none; border: none; border-radius: 8px; }
  .rail-dev.on { background: #2e3440; }
  .abbr { font-size: 10px; color: var(--dim); max-width: 34px; overflow: hidden; }
  .srv { margin: 2px 0 4px; }
  header { display: flex; justify-content: space-between; align-items: center; padding: 12px 12px 8px; }
  h4 { display: flex; justify-content: space-between; align-items: center; margin: 18px 12px 4px; color: var(--dim); font-weight: 500; font-size: 12px; text-transform: uppercase; letter-spacing: 0.05em; }
  ul { list-style: none; margin: 0; padding: 0 6px; }
  form { display: grid; gap: 6px; padding: 0 12px 12px; }
  .row { display: flex; justify-content: flex-end; gap: 6px; }
  .device { display: flex; gap: 10px; align-items: baseline; width: 100%; text-align: left; background: none; border: none; padding: 8px; border-radius: 8px; }
  .device.on { background: #2e3440; }
  .text { display: flex; flex-direction: column; min-width: 0; flex: 1; }
  .name { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .sub { font-size: 12px; color: var(--dim); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .err { color: var(--bad); }
  .server { display: flex; gap: 8px; align-items: center; width: calc(100% - 16px); margin: 0 8px 8px; text-align: left; font-size: 13px; border-radius: 8px; }
  .server.live { background: #1f3a22; border-color: #2c5a31; }
  .server.rejected, .server.waiting { background: #4a2420; border-color: #6a3430; }
  .server.connecting { background: #3a2a14; border-color: #5a4424; }
  .found { display: flex; align-items: center; gap: 8px; padding: 6px 8px; }
  .hint { padding: 6px 8px; font-size: 13px; }
</style>
