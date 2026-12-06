<script lang="ts">
  import { app, saveSettings } from './store.svelte';
  import type { Settings } from './types';

  const status = $derived(app.status);
  // svelte-ignore state_referenced_locally
  let s = $state<Settings>(structuredClone($state.snapshot(app.status!.settings)));
  let networks = $state(s.networks.join(', '));
  let saving = $state(false);

  async function save(e: Event) {
    e.preventDefault();
    saving = true;
    s.networks = networks.split(/[,\s]+/).filter(Boolean);
    s.share.port = Number(s.share.port) || 0;
    const ok = await saveSettings($state.snapshot(s));
    saving = false;
    if (ok) app.settingsOpen = false;
  }

  const port = $derived(status?.share?.port ?? (s.share.port || 47100));
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div class="backdrop" onclick={(e) => e.target === e.currentTarget && (app.settingsOpen = false)}>
  <form onsubmit={save}>
    <h2>Settings</h2>

    {#if !status?.clientOnly}
    <fieldset>
      <legend>This app</legend>
      <label class="radio">
        <input type="radio" bind:group={s.mode} value="client" />
        <span><b>Connect to a Theater Show View server</b> (default)<br /><span class="dim">Shows the server's devices and notes. Devices are only contacted by the server.</span></span>
      </label>
      <label class="radio">
        <input type="radio" bind:group={s.mode} value="standalone" />
        <span><b>Connect to devices directly</b><br /><span class="dim">Talks to QLab and Eos itself. Can share them with other Theater Show View apps.</span></span>
      </label>
    </fieldset>
    {/if}

    {#if s.mode === 'client'}
      <fieldset>
        <legend>Server</legend>
        <label>Server address <input bind:value={s.serverAddress} placeholder="10.98.1.5 or 10.98.1.5:47100" required /></label>
        <label>Passcode <input bind:value={s.serverPasscode} placeholder="view or edit passcode" /></label>
        <label>This device's name <input bind:value={s.deviceName} placeholder="e.g. SL crew iPad" /></label>
        {#if status?.remote}
          <p class="state {status.remote.state}">
            {#if status.remote.state === 'live'}
              Connected to {status.remote.server || status.remote.address} ({status.remote.role === 'edit' ? 'can edit' : 'view only'})
            {:else if status.remote.state === 'rejected'}
              Refused: {status.remote.detail}
            {:else if status.remote.state === 'waiting'}
              Can't reach {status.remote.address}: {status.remote.detail}. Retrying.
            {:else}
              Connecting to {status.remote.address}…
            {/if}
          </p>
        {/if}
      </fieldset>
    {:else}
      <fieldset>
        <legend>Share with other Theater Show View apps</legend>
        <label class="check"><input type="checkbox" bind:checked={s.share.enabled} /> Act as a Theater Show View server</label>
        {#if s.share.enabled}
          <div class="grid">
            <label>Server name <input bind:value={s.share.name} placeholder="e.g. FOH Mac mini" /></label>
            <label>Port <input type="number" bind:value={s.share.port} placeholder="47100" /></label>
            <label>
              Accept apps on
              <select bind:value={s.share.listen}>
                <option value="">All networks</option>
                {#each status?.addresses ?? [] as a (a.address)}
                  <option value={a.address}>{a.address} ({a.interface})</option>
                {/each}
              </select>
            </label>
            <span></span>
            <label>View passcode <input bind:value={s.share.viewPasscode} placeholder="none: anyone may watch" /></label>
            <label>Edit passcode <input bind:value={s.share.editPasscode} placeholder="none: anyone may edit" /></label>
          </div>
          {#if status?.share?.error}
            <p class="state rejected">{status.share.error}</p>
          {:else if status?.share?.running}
            <p class="state live">
              Sharing. {status.share.clients} app{status.share.clients === 1 ? '' : 's'} connected. Apps connect to
              {#each (status.addresses ?? []).filter((a) => !s.share.listen || a.address === s.share.listen) as a, i (a.address)}{i ? ' or ' : ' '}<b>{a.address}{port !== 47100 ? `:${port}` : ''}</b>{/each}.
            </p>
          {/if}
          {#if !s.share.editPasscode}
            <p class="warn">Without an edit passcode, every app that connects can change notes and devices.</p>
          {/if}
        {/if}
      </fieldset>

      <fieldset>
        <legend>Discovery</legend>
        <label>
          Only look for devices in these networks
          <input bind:value={networks} placeholder="all networks, or e.g. 10.98.1.0/24" />
        </label>
        <p class="dim small">Bonjour and the network sweep stay inside these networks. Devices added by address are not affected.</p>
      </fieldset>
    {/if}

    <div class="row">
      <span class="grow"></span>
      <button type="button" onclick={() => (app.settingsOpen = false)}>Cancel</button>
      <button class="primary" type="submit" disabled={saving}>{saving ? 'Applying…' : 'Save'}</button>
    </div>
  </form>
</div>

<style>
  .backdrop { position: fixed; inset: 0; background: rgba(0, 0, 0, 0.6); display: grid; place-items: center; z-index: 20; }
  form { background: var(--bg2); border: 1px solid #3a3a3e; border-radius: 12px; padding: 18px 20px; width: min(640px, 96vw); max-height: 92vh; overflow-y: auto; display: grid; gap: 14px; }
  h2 { margin: 0; font-weight: 500; }
  fieldset { border: 1px solid #3a3a3e; border-radius: 10px; padding: 10px 14px 14px; display: grid; gap: 10px; }
  legend { color: var(--dim); font-size: 13px; padding: 0 6px; }
  label { display: grid; gap: 4px; }
  .radio, .check { display: flex; gap: 10px; align-items: flex-start; color: var(--text); font-size: 15px; }
  .grid { display: grid; grid-template-columns: 1fr 1fr; gap: 10px; }
  .state { margin: 0; padding: 8px 10px; border-radius: 8px; font-size: 14px; }
  .state.live { background: #1f3a22; color: #bfe6b8; }
  .state.rejected, .state.waiting { background: #4a2420; color: #ffd0cb; }
  .state.connecting { background: #3a2a14; color: #f3d9a4; }
  .warn { margin: 0; color: var(--warn); font-size: 13px; }
  .small { font-size: 13px; margin: 0; }
  .row { display: flex; gap: 8px; }
  .grow { flex: 1; }
</style>
