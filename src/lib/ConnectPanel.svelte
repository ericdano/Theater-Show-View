<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  import { onMount } from 'svelte';
  import { app, saveSettings, startDemo } from './store.svelte';

  interface FoundServer { name: string; host: string; port: number; address: string; version: string }

  const settings = $derived(app.status!.settings);
  const remote = $derived(app.status!.remote);
  // svelte-ignore state_referenced_locally
  let address = $state(settings.serverAddress);
  // svelte-ignore state_referenced_locally
  let passcode = $state(settings.serverPasscode);
  // svelte-ignore state_referenced_locally
  let name = $state(settings.deviceName);
  let busy = $state(false);
  let found = $state<FoundServer[]>([]);
  let looking = $state(false);
  let passcodeBox: HTMLInputElement | undefined = $state();

  /** Servers on this network: Bonjour, and the usual port on every nearby address. */
  async function look() {
    looking = true;
    try {
      found = await invoke<FoundServer[]>('find_servers');
    } catch {
      found = [];
    }
    looking = false;
  }
  onMount(look);

  function pick(s: FoundServer) {
    address = s.address;
    passcodeBox?.focus();
  }

  async function connect(e: Event) {
    e.preventDefault();
    busy = true;
    await saveSettings({ ...$state.snapshot(settings), mode: 'client', serverAddress: address.trim(), serverPasscode: passcode, deviceName: name });
    busy = false;
  }

  async function standalone() {
    busy = true;
    await saveSettings({ ...$state.snapshot(settings), mode: 'standalone' });
    busy = false;
  }
</script>

<div class="panel">
  <form onsubmit={connect}>
    <h2>Connect to a Theater Show View server</h2>
    <p class="dim">
      The server talks to QLab and the consoles; this device shows its cues and Deck Crew notes.
      Ask your stage manager or programmer for the server's address and passcode.
    </p>

    {#if remote && settings.serverAddress}
      <p class="state {remote.state}">
        {#if remote.state === 'rejected'}
          {remote.address} refused the connection: {remote.detail}.
        {:else if remote.state === 'waiting'}
          Can't reach {remote.address} ({remote.detail}). Still trying…
        {:else if remote.state === 'connecting'}
          Connecting to {remote.address}…
        {:else}
          Connected. Waiting for the server's devices…
        {/if}
      </p>
    {/if}

    <div class="found">
      <div class="head">
        <span>Servers on this network</span>
        <button type="button" class="link" onclick={look} disabled={looking}>{looking ? 'Looking…' : 'Look again'}</button>
      </div>
      {#each found as s (s.address)}
        <button type="button" class="server" class:on={address.trim() === s.address} onclick={() => pick(s)}>
          <b>{s.name}</b><span class="dim">{s.address}{s.version ? ` · ${s.version}` : ''}</span>
        </button>
      {:else}
        <p class="dim">{looking ? 'Looking for servers…' : 'None found. Type the address the server shows in Settings ▸ Share.'}</p>
      {/each}
    </div>

    <label>Server address <input bind:value={address} placeholder="e.g. 10.98.1.5" required autocapitalize="off" autocorrect="off" /></label>
    <label>Passcode <input bind:this={passcodeBox} bind:value={passcode} placeholder="if the server has one" autocapitalize="off" autocorrect="off" /></label>
    <label>Name for this device <input bind:value={name} placeholder="e.g. SL crew iPad" /></label>
    <button class="primary" type="submit" disabled={busy || !address.trim()}>Connect</button>

    <div class="demo">
      <span><b>No server here?</b> See how it works with a demo show: a simulated QLab and lighting console running cues, with Deck Crew notes.</span>
      <button type="button" onclick={async () => { busy = true; await startDemo(); busy = false; }} disabled={busy}>Try the demo</button>
    </div>

    {#if !app.status?.clientOnly}
    <hr />
    <button type="button" class="link" onclick={standalone} disabled={busy}>
      Use this device on its own instead: connect to QLab and Eos directly
    </button>
    {/if}
  </form>
</div>

<style>
  .panel { margin: auto; padding: 24px; width: min(480px, 100%); }
  form { display: grid; gap: 12px; }
  h2 { margin: 0; font-weight: 500; }
  p { margin: 0; }
  label { display: grid; gap: 4px; }
  .state { padding: 8px 10px; border-radius: 8px; font-size: 14px; }
  .state.rejected, .state.waiting { background: #4a2420; color: #ffd0cb; }
  .state.connecting, .state.live { background: #3a2a14; color: #f3d9a4; }
  .demo { display: flex; gap: 12px; align-items: center; padding: 10px 12px; border-radius: 10px; background: #1e2f45; border: 1px solid #2f4a6a; font-size: 14px; }
  .demo button { flex: none; }
  .found { display: grid; gap: 6px; }
  .found .head { display: flex; justify-content: space-between; align-items: baseline; font-size: 14px; }
  .found p { font-size: 14px; }
  .server { display: flex; justify-content: space-between; align-items: baseline; gap: 12px; text-align: left; padding: 10px 12px; }
  .server.on { border-color: var(--accent); }
  .server span { font-size: 13px; }
  hr { border: none; border-top: 1px solid #3a3a3e; width: 100%; margin: 6px 0; }
  .link { background: none; border: none; color: var(--dim); text-decoration: underline; padding: 0; text-align: left; }
  .link:hover { color: var(--text); background: none; }
</style>
