<script lang="ts">
  import { addDevice, app, displayName, rescan, select } from './store.svelte';
  import type { DeviceKind } from './types';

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

<nav>
  <header>
    <strong>Cue View</strong>
    <button class="icon" title="Add a device by address" onclick={() => (adding = !adding)}>＋</button>
  </header>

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
</nav>

<style>
  nav { background: var(--bg2); border-right: 1px solid var(--line); overflow-y: auto; padding-bottom: 20px; }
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
  .found { display: flex; align-items: center; gap: 8px; padding: 6px 8px; }
  .hint { padding: 6px 8px; font-size: 13px; }
</style>
