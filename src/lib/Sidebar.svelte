<script lang="ts">
  import {
    addDevice, app, canEdit, confirmRemoveDevice, deviceGroups, displayName, editDevice, foundKey, hiddenFound, hideFound,
    kindLabel, leaveDemo, managesShows, canSaveShow, networkHint, newShow, openShow, rescan, saveShow, saveShowAs, select,
  } from './store.svelte';
  import type { Device, DeviceKind, MusicLive } from './types';
  import { layout } from './layout.svelte';
  import ServerInfo from './ServerInfo.svelte';
  import CamerasList from './CamerasList.svelte';
  import AudioList from './AudioList.svelte';
  import TalkList from './TalkList.svelte';

  let { collapsed = false }: { collapsed?: boolean } = $props();

  let adding = $state(false);
  let kind = $state<DeviceKind>('qlab');
  let host = $state('');
  let port = $state<number | undefined>();
  let group = $state('');
  let showHidden = $state(false);
  let showMenu = $state(false);
  const mod = /Mac|iPhone|iPad/.test(navigator.userAgent) ? '⌘' : 'Ctrl+';

  /** Run a Show menu command (the menu closes first). */
  function pick(f: () => unknown) {
    showMenu = false;
    f();
  }

  const devices = $derived(
    Object.values(app.devices).sort((a, b) => displayName(a).localeCompare(displayName(b))),
  );
  /** Devices by group: named groups A–Z, then ungrouped ("") last. */
  const grouped = $derived.by(() => {
    const m = new Map<string, Device[]>();
    for (const g of deviceGroups()) m.set(g, []);
    m.set('', []);
    for (const d of devices) m.get(d.config.group?.trim() || '')!.push(d);
    return [...m.entries()].filter(([, ds]) => ds.length > 0);
  });
  const hasGroups = $derived(grouped.some(([g]) => g !== ''));
  /** Devices can be added, edited and scanned for (not in the demo show). */
  const manage = $derived(canEdit() && !app.status?.demo);

  /** A scan has run (or is running) since the app started. */
  let scanned = $state(false);
  $effect(() => {
    if (app.scanning || app.found.length) scanned = true;
  });

  // Discovered devices not added yet.
  const unadded = $derived(
    app.found.filter(
      (f) => !Object.values(app.devices).some((d) => d.config.kind === f.kind && d.config.host === f.host),
    ),
  );
  const fresh = $derived(unadded.filter((f) => !hiddenFound.includes(foundKey(f))));
  const hidden = $derived(unadded.filter((f) => hiddenFound.includes(foundKey(f))));

  function toggleGroup(g: string) {
    const i = layout.collapsedGroups.indexOf(g);
    if (i >= 0) layout.collapsedGroups.splice(i, 1);
    else layout.collapsedGroups.push(g);
  }

  function statusText(s: (typeof devices)[number]['status']) {
    if (s.state === 'live') return 'Connected';
    if (s.state === 'off') return 'Disconnected';
    if (s.state === 'connecting') return s.attempt ? `Connecting (try ${s.attempt + 1})` : 'Connecting';
    return `Retrying in ${Math.ceil(s.retryInMs / 1000)}s`;
  }

  /** A Music device's line: what's playing. */
  function musicText(d: Device) {
    const l = d.live as MusicLive | null;
    if (!l) return 'Waiting';
    if (l.state === 'playing' || l.state === 'paused') return `${l.state === 'paused' ? 'Paused: ' : ''}${l.title || 'Untitled'}`;
    return { closed: 'Music isn’t open', stopped: 'Nothing playing', denied: 'Not allowed: see Music', unavailable: 'Not available', error: 'Can’t read' }[l.state] ?? '';
  }

  async function submit(e: Event) {
    e.preventDefault();
    await addDevice(kind, kind === 'music' ? 'localhost' : host, kind === 'music' ? undefined : port, undefined, group);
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
  {:else if app.status?.share?.running}
    {@const port = app.status.share.port ?? 47100}
    <span class="dot live srv"
      title="Sharing at {(app.status.addresses ?? []).filter((a) => !app.status?.settings.share.listen || a.address === app.status.settings.share.listen).map((a) => a.address + (port !== 47100 ? `:${port}` : '')).join(', ') || 'this computer'}"></span>
  {/if}
  {#if !app.status?.demo}
    <button class="rail-dev" class:on={app.scriptOpen} title="Script" onclick={() => (app.scriptOpen = true)}>
      <span class="sicon" aria-hidden="true">¶</span><span class="abbr">Script</span>
    </button>
  {/if}
  <div class="rail-list">
 {#each grouped as [g, ds], gi (g)}
    {#if hasGroups && gi > 0}<hr title={g || 'Ungrouped'} />{/if}
    {#each ds as d (d.config.id)}
      <button class="rail-dev" class:on={app.selectedId === d.config.id && !app.scriptOpen} title="{displayName(d)} · {statusText(d.status)}" onclick={() => select(d.config.id)}>
        <span class="dot {d.status.state}"></span>
        <span class="abbr">{displayName(d).slice(0, 2)}</span>
      </button>
    {/each}
 {/each}
  </div>
  <button class="icon" title="Settings" onclick={() => (app.settingsOpen = true)}>⚙</button>
</nav>
{:else}
<nav>
  <header>
    <strong>Theater Show View</strong>
    <span>
      <button class="icon" title="Collapse the device list (⌘B)" onclick={() => (layout.sidebarCollapsed = true)}>«</button>
      {#if manage}<button class="icon" title="Add a device by address" onclick={() => (adding = !adding)}>＋</button>{/if}
      <button class="icon" title="Settings" onclick={() => (app.settingsOpen = true)}>⚙</button>
    </span>
  </header>

  {#if app.show && !app.status?.demo}
    {@const sh = app.show}
    <div class="show">
      <span class="show-name" title={sh.hasFile ? `Show file: ${sh.file}` : 'Not saved to a show file yet'}>
        <span class="show-label">Show</span>
        <span class="show-title">{sh.name}</span>
        {#if sh.modified}<span class="unsaved" title="Changes not saved to the show file">●</span>{/if}
      </span>
      {#if managesShows()}
        <button class="icon" title="Show file" aria-haspopup="menu" aria-expanded={showMenu} onclick={() => (showMenu = !showMenu)}>⋯</button>
      {:else if canSaveShow()}
        <button class="save" disabled={!sh.modified} title="Save the show to its file on the server" onclick={saveShow}>Save</button>
      {/if}
      {#if showMenu}
        <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
        <div class="menu-backdrop" onclick={() => (showMenu = false)}></div>
        <div class="menu" role="menu">
          <button role="menuitem" onclick={() => pick(newShow)}>New Show…</button>
          <button role="menuitem" onclick={() => pick(openShow)}>Open Show… <kbd>{mod}O</kbd></button>
          <hr />
          <button role="menuitem" onclick={() => pick(saveShow)}>Save Show <kbd>{mod}S</kbd></button>
          <button role="menuitem" onclick={() => pick(saveShowAs)}>Save Show As… <kbd>{mod}⇧S</kbd></button>
        </div>
      {/if}
    </div>
  {/if}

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
  {:else if app.status?.demo}
    <div class="server demo">
      <span><b>Demo show</b><br /><span class="sub">Simulated QLab and Eos. Changes aren't saved.</span></span>
      <button onclick={leaveDemo}>Leave</button>
    </div>
  {:else if app.status?.share?.running}
    <ServerInfo />
  {:else if app.status?.share?.error}
    <button class="server rejected" onclick={() => (app.settingsOpen = true)}>Sharing failed: {app.status.share.error}</button>
  {/if}

  {#if adding}
    <form onsubmit={submit}>
      <select bind:value={kind}>
        <option value="qlab">QLab</option>
        <option value="eos">ETC Eos</option>
        <option value="theatremix">TheatreMix</option>
        <option value="music">Music on the show computer</option>
      </select>
      {#if kind === 'music'}
        <p class="addhint">Shows what Apple Music is playing on {app.status?.settings.mode === 'client' ? 'the computer this app is connected to' : 'this computer'} (on Windows, any player). Read-only.</p>
      {:else}
        <input placeholder="IP address or hostname" bind:value={host} required />
        <input type="number" placeholder={`Port (${{ qlab: 53000, eos: 3037, theatremix: 32000 }[kind]})`} bind:value={port} />
      {/if}
      <input placeholder="Group (optional), e.g. Main Stage" bind:value={group} list="device-groups" />
      <div class="row">
        <button type="button" onclick={() => (adding = false)}>Cancel</button>
        <button class="primary" type="submit">Add</button>
      </div>
    </form>
  {/if}

  {#if !app.status?.demo}
    <button class="device scriptrow" class:on={app.scriptOpen} onclick={() => (app.scriptOpen = true)} title="The show's script, with its cues">
      <span class="sicon" aria-hidden="true">¶</span>
      <span class="text">
        <span class="name">Script</span>
        <span class="sub">{app.script ? `${app.script.title || 'Untitled'}${app.marks.length ? ` · ${app.marks.length} cue${app.marks.length === 1 ? '' : 's'}` : ''}` : 'None yet'}</span>
      </span>
    </button>
  {/if}

  <datalist id="device-groups">
    {#each deviceGroups() as g (g)}<option value={g}></option>{/each}
  </datalist>

  {#each grouped as [g, ds] (g)}
    {@const shut = layout.collapsedGroups.includes(g)}
    {#if hasGroups}
      <button class="group" onclick={() => toggleGroup(g)} aria-expanded={!shut}>
        <span class="caret">{shut ? '▸' : '▾'}</span>
        <span class="gname">{g || 'Ungrouped'}</span>
        <span class="gdots">
          {#each ds as d (d.config.id)}<span class="dot small {d.status.state}" title={displayName(d)}></span>{/each}
        </span>
      </button>
    {/if}
    {#if !shut}
      <ul>
        {#each ds as d (d.config.id)}
          {@const hint = d.status.state !== 'live' ? networkHint(d.status.detail) : ''}
          <li class="dev-row">
            <button class="device" class:on={app.selectedId === d.config.id && !app.scriptOpen} onclick={() => select(d.config.id)}>
              <span class="dot {d.status.state}"></span>
              <span class="text">
                <span class="name">{displayName(d)}</span>
                <span class="sub">
                  {kindLabel(d.config.kind)} · {app.status?.demo ? 'simulated' : d.config.kind === 'music' ? 'show computer' : d.config.host} · {d.config.kind === 'music' && d.status.state === 'live' ? musicText(d) : statusText(d.status)}
                </span>
                {#if d.status.state !== 'live' && d.status.detail}
                  <span class="sub err">{d.status.detail}</span>
                {/if}
                {#if hint}<span class="sub hintline">{hint}</span>{/if}
              </span>
            </button>
            {#if manage}
              <span class="actions">
                <button class="icon" title="Edit {displayName(d)}" aria-label="Edit {displayName(d)}" onclick={() => editDevice(d.config.id)}>✎</button>
                <button class="icon" title="Remove {displayName(d)}" aria-label="Remove {displayName(d)}" onclick={() => confirmRemoveDevice(d)}>✕</button>
              </span>
            {/if}
          </li>
        {/each}
      </ul>
    {/if}
  {:else}
    <ul><li class="dim hint">No devices yet.</li></ul>
  {/each}

  <CamerasList {manage} />
  <AudioList {manage} />
  <TalkList {manage} />

  {#if manage}
  <h4>On the network</h4>
  <button class="scan" onclick={rescan} disabled={app.scanning} title="Look for QLab, Eos and TheatreMix on the local network">
    {app.scanning ? 'Scanning…' : 'Scan for devices'}
  </button>
  <ul>
    {#each fresh as f (f.kind + f.host)}
      <li class="found">
        <span class="text">
          <span class="name">{f.name}</span>
          <span class="sub">{kindLabel(f.kind)} · {f.host}{f.via === 'bonjour' ? ' · Bonjour' : ''}</span>
        </span>
        <button onclick={() => addDevice(f.kind, f.host, f.port)}>Add</button>
        <button class="icon" title="Hide from this list" aria-label="Hide {f.name} at {f.host}" onclick={() => hideFound(foundKey(f))}>✕</button>
      </li>
    {:else}
      <li class="dim hint">{app.scanning ? 'Looking for devices, this takes a few seconds…' : scanned ? 'Nothing new found.' : 'Not scanned yet.'}</li>
    {/each}
  </ul>
  {#if hidden.length}
    <button class="linkish" onclick={() => (showHidden = !showHidden)}>{showHidden ? 'Hide' : 'Show'} {hidden.length} hidden</button>
    {#if showHidden}
      <ul>
        {#each hidden as f (f.kind + f.host)}
          <li class="found dim">
            <span class="text"><span class="name">{f.name}</span><span class="sub">{kindLabel(f.kind)} · {f.host}</span></span>
            <button onclick={() => hideFound(foundKey(f), false)}>Unhide</button>
          </li>
        {/each}
      </ul>
    {/if}
  {/if}
  {/if}
</nav>
{/if}

<style>
  .addhint { margin: 0; font-size: 12px; color: var(--dim); line-height: 1.4; }
  .show { position: relative; display: flex; align-items: center; gap: 6px; margin: 0 8px 8px; padding: 6px 6px 6px 10px; border: 1px solid var(--line); border-radius: 8px; }
  .show-name { flex: 1; min-width: 0; display: flex; align-items: baseline; gap: 6px; }
  .show-label { font-size: 11px; color: var(--dim); text-transform: uppercase; letter-spacing: 0.05em; }
  .show-title { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-weight: 600; }
  .unsaved { color: var(--warn); font-size: 10px; }
  .show .save { padding: 2px 10px; font-size: 13px; }
  .menu-backdrop { position: fixed; inset: 0; z-index: 20; }
  .menu {
    position: absolute; right: 0; top: calc(100% + 4px); z-index: 21; min-width: 210px; display: flex; flex-direction: column;
    background: var(--bg2); border: 1px solid var(--line); border-radius: 8px; padding: 4px; box-shadow: 0 8px 24px rgba(0, 0, 0, 0.5);
  }
  .menu button { display: flex; justify-content: space-between; gap: 16px; background: none; border: none; text-align: left; padding: 6px 10px; border-radius: 5px; }
  .menu button:hover { background: #2e3440; }
  .menu kbd { font-family: inherit; color: var(--dim); font-size: 12px; }
  .menu hr { border: none; border-top: 1px solid var(--line); margin: 4px 0; width: 100%; }
  .device.scriptrow { width: calc(100% - 12px); margin: 0 6px 4px; align-items: center; }
  .sicon { width: 10px; text-align: center; font-weight: 700; color: #c9b6ff; }
  .scan { margin: 0 12px 6px; width: calc(100% - 24px); }
  nav { background: var(--bg2); overflow-y: auto; padding-bottom: 20px; min-width: 0; }
  .rail { width: 46px; flex: none; border-right: 1px solid var(--line); display: flex; flex-direction: column; align-items: center; gap: 6px; padding: 8px 0; }
  .rail-list { flex: 1; display: flex; flex-direction: column; gap: 4px; overflow-y: auto; width: 100%; align-items: center; }
  .rail-dev { display: flex; flex-direction: column; align-items: center; gap: 2px; width: 38px; padding: 5px 0; background: none; border: none; border-radius: 8px; }
  .rail-dev.on { background: #2e3440; }
  .abbr { font-size: 10px; color: var(--dim); max-width: 34px; overflow: hidden; }
  .srv { margin: 2px 0 4px; }
  header { display: flex; justify-content: space-between; align-items: center; gap: 8px; padding: 12px 12px 8px; }
  header strong { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  header span { flex: none; }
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
  .server.demo { background: #1e2f45; border: 1px solid #2f4a6a; padding: 8px 10px; justify-content: space-between; }
  .server.demo .sub { white-space: normal; }
  .found { display: flex; align-items: center; gap: 8px; padding: 6px 8px; }
  .hint { padding: 6px 8px; font-size: 13px; }
  .dev-row { position: relative; display: flex; align-items: flex-start; }
  .dev-row .device { padding-right: 56px; }
  .actions { position: absolute; right: 4px; top: 6px; display: flex; gap: 0; opacity: 0; transition: opacity 0.1s; }
  .dev-row:hover .actions, .dev-row:focus-within .actions { opacity: 1; }
  @media (hover: none) { .actions { opacity: 1; } }
  .actions .icon { padding: 2px 6px; font-size: 13px; color: var(--dim); }
  .actions .icon:hover { color: var(--text); }
  .hintline { white-space: normal; color: var(--warn); }
  .group { display: flex; align-items: center; gap: 6px; width: calc(100% - 12px); margin: 10px 6px 2px; padding: 4px 6px; background: none; border: none; text-align: left; color: var(--dim); font-size: 12px; text-transform: uppercase; letter-spacing: 0.05em; }
  .group:hover { color: var(--text); }
  .caret { width: 10px; }
  .gname { flex: 1; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .gdots { display: flex; gap: 3px; }
  .dot.small { width: 6px; height: 6px; }
  .rail hr { width: 24px; border: none; border-top: 1px solid #3a3a3e; margin: 4px 0; }
  .linkish { background: none; border: none; color: var(--dim); font-size: 12px; padding: 4px 14px; text-decoration: underline; }
</style>
